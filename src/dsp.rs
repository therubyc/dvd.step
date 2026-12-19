//! The engine. One `Stage` per lane. Every trigger captures fresh audio from its own
//! start (glitch-repeat style): devices read the input ring relative to the trigger start,
//! fades scale with the slice length, random values are rolled once per trigger.
//! After the device an optional motion (repeat / roll / stretch) loops the device output.

use crate::pattern::*;

const RING_BITS: u32 = 19;
const RING: usize = 1 << RING_BITS;
const MASK: u64 = (RING as u64) - 1;
const XFADE_MS: f32 = 6.0;

#[derive(Clone, Copy, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn below(&mut self, n: u32) -> u32 {
        ((self.next_u64() >> 32) % u64::from(n.max(1))) as u32
    }
}

fn step_seed(seed: u64, lane: usize, n: i64) -> u64 {
    let mut r =
        Rng::new(seed ^ ((lane as u64 + 1) << 56) ^ (n as u64).wrapping_mul(0x2545_F491_4F6C_DD1D));
    r.next_u64()
}

#[derive(Clone, Copy, Debug)]
pub struct Globals {
    pub sr: f32,
    pub tempo: f64,
    pub seed: u64,
    pub wear: f32,
}

/// Soft edges that scale with the slice: tanh(k·ph)·tanh(k·(1-ph)).
#[inline]
fn fade(ph: f32, k: f32) -> f32 {
    (k * ph).tanh() * (k * (1.0 - ph)).tanh()
}
#[inline]
fn fade_out(ph: f32, k: f32) -> f32 {
    (k * (1.0 - ph)).tanh()
}
#[inline]
fn tri(x: f32) -> f32 {
    1.0 - (2.0 * x.rem_euclid(1.0) - 1.0).abs()
}
/// Bit reduction as a smooth staircase: x - sin(2πxQ)/(2πQ). The steps are there (and the
/// harmonics they make), but without the hard edges: no hiss, no buzz on quiet tails, and a
/// signal smaller than one step fades out instead of chattering between two values.
#[inline]
fn quant(x: f32, bits: f32) -> f32 {
    if bits >= 15.9 {
        return x;
    }
    let q = 2f32.powf(bits - 1.0);
    let w = std::f32::consts::TAU * q;
    x - (w * x).sin() / w
}
#[inline]
fn lp1(s: &mut f32, x: f32, a: f32) -> f32 {
    *s += a * (x - *s);
    *s
}
/// One-pole coefficient for a cutoff in Hz.
#[inline]
fn coef(hz: f32, sr: f32) -> f32 {
    1.0 - (-std::f32::consts::TAU * hz.min(sr * 0.45) / sr).exp()
}

struct Rings {
    inp: Vec<[f32; 2]>,
    wet: Vec<[f32; 2]>,
}

impl Rings {
    /// Linear read of the input ring at an absolute sample position, never in the future.
    #[inline]
    fn read(buf: &[[f32; 2]], w: u64, pos: f64) -> [f32; 2] {
        let max = w as f64;
        let min = (w as f64 - (RING as f64 - 4.0)).max(0.0);
        let p = pos.clamp(min, max);
        let i = p.floor();
        let f = (p - i) as f32;
        let i = i as u64;
        let a = buf[(i & MASK) as usize];
        let b = buf[((i + 1).min(w) & MASK) as usize];
        [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]
    }
}

/// One trigger: a gesture of one device over `len` samples, with all its state.
#[derive(Clone, Copy)]
struct Trig {
    active: bool,
    n0: i64,
    t0: u64,
    len: u32,
    age: u32,
    dev: Device,
    var: u8,
    k: [f32; NK],
    r: [f32; 8],
    fill: bool,
    rng: Rng,
    // device state
    cr: CrushState,
    lp: [f32; 2],
    held: [f32; 2],
    held_prev: [f32; 2],
    acc: f32,
    pos: f64,
    spd: f32,
    spd_t: f32,
    count: u32,
    burst: u32,
    level: f32,
    gate: f32,
    // motion
    motion: Motion,
    m_len: u32,
    m_rate: u8,
    m_amt: f32,
    m_up: bool,
    /// How far the main read head is behind the live input, in samples (for the disc).
    lag: f32,
    /// The segment the read head is looping right now (samples, 0 = none) and where in it.
    loop_len: f32,
    loop_pos: f32,
    /// Counts every jump of the read head (for the disc).
    jumps: u32,
    /// Extra disc state: crush amount, error flag.
    crush: f32,
    error: bool,
}

impl Trig {
    fn idle() -> Self {
        Trig {
            active: false,
            n0: i64::MIN,
            t0: 0,
            len: 1,
            age: 0,
            dev: Device::Skip,
            var: 0,
            k: [0.5; NK],
            r: [0.5; 8],
            fill: false,
            rng: Rng::new(1),
            cr: CrushState::default(),
            lp: [0.0; 2],
            held: [0.0; 2],
            held_prev: [0.0; 2],
            acc: 0.0,
            pos: 0.0,
            spd: 1.0,
            spd_t: 1.0,
            count: 0,
            burst: 0,
            level: 0.0,
            gate: 1.0,
            motion: Motion::Off,
            m_len: 1,
            m_rate: 0,
            m_amt: 0.0,
            m_up: true,
            lag: 0.0,
            loop_len: 0.0,
            loop_pos: 0.0,
            jumps: 0,
            crush: 0.0,
            error: false,
        }
    }
}

/// What the window shows for one lane.
#[derive(Clone, Copy, Default)]
pub struct LaneVis {
    pub step: i32,
    pub cycle: i32,
    pub active: bool,
    pub var: u8,
    pub fill: bool,
    pub progress: f32,
    pub lag_beats: f32,
    pub crush: f32,
    pub error: bool,
    pub motion: bool,
    /// Looping segment in beats (0 = none) and the position in it (0..1).
    pub loop_beats: f32,
    pub loop_pos: f32,
    pub jumps: u32,
    /// Index into MOTION_RATES of the running trigger.
    pub m_rate: u8,
}

pub struct Stage {
    rings: Rings,
    w: u64,
    cur: Trig,
    prev: Trig,
    xf: u32,
    xf_len: u32,
    xf_lin: bool,
    env: f32,
    last_n: i64,
    seen_jumps: u32,
    pub vis: LaneVis,
}

impl Stage {
    fn new() -> Self {
        Stage {
            rings: Rings {
                inp: vec![[0.0; 2]; RING],
                wet: vec![[0.0; 2]; RING],
            },
            w: 0,
            cur: Trig::idle(),
            prev: Trig::idle(),
            xf: 0,
            xf_len: 1,
            xf_lin: false,
            env: 0.0,
            last_n: i64::MIN,
            seen_jumps: 0,
            vis: LaneVis::default(),
        }
    }

    fn reset(&mut self) {
        self.cur = Trig::idle();
        self.prev = Trig::idle();
        self.xf = 0;
        self.env = 0.0;
        self.last_n = i64::MIN;
    }

    fn process(&mut self, x: [f32; 2], beat: f64, lane: &Lane, li: usize, g: &Globals) -> [f32; 2] {
        self.w += 1;
        let w = self.w;
        self.rings.inp[(w & MASK) as usize] = x;

        let spb = (60.0 / g.tempo * f64::from(g.sr)) as f32;
        let step_beats = lane.rate.beats();
        let n = (beat / step_beats).floor() as i64;
        if n != self.last_n {
            self.last_n = n;
            self.on_step(n, lane, li, g, spb, step_beats);
        }

        // device, both triggers during a crossfade
        let mut y = x;
        if self.cur.active {
            let d = render_dev(&mut self.cur, &self.rings, w, g.sr, spb, x);
            self.rings.wet[(w & MASK) as usize] = d;
            y = render_motion(&mut self.cur, &self.rings, w, d);
            self.cur.age += 1;
            if self.cur.age >= self.cur.len {
                self.cur.active = false;
            }
        } else {
            self.rings.wet[(w & MASK) as usize] = x;
        }
        if self.xf > 0 {
            // crush is a running converter: it keeps sounding through the crossfade
            let p =
                if self.prev.active || self.prev.dev == Device::Crush && self.prev.n0 != i64::MIN {
                    let d = render_dev(&mut self.prev, &self.rings, w, g.sr, spb, x);
                    let o = render_motion(&mut self.prev, &self.rings, w, d);
                    self.prev.age += 1;
                    if self.prev.age >= self.prev.len {
                        self.prev.active = false;
                    }
                    o
                } else {
                    x
                };
            let t = self.xf as f32 / self.xf_len as f32;
            let (a, b) = if self.xf_lin {
                (t, 1.0 - t)
            } else {
                (
                    (t * std::f32::consts::FRAC_PI_2).sin(),
                    (t * std::f32::consts::FRAC_PI_2).cos(),
                )
            };
            y = [p[0] * a + y[0] * b, p[1] * a + y[1] * b];
            self.xf -= 1;
        }

        // the lane only sounds while a trigger runs (or a crossfade from one)
        let target = if self.cur.active || self.xf > 0 {
            1.0
        } else {
            0.0
        };
        let ec = 1.0 / (0.004 * g.sr);
        self.env += (target - self.env) * ec.min(1.0);
        if !self.cur.active && self.xf == 0 && self.env < 1e-4 {
            self.env = 0.0;
        }
        let m = self.env * lane.mix;

        // vis
        let t = if self.cur.active {
            &self.cur
        } else {
            &self.prev
        };
        self.vis.active = self.cur.active;
        self.vis.var = t.var;
        self.vis.fill = t.fill && self.cur.active;
        self.vis.progress = t.age as f32 / t.len.max(1) as f32;
        self.vis.lag_beats = if self.cur.active { t.lag / spb } else { 0.0 };
        self.vis.crush = if self.cur.active { t.crush } else { 0.0 };
        self.vis.error = self.cur.active && t.error;
        self.vis.motion = self.cur.active && t.motion != Motion::Off;
        self.vis.loop_beats = if self.cur.active {
            t.loop_len / spb
        } else {
            0.0
        };
        self.vis.loop_pos = t.loop_pos;
        self.vis.jumps = self.vis.jumps.wrapping_add(if self.cur.active {
            t.jumps.wrapping_sub(self.seen_jumps)
        } else {
            0
        });
        self.seen_jumps = if self.cur.active { t.jumps } else { 0 };
        self.vis.m_rate = t.m_rate;
        self.vis.step = n.rem_euclid(i64::from(lane.len)) as i32;
        self.vis.cycle = n.div_euclid(i64::from(lane.len)) as i32;

        [x[0] + (y[0] - x[0]) * m, x[1] + (y[1] - x[1]) * m]
    }

    fn on_step(&mut self, n: i64, lane: &Lane, li: usize, g: &Globals, spb: f32, step_beats: f64) {
        let len = i64::from(lane.len);
        let pos = n.rem_euclid(len) as usize;
        let cycle = n.div_euclid(len);
        let every = i64::from(FILL_EVERY[lane.fill_every as usize]);
        let fill_cycle = (cycle + 1).rem_euclid(every) == 0;
        let span = i64::from(lane.span_steps());
        // a running trigger keeps its span
        if self.cur.active && n >= self.cur.n0 && n < self.cur.n0 + span {
            return;
        }
        let mut rng = Rng::new(step_seed(g.seed, li, n));
        let step = lane.steps[pos];
        let flen = i64::from(FILL_LEN[lane.fill_len as usize]).min(len);
        let in_fill = fill_cycle && (pos as i64) >= len - flen;

        let mut inten = 0.0;
        let mut var = if step.on { step.var } else { lane.var };
        let fire = if lane.fill_on {
            if in_fill {
                let k = (pos as i64 - (len - flen)) as f32;
                inten = lane.fill_amt * (0.35 + 0.65 * (k + 1.0) / flen as f32);
                if !step.on && rng.f32() < lane.fill_amt * 0.8 {
                    var = VAR_RND;
                }
                !step.on || cond_ok(step.cond, fill_cycle, cycle, &mut rng)
            } else {
                false
            }
        } else {
            let base = match lane.mode {
                Mode::Whole => true,
                Mode::Steps => step.on,
            };
            base && (!step.on || cond_ok(step.cond, fill_cycle, cycle, &mut rng))
        };
        if !fire {
            return;
        }

        // roll the dice once for this trigger
        let mut r = [0.0; 8];
        for v in r.iter_mut() {
            *v = rng.f32();
        }
        if var == VAR_RND || rng.f32() < lane.vary * 0.2 {
            var = rng.below(NV as u32) as u8;
        }
        let dev = lane.device;
        let mut k = [0.0; NK];
        for (i, spec) in dev.knobs().iter().enumerate() {
            let base = lane.knob(&step, i);
            let jitter = (r[i] - 0.5) * lane.vary * 0.45;
            let push = spec.wear * (g.wear + inten * 1.2);
            k[i] = (base + jitter + push).clamp(0.0, 1.0);
        }
        // +1: the trigger must still run when the next step starts, or the lane drops to dry
        // for one sample at every step boundary (a click)
        let len_s = ((span as f64) * step_beats * f64::from(spb))
            .max(64.0)
            .ceil() as u32
            + 1;
        // the loop length: fixed, or rolled from the dice distribution (latched per trigger)
        let mut mr = lane.motion_rate as usize;
        if lane.motion_dice > 0.01 {
            let wts = motion_weights(lane.motion_rate, lane.motion_dice);
            let mut u = rng.f32();
            for (i, wv) in wts.iter().enumerate() {
                if u < *wv {
                    mr = i;
                    break;
                }
                u -= wv;
            }
        }
        if inten > 0.55 && mr + 1 < MOTION_BEATS.len() {
            mr += 1;
        }
        let m_len = ((MOTION_BEATS[mr] * f64::from(spb)) as u32).clamp(32, len_s);

        let t = Trig {
            active: true,
            n0: n,
            t0: self.w,
            len: len_s,
            dev,
            var,
            k,
            r,
            fill: in_fill,
            rng: Rng::new(rng.next_u64()),
            motion: lane.motion,
            m_len,
            m_rate: mr as u8,
            m_amt: lane.motion_amt,
            m_up: r[7] < 0.5,
            spd: if dev == Device::Spin && var == 1 {
                0.0
            } else {
                1.0
            },
            spd_t: 1.0,
            ..Trig::idle()
        };
        let mut t = t;
        let ended = self.cur.t0 + u64::from(self.cur.len);
        let recent = self.cur.active || self.w.saturating_sub(ended) < 512;
        if recent
            && self.cur.n0 != i64::MIN
            && self.cur.dev == Device::Crush
            && dev == Device::Crush
        {
            // the converter keeps running across triggers: no filter restarting from zero
            t.cr = self.cur.cr;
            t.cr.drop_n = 0;
            t.cr.drop_t = 1.0;
        }
        // same converter on both sides = correlated signals: a linear crossfade keeps the level,
        // an equal-power one would bump it by 3 dB on every step
        self.xf_lin = dev == Device::Crush && self.cur.dev == Device::Crush;
        if self.cur.active {
            self.prev = self.cur;
            self.xf_len = (XFADE_MS * 0.001 * g.sr) as u32;
            self.xf = self.xf_len;
        }
        self.cur = t;
    }
}

fn cond_ok(c: Cond, fill_cycle: bool, cycle: i64, rng: &mut Rng) -> bool {
    match c {
        Cond::Always => true,
        Cond::Fill => fill_cycle,
        Cond::NotFill => !fill_cycle,
        Cond::Half => cycle.rem_euclid(2) == 0,
        Cond::Quarter => cycle.rem_euclid(4) == 0,
        Cond::P75 => rng.f32() < 0.75,
        Cond::P50 => rng.f32() < 0.5,
        Cond::P25 => rng.f32() < 0.25,
    }
}

// ------------------------------------------------------------------ devices

fn render_dev(t: &mut Trig, rg: &Rings, w: u64, sr: f32, spb: f32, x: [f32; 2]) -> [f32; 2] {
    match t.dev {
        Device::Skip => skip(t, rg, w, sr, spb),
        Device::Scratch => scratch(t, rg, w, sr),
        Device::Spin => spin(t, rg, w, sr),
        Device::Crush => crush(t, sr, x),
        Device::Error => error(t, rg, w, sr, spb, x),
    }
}

/// "A worse copy": fewer bits, darker, as `c` goes 0..1.
#[inline]
fn degrade(t: &mut Trig, s: [f32; 2], c: f32, sr: f32) -> [f32; 2] {
    if c <= 0.001 {
        return s;
    }
    let a = coef(18000.0 * (1.0 - c * 0.93), sr);
    let bits = 16.0 - c * 11.0;
    let mut o = [0.0; 2];
    for ch in 0..2 {
        let v = lp1(&mut t.lp[ch], s[ch], a);
        o[ch] = quant(v, bits);
    }
    o
}

/// Per-repeat dice, so every round of a skip lands a little differently.
#[inline]
fn dice(t: &Trig, n: u32, k: u64) -> f32 {
    let mut r = Rng::new(((t.r[6] * 16_777_216.0) as u64) ^ (u64::from(n) << 20) ^ (k << 48));
    r.f32()
}

/// A real CD skip: the laser jumps back one revolution of the disc (120-290 ms,
/// depending on the radius, not on the tempo), the player mutes for a few ms while it
/// finds the track, and every landing is a bit off.
fn skip(t: &mut Trig, rg: &Rings, w: u64, sr: f32, spb: f32) -> [f32; 2] {
    let a = t.age as f32;
    let len = t.len as f32;
    let sync = pick(SYNCS, t.k[1]);
    let rev = if sync == 0 {
        (0.12 + 0.17 * t.k[0]) * sr
    } else {
        SYNC_BEATS[sync] as f32 * spb
    };
    let rev = rev.clamp(256.0, len.max(256.0));
    let gap = t.k[2] * 0.02 * sr;
    let copy = t.k[3];
    let drift = t.k[5];
    let ramp = 0.0012 * sr;
    let t0 = t.t0 as f64;
    if t.age == 0 {
        t.pos = 0.0;
        t.spd = rev;
        t.level = 0.0;
        t.count = 0;
    }
    match t.var {
        // skip / stuck: the laser jumps back one revolution right at the trigger.
        // skip: every round it either falls back again or manages to play on (stutters forward).
        // stuck: it never gets past, and every round is a worse copy.
        0 | 3 => {
            let stuck = t.var == 3;
            if t.age == 0 {
                t.acc = -rev;
            }
            let mut al = a - t.pos as f32;
            if al >= t.spd {
                t.count += 1;
                t.pos = f64::from(a);
                al = 0.0;
                let n = t.count;
                t.jumps += 1;
                if !stuck && dice(t, n, 3) < 0.3 + drift * 0.3 {
                    t.acc += t.spd;
                }
                t.spd = rev * (1.0 + (dice(t, n, 1) - 0.5) * drift * 0.35);
                // landing: up to a quarter revolution early
                t.level = -dice(t, n, 2) * drift * 0.25 * rev;
            }
            let n = t.count;
            t.loop_len = t.spd;
            t.loop_pos = al / t.spd;
            if t.age == 0 {
                t.jumps += 1;
            }
            let pos = (t0 + f64::from(t.acc + t.level + al)).min(w as f64);
            t.lag = (w as f64 - pos) as f32;
            // mute while the laser finds the track, soft edges of ~1 ms
            let g_in = ((al - gap) / ramp).clamp(0.0, 1.0);
            let g_out = ((t.spd - al) / ramp).clamp(0.0, 1.0);
            let c = if stuck {
                ((0.1 + copy) * (n as f32 + 1.0) * 0.12).min(0.8)
            } else {
                copy * n as f32 * 0.25
            };
            let s = Rings::read(&rg.inp, w, pos);
            let s = degrade(t, s, c.min(1.0), sr);
            // the very first mute starts from the live signal, so fade that out too
            let live = if a < gap + ramp {
                ((ramp - a) / ramp).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let x = Rings::read(&rg.inp, w, w as f64);
            let g = g_in * g_out * fade_out(a / len, 120.0);
            [s[0] * g + x[0] * live, s[1] * g + x[1] * live]
        }
        // jump: seek several tracks back, then play on from there
        1 => {
            let tracks = TRACK_N[pick(TRACKS, t.k[4])];
            let seek = gap * 2.0 + 0.012 * sr * (1.0 + drift * dice(t, 0, 3));
            let back = (tracks * rev).min(RING as f32 * 0.8);
            let out = (1.0 - a / ramp).clamp(0.0, 1.0);
            if a < seek {
                // the live signal drops out, the laser searches
                t.lag = a / seek * back;
                let live = Rings::read(&rg.inp, w, w as f64);
                return [live[0] * out, live[1] * out];
            }
            let al = a - seek;
            if al < 1.0 {
                t.jumps += 1;
            }
            t.loop_len = 0.0;
            let pos = t0 - f64::from(back) + f64::from(al);
            t.lag = (w as f64 - pos) as f32;
            let s = Rings::read(&rg.inp, w, pos);
            let s = degrade(t, s, copy * 0.5, sr);
            let g = (al / ramp).clamp(0.0, 1.0) * fade_out(a / len, 120.0);
            [s[0] * g, s[1] * g]
        }
        // lock: stuck on a few CD frames, the cluster shrinks 8 → 4 → 2 → 1 frames
        _ => {
            let frame = sr / 75.0;
            let q = ((a / len) * 4.0).floor().min(3.0);
            let fl = frame * 8.0 / 2f32.powf(q);
            let mut al = a - t.pos as f32;
            if al >= fl || (t.count as f32) < q {
                t.count = t.count.max(q as u32);
                t.pos = f64::from(a);
                al = 0.0;
                t.level = -dice(t, (a / 7.0) as u32, 4) * drift * frame;
                t.jumps += 1;
            }
            t.loop_len = fl;
            t.loop_pos = al / fl;
            let pos = t0 + f64::from(t.level + al);
            t.lag = (w as f64 - pos) as f32;
            let r = (0.0005 * sr).min(fl * 0.25);
            let g = ((al / r).clamp(0.0, 1.0))
                * (((fl - al) / r).clamp(0.0, 1.0))
                * fade_out(a / len, 120.0);
            let s = Rings::read(&rg.inp, w, pos);
            let s = degrade(t, s, (copy * (q + 1.0) * 0.25).min(1.0), sr);
            [s[0] * g * 0.75, s[1] * g * 0.75]
        }
    }
}

fn scratch(t: &mut Trig, rg: &Rings, w: u64, sr: f32) -> [f32; 2] {
    let a = t.age as f32;
    let len = t.len as f32;
    let ph = a / len;
    let cyc = CYCLE_N[pick(CYCLES, t.k[1])];
    let clen = len / cyc;
    let depth = (0.15 + 0.85 * t.k[0]) * clen * 0.5;
    let curve = t.k[2];
    let cut = t.k[3];
    let frames = t.k[4];
    let tone = t.k[5];
    let q = (ph * cyc).fract();
    let shape = |x: f32| {
        let s = 0.5 - 0.5 * (std::f32::consts::PI * x).cos();
        x + (s - x) * curve
    };
    // hand position 0..1 (fraction of depth)
    let (hand, back) = match t.var {
        3 => {
            // tear: forward, then back in two jerks
            if q < 0.5 {
                (shape(q * 2.0), false)
            } else {
                let b = (q - 0.5) * 2.0;
                let h = if b < 0.35 {
                    1.0 - 0.5 * shape(b / 0.35)
                } else if b < 0.5 {
                    0.5
                } else {
                    0.5 - 0.5 * shape((b - 0.5) / 0.5)
                };
                (h, true)
            }
        }
        _ => (shape(tri(q)), q >= 0.5),
    };
    let off = hand * depth;
    let pos_smooth = t.t0 as f64 + f64::from(off);
    let pos = pos_smooth;
    t.lag = (w as f64 - pos) as f32;
    let mut s = Rings::read(&rg.inp, w, pos);
    // DJ CD player jog: each CD frame plays at normal speed from where the hand was when it began
    if frames > 0.02 {
        let fr = sr / 75.0 * (1.0 + frames * 3.0);
        let fa = (a / fr).floor() * fr;
        if a - fa < 1.0 || t.count == 0 {
            t.pos = f64::from(off);
            t.count = 1;
        }
        let inside = a - fa;
        let fp = inside / fr;
        let qo = (t.pos + f64::from(inside)).min(f64::from(a));
        let q = Rings::read(&rg.inp, w, t.t0 as f64 + qo);
        let fe = fade(fp, 30.0);
        let b = frames.min(1.0);
        for ch in 0..2 {
            s[ch] += (q[ch] * fe - s[ch]) * b;
        }
    }
    // speed of the hand → pickup brightness and loudness
    let speed = ((off - t.spd) * sr / 4000.0).abs();
    t.spd = off;
    t.level += (speed.min(1.5) - t.level) * 0.002;
    let hz = 400.0 + 17000.0 * t.level.min(1.0).powf(0.5 + tone * 2.0);
    let c = coef(if tone < 0.02 { 20000.0 } else { hz }, sr);
    // crossfader
    let open = match t.var {
        1 => !back || q > 0.5 + 0.5 * (1.0 - cut),
        2 => {
            let chops = (ph * cyc * 8.0).fract();
            chops > cut * 0.8
        }
        _ => true,
    };
    let gt = if open { 1.0 } else { 0.0 };
    t.gate += (gt - t.gate) * coef(500.0, sr);
    let g = t.gate * (0.65 + 0.35 * t.level.min(1.0)) * fade_out(ph, 60.0);
    let mut o = [0.0; 2];
    for ch in 0..2 {
        o[ch] = lp1(&mut t.lp[ch], s[ch], c) * g;
    }
    o
}

fn spin(t: &mut Trig, rg: &Rings, w: u64, sr: f32) -> [f32; 2] {
    let a = t.age as f32;
    let len = t.len as f32;
    let ph = a / len;
    let time = (0.15 + 0.85 * t.k[0]) * len;
    let e = 0.4 + t.k[1] * 2.6;
    let steps = t.k[2];
    let stutter = t.k[3];
    let crush = t.k[4];
    let floor = t.k[5] * 0.9;
    let x = (a / time).min(1.0);
    let target = match t.var {
        0 => floor + (1.0 - floor) * (1.0 - x).powf(e),
        1 => floor + (1.0 - floor) * x.powf(e),
        2 => {
            let h = (ph * 2.0).min(1.999);
            if h < 1.0 {
                floor + (1.0 - floor) * (1.0 - h).powf(e)
            } else {
                floor + (1.0 - floor) * (h - 1.0).powf(e)
            }
        }
        _ => {
            // wobble: the motor hunts for the speed, new target every few CD frames
            let blk = (sr / 75.0 * 4.0) as u32;
            if t.age % blk.max(1) == 0 {
                t.spd_t = 1.0 + (t.rng.f32() - 0.5) * (0.2 + t.k[0] * 0.9);
            }
            t.spd_t
        }
    };
    let mut s = if t.var == 3 {
        t.spd += (target - t.spd) * coef(30.0, sr);
        t.spd
    } else {
        target
    };
    // digital: speed in steps
    if steps > 0.02 {
        let lv = 24.0 - steps * 20.0;
        s = (s * lv).round() / lv;
    }
    t.pos += f64::from(s);
    // buffer underrun: CD frames repeat, more as the disc slows
    let fr = (sr / 75.0) as u32;
    if t.age % fr.max(1) == 0 && t.age > 0 {
        let p = stutter * (1.0 - s.min(1.0)).max(0.0) * 1.2;
        if t.rng.f32() < p {
            t.pos -= f64::from(fr as f32 * s.max(0.25));
            t.count = 24;
        }
    }
    let base = t.t0 as f64;
    if t.var == 3 {
        // wobble may not run ahead of the input
        t.pos = t.pos.min(f64::from(t.age));
    }
    let pos = base + t.pos;
    t.lag = (w as f64 - pos) as f32;
    let smp = Rings::read(&rg.inp, w, pos);
    let bits = 16.0 - crush * (1.0 - s.min(1.0)).max(0.0) * 13.0;
    let g = (s * 5.0).min(1.0) * fade_out(ph, 80.0);
    // short dip at each repeated frame so the stutter ticks softly instead of clicking
    let dip = if t.count > 0 {
        t.count -= 1;
        0.6 + 0.4 * (1.0 - t.count as f32 / 24.0)
    } else {
        1.0
    };
    let c = coef(2500.0 + 17000.0 * s.min(1.0), sr);
    let mut o = [0.0; 2];
    for ch in 0..2 {
        let v = lp1(&mut t.lp[ch], smp[ch], c);
        o[ch] = quant(v, bits) * g * dip;
    }
    o
}

/// Biquad state (one channel) and coefficients.
#[derive(Clone, Copy, Default)]
struct Bq {
    z1: f32,
    z2: f32,
}
#[derive(Clone, Copy, Default)]
struct BqC {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}
impl BqC {
    fn lp(fc: f32, q: f32, sr: f32) -> Self {
        let w = std::f32::consts::TAU * fc.clamp(20.0, sr * 0.45) / sr;
        let (sn, cs) = w.sin_cos();
        let al = sn / (2.0 * q);
        let a0 = 1.0 + al;
        BqC {
            b0: (1.0 - cs) * 0.5 / a0,
            b1: (1.0 - cs) / a0,
            b2: (1.0 - cs) * 0.5 / a0,
            a1: -2.0 * cs / a0,
            a2: (1.0 - al) / a0,
        }
    }
}
#[inline]
fn bq(s: &mut Bq, c: &BqC, x: f32) -> f32 {
    let y = c.b0 * x + s.z1;
    s.z1 = c.b1 * x - c.a1 * y + s.z2;
    s.z2 = c.b2 * x - c.a2 * y;
    y
}
/// Puts a low-pass biquad into its steady state for a constant input `x`.
fn settle(s: &mut Bq, c: &BqC, x: f32) {
    s.z1 = x * (1.0 - c.b0);
    s.z2 = x * (c.b2 - c.a2);
}
/// 4-pole Butterworth low-pass as two biquads.
const BW4: [f32; 2] = [0.541_196, 1.306_563];

/// The converter of the crush device. It is carried from trigger to trigger, so the
/// filters never restart from zero.
#[derive(Clone, Copy, Default)]
struct CrushState {
    live: bool,
    pre: [[Bq; 2]; 2],
    post: [[Bq; 2]; 2],
    cpre: [BqC; 2],
    cpost: [BqC; 2],
    held: [f32; 2],
    prev: [f32; 2],
    acc: f32,
    cnt: u32,
    /// signal envelope (fuzz dynamics, crackle level)
    env: f32,
    /// dropout: samples left, smoothed gain, target gain
    drop_n: u32,
    drop_g: f32,
    drop_t: f32,
    /// sag: the converter clock droops for a moment (samples left, smoothed and target factor)
    sag_n: u32,
    sag: f32,
    sag_t: f32,
    crk: [Bq; 2],
    ccrk: BqC,
}

/// crush: an old converter. Anti-aliasing and output filters like real hardware, bits as a
/// smooth staircase, glitches as analog dropouts instead of digital bit errors.
fn crush(t: &mut Trig, sr: f32, x: [f32; 2]) -> [f32; 2] {
    let ph = (t.age as f32 / t.len as f32).min(1.0);
    let sweep = (t.k[5] - 0.5) * 2.0;
    let rate_k = (t.k[0] + sweep * ph * 0.6).clamp(0.0, 1.0);
    let mut rate = crush_rate(rate_k);
    let mut bits = crush_bits(t.k[1]);
    let tone = t.k[2];
    let drive = t.k[3];
    let glitch = t.k[4];
    t.crush = rate_k.max(t.k[1]);
    if t.var == 0 {
        bits = bits.max(4.0).min(12.0);
        rate = rate.min(26040.0);
    }
    let c = &mut t.cr;
    if !c.live {
        c.live = true;
        c.drop_g = 1.0;
        c.drop_t = 1.0;
        c.sag = 1.0;
        c.sag_t = 1.0;
        c.held = x;
        c.prev = x;
        c.ccrk = BqC::lp(2500.0, 0.7, sr);
        c.cnt = 0;
        c.env = x[0].abs().max(x[1].abs());
    }
    let fresh_state = c.cnt == 0 && t.age == 0 && c.pre[0][0].z1 == 0.0 && c.post[0][0].z1 == 0.0;

    // analog glitches: dropouts (all variants, few) and clock sag + crackle (worn)
    let worn = t.var == 2;
    if c.drop_n > 0 {
        c.drop_n -= 1;
        if c.drop_n == 0 {
            c.drop_t = 1.0;
        }
    } else if glitch > 0.01 {
        let per_s = glitch * if worn { 2.5 } else { 0.5 };
        if t.rng.f32() < per_s / sr {
            c.drop_n = ((0.02 + 0.07 * t.rng.f32()) * sr) as u32;
            c.drop_t = 0.08 + 0.3 * t.rng.f32();
        }
    }
    if c.sag_n > 0 {
        c.sag_n -= 1;
        if c.sag_n == 0 {
            c.sag_t = 1.0;
        }
    } else if worn && glitch > 0.01 && t.rng.f32() < glitch * 1.2 / sr {
        c.sag_n = ((0.04 + 0.12 * t.rng.f32()) * sr) as u32;
        c.sag_t = 0.2 + 0.3 * t.rng.f32();
    }
    c.drop_g += (c.drop_t - c.drop_g) * (1.0 / (0.004 * sr));
    c.sag += (c.sag_t - c.sag) * (1.0 / (0.025 * sr));
    rate *= c.sag;

    // filters follow the clock (updated every 16 samples)
    let tone_hz = if t.var == 0 {
        1500.0 * 2f32.powf(tone * 4.0)
    } else {
        2200.0 * 2f32.powf(tone * 4.2)
    };
    if c.cnt == 0 {
        // 12-bit lets a little aliasing through (the grit of an old sampler), the rest is clean
        let pre_hz = rate * if t.var == 0 { 0.6 } else { 0.45 };
        // fuzz edges are rounded off like a tone stack, not left as a digital square
        let post_hz = (rate * 0.45).min(if t.var == 3 { tone_hz * 0.4 } else { tone_hz });
        for i in 0..2 {
            c.cpre[i] = BqC::lp(pre_hz, BW4[i], sr);
            c.cpost[i] = BqC::lp(post_hz, BW4[i], sr);
        }
        if fresh_state {
            // start the filters settled on the current input, not from zero
            let dg = 1.0 + drive * 5.0;
            for ch in 0..2 {
                let v = (x[ch] * dg).tanh() / dg.sqrt();
                for i in 0..2 {
                    settle(&mut c.pre[i][ch], &c.cpre[i], v);
                    settle(&mut c.post[i][ch], &c.cpost[i], v);
                }
                c.held[ch] = v;
                c.prev[ch] = v;
            }
        }
    }
    c.cnt = (c.cnt + 1) & 15;

    let dg = 1.0 + drive * 5.0;
    let mut pre = [0.0; 2];
    for ch in 0..2 {
        let v = (x[ch] * dg).tanh() / dg.sqrt();
        let v = bq(&mut c.pre[0][ch], &c.cpre[0], v);
        pre[ch] = bq(&mut c.pre[1][ch], &c.cpre[1], v);
    }
    let lvl = pre[0].abs().max(pre[1].abs());
    let ea = if lvl > c.env { 0.001 } else { 0.06 };
    c.env += (lvl - c.env) * (1.0 / (ea * sr)).min(1.0);

    // new sample from the converter?
    c.acc += (rate / sr).min(1.0);
    if c.acc >= 1.0 {
        c.acc -= c.acc.floor();
        c.prev = c.held;
        for ch in 0..2 {
            let h = if t.var == 3 {
                // fuzz: an analog comparator riding on the envelope, so dynamics survive
                let e = c.env + 1e-4;
                (3.5 * pre[ch] / (e + 0.02)).tanh() * e * 0.95
            } else {
                pre[ch]
            };
            c.held[ch] = quant(h, bits);
        }
    }

    let mut o = [0.0; 2];
    for ch in 0..2 {
        // decim reads between samples (linear), the others hold like a sampler
        let h = if t.var == 1 {
            c.prev[ch] + (c.held[ch] - c.prev[ch]) * c.acc
        } else {
            c.held[ch]
        };
        let v = bq(&mut c.post[0][ch], &c.cpost[0], h);
        let mut v = bq(&mut c.post[1][ch], &c.cpost[1], v);
        if worn {
            // dust: soft, filtered ticks that only appear with signal
            let imp = if glitch > 0.01 && t.rng.f32() < glitch * 0.0004 {
                (t.rng.f32() - 0.5) * 0.5 * c.env
            } else {
                0.0
            };
            v += bq(&mut c.crk[ch], &c.ccrk, imp);
        }
        o[ch] = v * c.drop_g;
    }
    o
}

fn error(t: &mut Trig, rg: &Rings, w: u64, sr: f32, spb: f32, x: [f32; 2]) -> [f32; 2] {
    let a = t.age as f32;
    let len = t.len as f32;
    let ph = a / len;
    let elen = (0.2 + 0.8 * t.k[0]) * len;
    let blk = (BLOCK_BEATS[pick(BLOCKS, t.k[1])] as f32 * spb).clamp(64.0, len);
    let dark = t.k[2];
    let bursts = t.k[3];
    let rejoin = t.k[4];
    let range = t.k[5];
    let t0 = t.t0 as f64;
    let in_err = a < elen;
    t.error = in_err;
    // small ticks and holes while the disc can't read
    let mut hole = 1.0;
    if in_err && bursts > 0.0 {
        if t.burst == 0 && t.rng.f32() < bursts * 40.0 / sr {
            t.burst = (sr * (0.001 + t.rng.f32() * 0.004)) as u32;
        }
        if t.burst > 0 {
            t.burst -= 1;
            hole = 0.0;
        }
    }
    t.gate += (hole - t.gate) * coef(2000.0, sr);
    let c = coef(
        16000.0 * (1.0 - dark * 0.95) * (1.0 - 0.5 * dark * (a / elen).min(1.0)),
        sr,
    );
    let s = if in_err {
        match t.var {
            // hold the last good block
            0 => {
                let al = a % blk;
                if al < 1.0 {
                    t.jumps += 1;
                }
                t.loop_len = blk;
                t.loop_pos = al / blk;
                let pos = t0 - f64::from(blk) + f64::from(al);
                t.lag = (w as f64 - pos) as f32;
                let s = Rings::read(&rg.inp, w, pos);
                let e = fade(al / blk, 30.0) * (1.0 - 0.45 * a / elen);
                [s[0] * e, s[1] * e]
            }
            // seek: the laser searches, tiny grains from the last bar
            1 => {
                let gl = (sr * 0.012) as u32;
                if t.age % gl == 0 {
                    t.pos = f64::from(t.rng.f32() * spb * 4.0);
                    t.jumps += 1;
                }
                t.loop_len = 0.0;
                let al = (t.age % gl) as f32;
                let pos = t0 - t.pos + f64::from(al);
                t.lag = (w as f64 - pos) as f32 + t.rng.f32() * spb;
                let s = Rings::read(&rg.inp, w, pos);
                let e = fade(al / gl as f32, 6.0) * (0.12 + 0.2 * bursts);
                [s[0] * e, s[1] * e]
            }
            // jump: read on from another block of the bar
            2 => {
                let nb = 1.0 + (t.r[0] * (1.0 + range * 15.0)).floor();
                if t.age == 0 {
                    t.jumps += 1;
                }
                let pos = t0 - f64::from(nb * blk) + f64::from(a);
                t.lag = (w as f64 - pos) as f32;
                let s = Rings::read(&rg.inp, w, pos);
                let e = if a < 64.0 { a / 64.0 } else { 1.0 };
                [s[0] * e, s[1] * e]
            }
            // smear: interpolation at a low rate
            _ => {
                let rate = 3000.0 * (1.0 - dark * 0.85);
                t.acc += rate / sr;
                if t.acc >= 1.0 {
                    t.acc -= t.acc.floor();
                    t.held_prev = t.held;
                    t.held = x;
                }
                t.lag = a;
                let mut o = [0.0; 2];
                for ch in 0..2 {
                    o[ch] = t.held_prev[ch] + (t.held[ch] - t.held_prev[ch]) * t.acc;
                }
                o
            }
        }
    } else {
        // rejoin: hard, or spinning up from where the error started
        let b = a - elen;
        t.loop_len = 0.0;
        if rejoin < 0.05 {
            t.lag = 0.0;
            x
        } else {
            let rt = rejoin * spb;
            let sp = (b / rt).min(1.0).powf(1.5);
            t.pos += f64::from(sp);
            let pos = (t0 + f64::from(elen) + t.pos).min(w as f64);
            t.lag = (w as f64 - pos) as f32;
            let s = Rings::read(&rg.inp, w, pos);
            let g = (sp * 4.0).min(1.0);
            [s[0] * g, s[1] * g]
        }
    };
    let k = if in_err { 1.0 } else { 0.0 };
    let mut o = [0.0; 2];
    for ch in 0..2 {
        let f = lp1(
            &mut t.lp[ch],
            s[ch],
            if in_err { c } else { coef(20000.0, sr) },
        );
        let v = s[ch] + (f - s[ch]) * k;
        o[ch] = v * t.gate * fade_out(ph, 80.0);
    }
    o
}

// ------------------------------------------------------------------ motion

/// The motion loops over the device output: show that loop on the disc, count every restart.
fn mark_loop(t: &mut Trig, al: f32, lm: f32) {
    if al < 1.0 && t.age > 0 {
        t.jumps += 1;
    }
    t.loop_len = lm;
    t.loop_pos = al / lm;
}

fn render_motion(t: &mut Trig, rg: &Rings, w: u64, d: [f32; 2]) -> [f32; 2] {
    if t.motion == Motion::Off {
        return d;
    }
    let a = t.age as f32;
    let ph = a / t.len as f32;
    let lm = t.m_len as f32;
    let t0 = t.t0 as f64;
    match t.motion {
        Motion::Repeat => {
            let n = (a / lm).floor();
            let al = a - n * lm;
            mark_loop(t, al, lm);
            let phl = al / lm;
            let e = if n < 0.5 {
                fade_out(phl, 40.0)
            } else {
                fade(phl, 40.0)
            };
            let g = (1.0 - t.m_amt * 0.5).powf(n) * e;
            let s = Rings::read(&rg.wet, w, t0 + f64::from(al));
            [s[0] * g, s[1] * g]
        }
        Motion::Roll => {
            let n = (a / lm).floor();
            let al = a - n * lm;
            mark_loop(t, al, lm);
            let phl = al / lm;
            let e = if n < 0.5 {
                fade_out(phl, 60.0)
            } else {
                fade(phl, 60.0)
            };
            let ramp = if t.m_up { ph } else { 1.0 - ph };
            let g = (1.0 - t.m_amt + t.m_amt * (0.15 + 0.85 * ramp)) * e;
            let s = Rings::read(&rg.wet, w, t0 + f64::from(al));
            [s[0] * g, s[1] * g]
        }
        Motion::Stretch => {
            let gl = (lm * 0.6).max(64.0);
            mark_loop(t, a % gl, gl);
            let crawl = 1.0 / 16.0 + t.m_amt * (0.5 - 1.0 / 16.0);
            let mut o = [0.0; 2];
            for k in 0..2 {
                let ak = a + gl * 0.5 * k as f32;
                let gp = (ak % gl) / gl;
                let start = ((ak / gl).floor() * gl) * crawl;
                let pos = t0 + f64::from(start + gp * gl);
                let win = (std::f32::consts::PI * gp).sin();
                let s = Rings::read(&rg.wet, w, pos);
                o[0] += s[0] * win;
                o[1] += s[1] * win;
            }
            let e = fade_out(ph, 60.0);
            [o[0] * 0.75 * e, o[1] * 0.75 * e]
        }
        Motion::Off => d,
    }
}

// ------------------------------------------------------------------ engine

pub struct Engine {
    pub stages: Vec<Stage>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Engine {
            stages: (0..MAX_LANES).map(|_| Stage::new()).collect(),
        }
    }

    pub fn reset(&mut self) {
        for s in self.stages.iter_mut() {
            s.reset();
        }
    }

    pub fn process(&mut self, x: [f32; 2], beat: f64, pat: &Pattern, g: &Globals) -> [f32; 2] {
        let mut y = x;
        for (i, st) in self.stages.iter_mut().enumerate() {
            let lane = &pat.lanes[i];
            if i < pat.count() && lane.on {
                y = st.process(y, beat, lane, i, g);
            } else {
                // keep the ring and step clock running so a lane can join cleanly
                st.w += 1;
                st.rings.inp[(st.w & MASK) as usize] = y;
                st.rings.wet[(st.w & MASK) as usize] = y;
                st.cur.active = false;
                st.vis = LaneVis {
                    step: -1,
                    ..LaneVis::default()
                };
            }
        }
        y
    }

    /// Transport stopped: no steps, no triggers, the input passes through. The rings keep
    /// recording so the first trigger after play has fresh audio.
    pub fn idle(&mut self, x: [f32; 2]) {
        for st in self.stages.iter_mut() {
            st.w += 1;
            st.rings.inp[(st.w & MASK) as usize] = x;
            st.rings.wet[(st.w & MASK) as usize] = x;
            st.vis.active = false;
        }
    }

    /// The lane the disc follows: the last one with a running trigger, else lane A.
    pub fn lead(&self, pat: &Pattern) -> usize {
        (0..pat.count())
            .rev()
            .find(|i| self.stages[*i].vis.active)
            .unwrap_or(0)
    }
}
