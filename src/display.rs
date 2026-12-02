//! Little instrument displays, rendered pixel-native: every knob draws what it does
//! into a small palette-indexed canvas (no antialiasing, Bayer-ordered dither, 1-px lines)
//! that the window scales up by an integer factor. Three looks share the drawings:
//! dither (dark, white dots, one red accent), plot (paper, black ink lines, red),
//! phosphor (green on black).

use crate::pattern::*;

pub const CW: usize = 75;
pub const CH: usize = 40;

/// Palette indices.
pub const BG: u8 = 0;
pub const INK: u8 = 1;
pub const DIMI: u8 = 2;
pub const ACC: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Dither,
    Plot,
    Phosphor,
}

impl Look {
    pub const ALL: [Look; 3] = [Look::Dither, Look::Plot, Look::Phosphor];
    pub fn name(self) -> &'static str {
        match self {
            Look::Dither => "dither",
            Look::Plot => "plot",
            Look::Phosphor => "phosphor",
        }
    }
    pub fn tip(self) -> &'static str {
        match self {
            Look::Dither => {
                "dither: light like the plugin, black dot raster, red for what is active."
            }
            Look::Plot => "plot: paper and ink like a pen plotter, lines instead of areas.",
            Look::Phosphor => "phosphor: green CRT screen.",
        }
    }
    pub fn palette(self) -> [[u8; 3]; 4] {
        match self {
            Look::Dither => [
                [0xE6, 0xE6, 0xE6],
                [0, 0, 0],
                [0x8A, 0x8A, 0x8A],
                [0xAA, 0, 0],
            ],
            Look::Plot => [
                [232, 230, 222],
                [20, 20, 20],
                [150, 148, 140],
                [200, 30, 30],
            ],
            Look::Phosphor => [[4, 14, 6], [120, 255, 140], [30, 110, 50], [220, 255, 220]],
        }
    }
    pub fn from_index(i: u8) -> Look {
        Look::ALL[(i as usize).min(2)]
    }
}

const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

pub struct Canvas {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
    pub look: Look,
}

impl Canvas {
    pub fn new(look: Look, w: usize, h: usize) -> Self {
        Canvas {
            w,
            h,
            px: vec![BG; w * h],
            look,
        }
    }
    pub fn set(&mut self, x: i32, y: i32, c: u8) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            self.px[y as usize * self.w + x as usize] = c;
        }
    }
    /// Fill with an ordered dither of density 0..1 (plot look hatches instead).
    pub fn shade(&mut self, x: i32, y: i32, c: u8, d: f32) {
        let on = match self.look {
            Look::Plot => {
                // diagonal hatching, denser with d
                let gap = (6.0 - d * 5.0).round().max(1.0) as i32;
                (x + y).rem_euclid(gap) == 0
            }
            _ => f32::from(BAYER[(y & 3) as usize][(x & 3) as usize]) + 0.5 < d * 16.0,
        };
        if on {
            self.set(x, y, c);
        }
    }
    pub fn rect_shade(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: u8, d: f32) {
        for y in y0.min(y1)..=y0.max(y1) {
            for x in x0.min(x1)..=x0.max(x1) {
                self.shade(x, y, c, d);
            }
        }
    }
    pub fn rect_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: u8) {
        self.line(x0, y0, x1, y0, c);
        self.line(x1, y0, x1, y1, c);
        self.line(x1, y1, x0, y1, c);
        self.line(x0, y1, x0, y0, c);
    }
    /// Shaded column, or (plot) an outline with nested rectangles.
    pub fn bar(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: u8, d: f32) {
        match self.look {
            Look::Plot => {
                let (mut a, mut b, mut cc, mut dd) =
                    (x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
                let n = (1.0 + d * 3.0) as i32;
                for _ in 0..n {
                    if a > cc || b > dd {
                        break;
                    }
                    self.rect_line(a, b, cc, dd, c);
                    a += 2;
                    b += 2;
                    cc -= 2;
                    dd -= 2;
                }
            }
            _ => self.rect_shade(x0, y0, x1, y1, c, d),
        }
    }
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: u8) {
        let (mut x, mut y) = (x0, y0);
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            self.set(x, y, c);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }
    /// Polyline through f(t) for t in 0..1 across the width, y in 0..1 (1 = top).
    pub fn plot(&mut self, x0: i32, x1: i32, y0: i32, y1: i32, c: u8, f: impl Fn(f32) -> f32) {
        let mut prev: Option<(i32, i32)> = None;
        for x in x0..=x1 {
            let t = (x - x0) as f32 / (x1 - x0).max(1) as f32;
            let v = f(t).clamp(-0.2, 1.2);
            let y = y1 - ((y1 - y0) as f32 * v).round() as i32;
            if let Some((px, py)) = prev {
                self.line(px, py, x, y, c);
            } else {
                self.set(x, y, c);
            }
            prev = Some((x, y));
        }
    }
    /// Area under f, shaded (dither) or as vertical strokes every other column (plot).
    pub fn area(
        &mut self,
        x0: i32,
        x1: i32,
        y0: i32,
        y1: i32,
        c: u8,
        d: f32,
        f: impl Fn(f32) -> f32,
    ) {
        for x in x0..=x1 {
            let t = (x - x0) as f32 / (x1 - x0).max(1) as f32;
            let v = f(t).clamp(0.0, 1.0);
            let top = y1 - ((y1 - y0) as f32 * v).round() as i32;
            if self.look == Look::Plot {
                if x % 3 == 0 {
                    self.line(x, top, x, y1, c);
                }
            } else {
                for y in top..=y1 {
                    self.shade(x, y, c, d);
                }
            }
        }
        self.plot(x0, x1, y0, y1, c, f);
    }
    pub fn vline_dashed(&mut self, x: i32, c: u8) {
        for y in (0..self.h as i32).step_by(2) {
            self.set(x, y, c);
        }
    }
    pub fn rgba(&self) -> Vec<[u8; 3]> {
        let pal = self.look.palette();
        self.px.iter().map(|i| pal[*i as usize]).collect()
    }
}

fn hash(n: u32) -> f32 {
    let mut z = (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
    z = (z ^ (z >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    ((z >> 40) as f32) / (1u64 << 24) as f32
}

/// A small waveform used by several displays: a decaying hit plus a tone.
fn wave(t: f32) -> f32 {
    let e = (-t * 3.0).exp();
    (t * 26.0).sin() * (0.35 + 0.65 * e) * 0.5
}

const L: i32 = 2;
const R: i32 = CW as i32 - 3;
const T: i32 = 2;
const B: i32 = CH as i32 - 3;
const MID: i32 = (CH as i32) / 2;

/// Draw the display of knob `i` of `dev`. `k` = all six knob values (so a display can show
/// the whole gesture), `play` = where the running trigger is (0..1) or < 0 when idle,
/// `tick` = a slow frame counter for idle motion.
pub fn knob(c: &mut Canvas, dev: Device, var: u8, i: usize, k: &[f32; NK], play: f32, tick: u32) {
    let v = k[i];
    match dev {
        Device::Skip => skip(c, var, i, v, k, play, tick),
        Device::Scratch => scratch(c, i, v, k, play),
        Device::Spin => spin(c, var, i, v, k, play),
        Device::Crush => crush(c, i, v, k, play, tick),
        Device::Error => error(c, i, v, k, play, tick),
    }
}

fn playhead(c: &mut Canvas, play: f32) {
    if play >= 0.0 {
        let x = L + ((R - L) as f32 * play) as i32;
        c.line(x, T, x, B, ACC);
    }
}

fn skip(c: &mut Canvas, var: u8, i: usize, v: f32, k: &[f32; NK], play: f32, tick: u32) {
    let rev_s = 0.12 + 0.17 * k[0];
    match i {
        // radius: a quarter of the disc, tracks as arcs, the laser at its radius
        0 => {
            let (cx, cy) = (L, B + 30);
            for ring in 0..12 {
                let r = 14.0 + ring as f32 * 4.6;
                let col = if ring % 3 == 0 { INK } else { DIMI };
                for s in 0..90 {
                    let a = -std::f32::consts::FRAC_PI_2 * (s as f32 / 89.0);
                    c.set(cx + (a.cos() * r) as i32, cy + (a.sin() * r) as i32, col);
                }
            }
            let r = 14.0 + v * 50.0;
            let a: f32 = -0.5;
            let (lx, ly) = (cx + (a.cos() * r) as i32, cy + (a.sin() * r) as i32);
            c.rect_shade(lx - 1, ly - 1, lx + 1, ly + 1, ACC, 1.0);
            // one revolution as a red arc on that track
            for s in 0..60 {
                let aa = a - (s as f32 / 59.0) * 1.0 * (1.0 - v * 0.4);
                c.set(
                    cx + (aa.cos() * (r + 3.0)) as i32,
                    cy + (aa.sin() * (r + 3.0)) as i32,
                    ACC,
                );
            }
        }
        // sync: beat grid on top, landings below: free = drifting, synced = on the grid
        1 => {
            let syn = pick(SYNCS, v);
            for b in 0..=8 {
                let x = L + (R - L) * b / 8;
                c.line(x, T, x, T + if b % 4 == 0 { 6 } else { 3 }, DIMI);
            }
            let step = if syn == 0 {
                rev_s / 2.0 / 0.25 * (R - L) as f32 / 8.0
            } else {
                SYNC_BEATS[syn] as f32 * 4.0 * (R - L) as f32 / 8.0 / 1.0
            };
            let mut x = L as f32;
            let mut n = 0;
            while x <= R as f32 && n < 40 {
                let xi = x as i32;
                c.line(xi, MID - 2, xi, B, if syn == 0 { INK } else { ACC });
                x += step.max(2.0);
                n += 1;
            }
            c.line(L, B, R, B, DIMI);
        }
        // gap: the signal with the mute hole at every jump
        2 => {
            let gap = 0.04 + v * 0.36;
            c.area(L, R, T + 4, B, INK, 0.55, |t| {
                let ph = (t * 3.0).fract();
                if ph < gap {
                    0.0
                } else {
                    0.5 + wave(ph) * 0.9
                }
            });
            for j in 0..3 {
                let x = L + ((R - L) as f32 * j as f32 / 3.0) as i32;
                let w = ((R - L) as f32 / 3.0 * gap) as i32;
                c.line(x, T, x + w.max(1), T, ACC);
                c.line(x, T, x, T + 2, ACC);
                c.line(x + w.max(1), T, x + w.max(1), T + 2, ACC);
            }
        }
        // copy: the same slice four times, every copy coarser and darker
        3 => {
            for r in 0..4 {
                let y0 = T + r * 9;
                let deg = (v * r as f32 * 0.6).min(1.0);
                let lv = (16.0 - deg * 13.0).max(2.0);
                c.plot(
                    L,
                    R,
                    y0,
                    y0 + 7,
                    if r == 0 {
                        INK
                    } else if deg > 0.5 {
                        ACC
                    } else {
                        INK
                    },
                    |t| {
                        let q = 0.5 + wave(t) * 0.9;
                        let steps = (t * (60.0 - deg * 50.0)).floor() / (60.0 - deg * 50.0);
                        let q2 = 0.5 + wave(steps) * 0.9;
                        let q = q + (q2 - q) * deg;
                        (q * lv).round() / lv
                    },
                );
            }
        }
        // tracks: how many turns jump goes back: arcs leaping left
        4 => {
            let n = TRACK_N[pick(TRACKS, v)] as i32;
            c.line(L, B, R, B, DIMI);
            let w = ((R - L - 4) / 13).max(1);
            for j in 0..13 {
                let x = R - j * w;
                c.line(x, B - 2, x, B, if j < n { INK } else { DIMI });
            }
            let x1 = R;
            let x0 = R - n * w;
            let h = (6 + n * 2).min(B - T - 2);
            let mut prev = (x1, B - 3);
            for s in 1..=20 {
                let t = s as f32 / 20.0;
                let x = x1 + ((x0 - x1) as f32 * t) as i32;
                let y = B - 3 - ((t * std::f32::consts::PI).sin() * h as f32) as i32;
                c.line(prev.0, prev.1, x, y, ACC);
                prev = (x, y);
            }
        }
        // drift: where the laser lands, scattered around the track
        _ => {
            c.line(L, MID, R, MID, DIMI);
            let cx = (L + R) / 2;
            c.line(cx, T, cx, B, DIMI);
            for j in 0..28 {
                let a = hash(j * 7) * std::f32::consts::TAU;
                let r = hash(j * 13 + 1) * v * 16.0 + 0.5;
                let x = cx + (a.cos() * r * 2.0) as i32;
                let y = MID + (a.sin() * r) as i32;
                c.set(x, y, INK);
            }
            let a = hash(tick / 12) * std::f32::consts::TAU;
            let r = hash(tick / 12 + 99) * v * 16.0;
            let (x, y) = (cx + (a.cos() * r * 2.0) as i32, MID + (a.sin() * r) as i32);
            c.rect_shade(x - 1, y - 1, x + 1, y + 1, ACC, 1.0);
        }
    }
    let _ = var;
    if i == 2 || i == 3 {
        playhead(c, play);
    }
}

/// The hand on the disc: position over the trigger.
fn hand(k: &[f32; NK], t: f32) -> f32 {
    let cyc = CYCLE_N[pick(CYCLES, k[1])];
    let q = (t * cyc).fract();
    let x = 1.0 - (2.0 * q - 1.0).abs();
    let s = 0.5 - 0.5 * (std::f32::consts::PI * x).cos();
    let h = x + (s - x) * k[2];
    (0.15 + 0.85 * k[0]) * h
}

fn scratch(c: &mut Canvas, i: usize, v: f32, k: &[f32; NK], play: f32) {
    match i {
        // depth / cycles / curve: the hand movement, the knob's part in red
        0..=2 => {
            c.line(L, B, R, B, DIMI);
            c.area(L, R, T, B, INK, 0.3, |t| hand(k, t));
            match i {
                // depth: how far back the hand pulls, as a bracket
                0 => {
                    let y = B - ((B - T) as f32 * (0.15 + 0.85 * v)) as i32;
                    c.line(L, y, R, y, ACC);
                    c.line(R - 1, y, R - 1, B, ACC);
                    c.line(R - 3, y, R, y, ACC);
                }
                // cycles: a mark at every turn of the hand
                1 => {
                    let cyc = CYCLE_N[pick(CYCLES, v)] as i32;
                    for j in 0..=cyc {
                        let x = L + (R - L) * j / cyc;
                        c.line(x, B - 3, x, B, ACC);
                        c.set(x, T, ACC);
                    }
                    c.plot(L, R, T, B, ACC, |t| hand(k, t));
                }
                // curve: straight movement in grey, the real arm in red
                _ => {
                    let mut kk = *k;
                    kk[2] = 0.0;
                    c.plot(L, R, T, B, DIMI, |t| hand(&kk, t));
                    c.plot(L, R, T, B, ACC, |t| hand(k, t));
                }
            }
        }
        // cut: the crossfader: open blocks under the movement
        3 => {
            c.plot(L, R, T, B - 8, INK, |t| hand(k, t));
            let cyc = CYCLE_N[pick(CYCLES, k[1])];
            for x in L..=R {
                let t = (x - L) as f32 / (R - L) as f32;
                let chop = (t * cyc * 8.0).fract() > v * 0.8;
                if chop {
                    c.line(x, B - 5, x, B, INK);
                } else {
                    c.set(x, B, ACC);
                }
            }
        }
        // frames: the movement as CD frames: a staircase
        4 => {
            c.plot(L, R, T, B, DIMI, |t| hand(k, t));
            let n = (4.0 + (1.0 - v) * 30.0) as i32;
            c.plot(L, R, T, B, ACC, |t| {
                let q = (t * n as f32).floor() / n as f32;
                hand(k, q)
            });
        }
        // tone: brightness against hand speed
        _ => {
            for x in L..=R {
                let s = (x - L) as f32 / (R - L) as f32;
                let hz = 0.1 + 0.9 * s.powf(0.5 + v * 2.0);
                let top = B - ((B - T) as f32 * hz) as i32;
                for y in top..=B {
                    c.shade(
                        x,
                        y,
                        INK,
                        0.25 + 0.5 * (1.0 - (y - top) as f32 / (B - T) as f32),
                    );
                }
            }
            c.plot(L, R, T, B, ACC, |s| 0.1 + 0.9 * s.powf(0.5 + v * 2.0));
        }
    }
    if i < 3 {
        playhead(c, play);
    }
}

fn spin_speed(var: u8, k: &[f32; NK], t: f32) -> f32 {
    let time = 0.15 + 0.85 * k[0];
    let e = 0.4 + k[1] * 2.6;
    let floor = k[5] * 0.9;
    let x = (t / time).min(1.0);
    let s = match var {
        1 => floor + (1.0 - floor) * x.powf(e),
        2 => {
            let h = (t * 2.0).min(1.999);
            if h < 1.0 {
                floor + (1.0 - floor) * (1.0 - h).powf(e)
            } else {
                floor + (1.0 - floor) * (h - 1.0).powf(e)
            }
        }
        3 => {
            1.0 + ((t * 9.0).floor().sin() * 43758.5).fract().abs() * (0.2 + k[0] * 0.9) * 0.5
                - 0.25
        }
        _ => floor + (1.0 - floor) * (1.0 - x).powf(e),
    };
    if k[2] > 0.02 {
        let lv = 24.0 - k[2] * 20.0;
        (s * lv).round() / lv
    } else {
        s
    }
}

fn spin(c: &mut Canvas, var: u8, i: usize, v: f32, k: &[f32; NK], play: f32) {
    let sp = |t: f32| spin_speed(var, k, t) * 0.9;
    match i {
        // time / curve / steps / floor: the speed curve, the knob's part highlighted
        0 | 1 | 2 | 5 => {
            c.line(L, B, R, B, DIMI);
            c.area(L, R, T, B, INK, 0.3, sp);
            match i {
                0 => {
                    let x = L + ((R - L) as f32 * (0.15 + 0.85 * v)) as i32;
                    c.vline_dashed(x, ACC);
                }
                5 => {
                    let y = B - ((B - T) as f32 * v * 0.9 * 0.9) as i32;
                    c.line(L, y, R, y, ACC);
                }
                _ => c.plot(L, R, T, B, ACC, sp),
            }
        }
        // stutter: the frames as blocks; repeated ones in red, more where the disc is slow
        3 => {
            let n = 18;
            let w = (R - L) / n;
            for j in 0..n {
                let t = j as f32 / n as f32;
                let s = spin_speed(var, k, t).min(1.0);
                let rep = hash(j as u32 * 31) < v * (1.0 - s) * 1.6;
                let h = ((B - T) as f32 * (0.25 + 0.75 * s)) as i32;
                let x = L + j * w;
                c.bar(
                    x,
                    B - h,
                    x + w - 2,
                    B,
                    if rep { ACC } else { INK },
                    if rep { 0.9 } else { 0.45 },
                );
            }
        }
        // crush: bits vanish as the disc slows: the curve as coarse levels
        _ => {
            c.plot(L, R, T, B, DIMI, sp);
            c.plot(L, R, T, B, ACC, |t| {
                let s = spin_speed(var, k, t).min(1.0);
                let bits = 16.0 - v * (1.0 - s) * 13.0;
                let lv = 2f32.powf(bits.min(6.0) - 1.0);
                0.5 + ((t * 40.0).sin() * 0.4 * s * lv).round() / lv
            });
        }
    }
    playhead(c, play);
}

fn crush(c: &mut Canvas, i: usize, v: f32, k: &[f32; NK], play: f32, tick: u32) {
    let sine = |t: f32| 0.5 + 0.42 * (t * std::f32::consts::TAU * 2.0).sin();
    match i {
        // rate: the converter holds each sample: wide steps at low rates
        0 => {
            c.plot(L, R, T, B, DIMI, sine);
            let n = (3.0 + (1.0 - v).powi(2) * 40.0) as i32;
            c.plot(L, R, T, B, ACC, |t| sine((t * n as f32).floor() / n as f32));
        }
        // bits: the same sine on fewer levels
        1 => {
            let lv = 2f32.powf((crush_bits(v) - 1.0) * 0.3).max(1.0);
            for j in 0..=(lv as i32).min(16) {
                let y = B - ((B - T) as f32 * j as f32 / lv) as i32;
                c.line(L, y, L + 2, y, DIMI);
            }
            c.plot(L, R, T, B, DIMI, sine);
            c.plot(L, R, T, B, ACC, |t| (sine(t) * lv).round() / lv);
        }
        // tone: the output filter over the spectrum, with alias images in the dither
        2 => {
            let cut = 0.2 + v * 0.8;
            for x in L..=R {
                let f = (x - L) as f32 / (R - L) as f32;
                let img = ((f * 7.0).fract() - 0.5).abs() < 0.08;
                let lvl = if img { 0.85 } else { 0.35 };
                let g = if f < cut {
                    1.0
                } else {
                    (1.0 - (f - cut) * 4.0).max(0.0)
                };
                let top = B - ((B - T) as f32 * lvl * g) as i32;
                for y in top..=B {
                    c.shade(x, y, INK, 0.5);
                }
            }
            c.plot(L, R, T, B, ACC, |f| {
                if f < cut {
                    0.95
                } else {
                    (0.95 - (f - cut) * 4.0).max(0.0)
                }
            });
        }
        // drive: the transfer curve
        3 => {
            c.line(L, MID, R, MID, DIMI);
            c.line((L + R) / 2, T, (L + R) / 2, B, DIMI);
            let g = 1.0 + v * 5.0;
            c.plot(L, R, T, B, ACC, |t| {
                let x = t * 2.0 - 1.0;
                0.5 + (x * g).tanh() / g.tanh() * 0.45
            });
        }
        // glitch: 16 bit words, flipped bits in red
        4 => {
            for row in 0..8 {
                for b in 0..16 {
                    let x = L + 1 + b * 4;
                    let y = T + 1 + row * 4;
                    let n = (row * 16 + b) as u32 + (tick / 6) * 131;
                    let on = hash(n) < 0.5;
                    let flip = hash(n ^ 0x5555) < v * 0.18;
                    let col = if flip {
                        ACC
                    } else if on {
                        INK
                    } else {
                        DIMI
                    };
                    if flip || on {
                        c.rect_shade(x, y, x + 2, y + 2, col, if flip { 1.0 } else { 0.8 });
                    } else {
                        c.set(x + 1, y + 1, col);
                    }
                }
            }
        }
        // sweep: the rate over the trigger
        _ => {
            let s = (v - 0.5) * 2.0;
            let r0 = k[0];
            c.line(L, B, R, B, DIMI);
            c.area(L, R, T, B, INK, 0.25, |t| {
                1.0 - (r0 + s * t * 0.6).clamp(0.0, 1.0)
            });
            c.plot(L, R, T, B, ACC, |t| {
                1.0 - (r0 + s * t * 0.6).clamp(0.0, 1.0)
            });
            playhead(c, play);
        }
    }
    if i < 2 {
        playhead(c, play);
    }
}

fn error(c: &mut Canvas, i: usize, v: f32, k: &[f32; NK], play: f32, tick: u32) {
    let elen = 0.2 + 0.8 * k[0];
    match i {
        // length: the error region, then the music comes back
        0 => {
            let xe = L + ((R - L) as f32 * (0.2 + 0.8 * v)) as i32;
            c.area(L, R, T + 6, B, INK, 0.45, |t| {
                0.5 + wave((t * 4.0).fract()) * 0.9
            });
            for x in L..=xe {
                for y in T..=B {
                    if (x + y) % 2 == 0 {
                        c.set(x, y, BG);
                    }
                }
            }
            c.line(L, T + 2, xe, T + 2, ACC);
            c.line(xe, T, xe, B, ACC);
        }
        // block: the size of what is held or searched
        1 => {
            let b = pick(BLOCKS, v);
            let n = 2i32.pow(b as u32 + 1);
            let w = ((R - L) / n).max(1);
            for j in 0..n {
                let x = L + j * w;
                if j == n - 1 {
                    c.bar(x, T + 6, x + w - 2, B, ACC, 0.9);
                } else {
                    c.rect_line(x, T + 6, x + w - 2, B, INK);
                    c.rect_shade(x + 2, T + 8, x + w - 4, B - 2, DIMI, 0.5);
                }
            }
        }
        // dark: the spectrum tilts down
        2 => {
            c.area(L, R, T, B, INK, 0.4, |f| {
                (0.9 - f * v * 1.4).max(0.05) * (0.7 + 0.3 * ((f * 23.0).sin().abs()))
            });
            c.plot(L, R, T, B, ACC, |f| (0.9 - f * v * 1.4).max(0.05));
        }
        // bursts: ticks and holes while the disc can't read
        3 => {
            c.line(L, MID, R, MID, DIMI);
            let n = (v * 40.0) as u32;
            for j in 0..n {
                let x = L + (hash(j * 17 + tick / 8) * (R - L) as f32) as i32;
                let h = 3 + (hash(j * 5 + 3) * 12.0) as i32;
                c.line(
                    x,
                    MID - h,
                    x,
                    MID + h,
                    if hash(j + 77) < 0.3 { ACC } else { INK },
                );
            }
        }
        // rejoin: hard back, or spinning up
        4 => {
            let xe = L + ((R - L) as f32 * elen.min(0.7)) as i32;
            c.line(L, B, xe, B, DIMI);
            c.plot(xe, R, T, B, ACC, |t| {
                if v < 0.05 {
                    1.0
                } else {
                    (t / (v * 0.9 + 0.05)).min(1.0).powf(1.5)
                }
            });
            c.vline_dashed(xe, DIMI);
        }
        // range: how far jump may land, arcs back over the bar
        _ => {
            c.line(L, B, R, B, DIMI);
            let n = 1 + (v * 6.0) as i32;
            for j in 0..n {
                let x0 = R - 4 - (j + 1) * ((R - L - 6) / 7);
                let h = 4 + j * 4;
                let mut prev = (R - 2, B - 1);
                for s in 1..=16 {
                    let t = s as f32 / 16.0;
                    let x = R - 2 + ((x0 - R + 2) as f32 * t) as i32;
                    let y = B - 1 - ((t * std::f32::consts::PI).sin() * h as f32) as i32;
                    c.line(prev.0, prev.1, x, y, if j == n - 1 { ACC } else { INK });
                    prev = (x, y);
                }
            }
        }
    }
    if i == 0 || i == 4 {
        playhead(c, play);
    }
}

/// The fill row: every lane cycle as a block, the fill cycles with their last steps marked.
pub fn fill(c: &mut Canvas, lane: &Lane, play_cycle: i64, play_step: i32) {
    let (fl, fr, ft, fb) = (1, c.w as i32 - 2, 1, c.h as i32 - 2);
    let every = i64::from(FILL_EVERY[lane.fill_every as usize]);
    let cycles = (every * 2).clamp(2, 16);
    let w = ((fr - fl + 1) as i64 / cycles) as i32;
    let flen = i64::from(FILL_LEN[lane.fill_len as usize]).min(i64::from(lane.len));
    for cy in 0..cycles {
        let x0 = fl + cy as i32 * w;
        let x1 = x0 + w - 2;
        let is_fill = (cy + 1) % every == 0;
        let cur = play_cycle >= 0 && cy == play_cycle.rem_euclid(cycles);
        if lane.fill_on && !is_fill {
            c.rect_line(x0, ft + 4, x1, fb, DIMI);
        } else {
            c.bar(x0, ft + 4, x1, fb, INK, 0.3);
        }
        if is_fill {
            let fw = ((w - 2) as f32 * flen as f32 / f32::from(lane.len)).max(1.0) as i32;
            let h = ((fb - ft - 4) as f32 * (0.5 + 0.5 * lane.fill_amt)) as i32;
            c.bar(x1 - fw, fb - h, x1, fb, ACC, 0.9);
        }
        if cur {
            c.line(x0, ft + 1, x1, ft + 1, ACC);
            if play_step >= 0 {
                let x = x0 + ((w - 2) as f32 * play_step as f32 / f32::from(lane.len)) as i32;
                c.line(x, ft, x, fb, ACC);
            }
        }
    }
}

/// The motion dice: one column per loop length (1/4 … 1/64), height = probability.
/// The chosen length is outlined, the one playing now is red. Off = grey.
pub fn dice(c: &mut Canvas, rate: u8, dice: f32, playing: i32, on: bool) {
    let w = motion_weights(rate, dice);
    let max = w.iter().cloned().fold(0.0f32, f32::max).max(1e-6);
    let (fl, fr, ft, fb) = (1, c.w as i32 - 2, 1, c.h as i32 - 2);
    let n = w.len() as i32;
    let cw = (fr - fl + 1) / n;
    for (i, wv) in w.iter().enumerate() {
        let x0 = fl + i as i32 * cw;
        let x1 = x0 + cw - 2;
        c.line(x0, fb, x1, fb, DIMI);
        let h = ((fb - ft) as f32 * (wv / max)).round() as i32;
        if h <= 0 {
            continue;
        }
        let col = if !on {
            DIMI
        } else if i as i32 == playing {
            ACC
        } else {
            INK
        };
        if i as u8 == rate {
            c.rect_line(x0, fb - h, x1, fb, col);
            c.rect_shade(
                x0 + 1,
                fb - h + 1,
                x1 - 1,
                fb - 1,
                col,
                if i as i32 == playing { 1.0 } else { 0.5 },
            );
        } else {
            c.bar(
                x0,
                fb - h,
                x1,
                fb,
                col,
                if i as i32 == playing { 1.0 } else { 0.45 },
            );
        }
    }
}
