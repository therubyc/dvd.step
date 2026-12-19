//! The pattern: up to three lanes in series, each lane is one device.
//! A device has four variants and six knobs. Steps switch the variant, carry a trig
//! condition (drum machine style) and can lock knobs (sampler-groovebox style parameter locks).
//! Every lane can add a glitch-repeat style motion (repeat / roll / stretch) and a fill.
//!
//! Everything is fixed-size so the audio thread can copy it without allocating.

use serde::{Deserialize, Serialize};

pub const MAX_LANES: usize = 3;
pub const MAX_STEPS: usize = 32;
pub const NK: usize = 6;
pub const NV: usize = 4;
/// Variant index meaning "a different variant on every trigger".
pub const VAR_RND: u8 = 4;
/// Lock value meaning "use the lane knob".
pub const NO_LOCK: f32 = -1.0;

// ------------------------------------------------------------------ devices

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Device {
    Skip,
    Scratch,
    Spin,
    Crush,
    Error,
}

/// How a knob shows its 0..1 value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Pct,
    /// Stepped: the value picks one of the labels.
    Pick(&'static [&'static str]),
    /// -n .. +n semitones.
    Semi(f32),
    /// 0..1 as -100 .. +100 %.
    Bi,
    /// Sample rate, 44.1 kHz down to ~2 kHz.
    Rate,
    /// Bit depth 16 .. 1.
    Bits,
}

#[derive(Clone, Copy, Debug)]
pub struct Knob {
    pub name: &'static str,
    pub tip: &'static str,
    pub def: f32,
    pub unit: Unit,
    /// How much the global Wear fader pushes this knob (can be negative).
    pub wear: f32,
}

pub const CYCLES: &[&str] = &["1", "2", "3", "4", "6", "8"];
pub const CYCLE_N: [f32; 6] = [1.0, 2.0, 3.0, 4.0, 6.0, 8.0];
pub const BLOCKS: &[&str] = &["1/8", "1/16", "1/32", "1/64", "1/128"];
pub const BLOCK_BEATS: [f64; 5] = [0.5, 0.25, 0.125, 0.0625, 0.03125];

const fn k(name: &'static str, def: f32, unit: Unit, wear: f32, tip: &'static str) -> Knob {
    Knob {
        name,
        tip,
        def,
        unit,
        wear,
    }
}

const SKIP_K: [Knob; NK] = [
    k("Radius", 0.5, Unit::Pct, 0.0, "Radius: where the laser sits on the disc. Inside, one revolution is short (120 ms), outside long (290 ms). The jump is one revolution, off the grid, like a real CD."),
    k("Sync", 0.1, Unit::Pick(SYNCS), 0.0, "Sync: free = a real revolution. Otherwise the jump length snaps to the grid."),
    k("Gap", 0.35, Unit::Pct, 0.3, "Gap: the player mutes briefly while it finds the track, 0 to 20 ms. That is the typical stutter."),
    k("Copy", 0.2, Unit::Pct, 0.6, "Copy: every round is a worse copy (fewer bits, darker)."),
    k("Tracks", 0.3, Unit::Pick(TRACKS), 0.3, "Tracks: how many revolutions jump goes back."),
    k("Drift", 0.3, Unit::Pct, 0.5, "Drift: the laser never lands in quite the same place. Length and start of every round wander."),
];
pub const SYNCS: &[&str] = &["free", "1/32", "1/16", "1/8", "1/4"];
pub const SYNC_BEATS: [f64; 5] = [0.0, 0.125, 0.25, 0.5, 1.0];
pub const TRACKS: &[&str] = &["1", "2", "3", "5", "8", "13"];
pub const TRACK_N: [f32; 6] = [1.0, 2.0, 3.0, 5.0, 8.0, 13.0];
const SCRATCH_K: [Knob; NK] = [
    k(
        "Depth",
        0.5,
        Unit::Pct,
        0.2,
        "Depth: how far the hand pulls the disc back.",
    ),
    k(
        "Cycles",
        0.2,
        Unit::Pick(CYCLES),
        0.3,
        "Cycles: back-and-forth movements per trigger.",
    ),
    k(
        "Curve",
        0.5,
        Unit::Pct,
        0.0,
        "Curve: shape of the hand movement, straight or round like a real arm.",
    ),
    k(
        "Cut",
        0.5,
        Unit::Pct,
        0.2,
        "Cut: the crossfader. Cuts parts of the movement away (chirp, transformer).",
    ),
    k(
        "Frames",
        0.25,
        Unit::Pct,
        0.5,
        "Frames: DJ CD player jog wheel. The position jumps in CD frames instead of gliding.",
    ),
    k(
        "Tone",
        0.5,
        Unit::Pct,
        0.0,
        "Tone: slow movements sound duller, like a pickup.",
    ),
];
const SPIN_K: [Knob; NK] = [
    k(
        "Time",
        0.6,
        Unit::Pct,
        0.2,
        "Time: how much of the trigger the movement takes.",
    ),
    k("Curve", 0.5, Unit::Pct, 0.0, "Curve: brake early or late."),
    k(
        "Steps",
        0.4,
        Unit::Pct,
        0.4,
        "Steps: the speed drops in steps instead of gliding. That is the digital part.",
    ),
    k(
        "Stutter",
        0.3,
        Unit::Pct,
        0.5,
        "Stutter: the buffer runs dry and CD frames repeat, more the slower it gets.",
    ),
    k(
        "Crush",
        0.3,
        Unit::Pct,
        0.5,
        "Crush: fewer bits the slower the disc spins.",
    ),
    k(
        "Floor",
        0.0,
        Unit::Pct,
        0.0,
        "Floor: lowest speed. 0 = standstill, middle = one octave down.",
    ),
];
const CRUSH_K: [Knob; NK] = [
    k(
        "Rate",
        0.45,
        Unit::Rate,
        0.3,
        "Rate: sample rate, 44.1 kHz down to 2 kHz, with real converter filters.",
    ),
    k(
        "Bits",
        0.35,
        Unit::Bits,
        0.3,
        "Bits: bit depth, 16 down to 1.",
    ),
    k(
        "Tone",
        0.55,
        Unit::Pct,
        -0.1,
        "Tone: output filter. Left is dark like an old 12-bit sampler, right is open.",
    ),
    k(
        "Drive",
        0.3,
        Unit::Pct,
        0.2,
        "Drive: saturation before the converter.",
    ),
    k(
        "Glitch",
        0.1,
        Unit::Pct,
        0.5,
        "Glitch: analog dropouts (worn: also clock sag and dust). No digital clicks.",
    ),
    k(
        "Sweep",
        0.5,
        Unit::Bi,
        0.0,
        "Sweep: the rate moves up or down over each trigger. Middle = fixed.",
    ),
];
const ERROR_K: [Knob; NK] = [
    k(
        "Length",
        0.6,
        Unit::Pct,
        0.3,
        "Length: how long the error lasts before the disc reads again.",
    ),
    k(
        "Block",
        0.4,
        Unit::Pick(BLOCKS),
        0.2,
        "Block: size of the block that is held or searched.",
    ),
    k(
        "Dark",
        0.4,
        Unit::Pct,
        0.3,
        "Dark: how dull the concealed part sounds.",
    ),
    k(
        "Bursts",
        0.2,
        Unit::Pct,
        0.5,
        "Bursts: small ticks and dropouts during the error.",
    ),
    k(
        "Rejoin",
        0.4,
        Unit::Pct,
        0.0,
        "Rejoin: how the music comes back. Left is hard, right spins up.",
    ),
    k(
        "Range",
        0.5,
        Unit::Pct,
        0.3,
        "Range: how far jump may land within the bar.",
    ),
];

impl Device {
    pub const ALL: [Device; 5] = [
        Device::Skip,
        Device::Scratch,
        Device::Spin,
        Device::Crush,
        Device::Error,
    ];

    pub fn index(self) -> usize {
        Device::ALL.iter().position(|d| *d == self).unwrap_or(0)
    }
    pub fn from_index(i: usize) -> Device {
        Device::ALL[i.min(Device::ALL.len() - 1)]
    }
    pub fn glyph(self) -> &'static str {
        match self {
            Device::Skip => "↻",
            Device::Scratch => "◀",
            Device::Spin => "◎",
            Device::Crush => "▦",
            Device::Error => "⚠",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Device::Skip => "skip",
            Device::Scratch => "scratch",
            Device::Spin => "spin",
            Device::Crush => "crush",
            Device::Error => "error",
        }
    }
    pub fn model(self) -> &'static str {
        match self {
            Device::Skip => "CD player skips · the laser loses the track",
            Device::Scratch => "Turntable · DJ CD player jog wheel",
            Device::Spin => "Drive slows down · portable CD player, battery dying",
            Device::Crush => "12-bit sampler · sample rate reduction · worn converter · fuzz",
            Device::Error => "Error correction · concealment",
        }
    }
    pub fn tip(self) -> &'static str {
        match self {
            Device::Skip => "skip: the laser loses the track and jumps back one revolution, with the player's short mute.",
            Device::Scratch => "scratch: a hand on the disc. Back and forth, with crossfader and a digital jog wheel.",
            Device::Spin => "spin: the drive loses speed, digitally: in steps, with the buffer running dry.",
            Device::Crush => "crush: converters from the 80s. Sample rate, bits, analog wear.",
            Device::Error => "error: the disc can't read and hides it: hold, seek, jump, interpolate.",
        }
    }
    pub fn variants(self) -> [&'static str; NV] {
        match self {
            Device::Skip => ["skip", "jump", "lock", "stuck"],
            Device::Scratch => ["baby", "chirp", "transform", "tear"],
            Device::Spin => ["stop", "start", "brake", "wobble"],
            Device::Crush => ["12-bit", "decim", "worn", "fuzz"],
            Device::Error => ["hold", "seek", "jump", "smear"],
        }
    }
    pub fn variant_tip(self, v: usize) -> &'static str {
        match (self, v) {
            (Device::Skip, 0) => "skip: the laser keeps jumping back one revolution. The classic CD skip.",
            (Device::Skip, 1) => "jump: the laser seeks, jumps several tracks back and plays on from there.",
            (Device::Skip, 2) => "lock: stuck on a few CD frames (13 ms each). Turns into a buzz that keeps getting tighter.",
            (Device::Skip, 3) => "stuck: stuck on the revolution before the trigger, every round a worse copy.",
            (Device::Scratch, 0) => "baby: simply back and forth.",
            (Device::Scratch, 1) => "chirp: the crossfader closes on the way back.",
            (Device::Scratch, 2) => "transform: the crossfader chops in time.",
            (Device::Scratch, 3) => "tear: the way back in two jerks, restless.",
            (Device::Spin, 0) => "stop: the disc brakes to a standstill.",
            (Device::Spin, 1) => "start: the disc spins up from standstill.",
            (Device::Spin, 2) => "brake: brakes and spins up again.",
            (Device::Spin, 3) => "wobble: the motor can't find its speed.",
            (Device::Crush, 0) => "12-bit: an old sampler. 12 bit at most, a little aliasing grit, dark output filter.",
            (Device::Crush, 1) => "decim: smooth sample rate reduction, clean filters, airy.",
            (Device::Crush, 2) => "worn: a tired converter. Dropouts, the clock sags for a moment, soft dust.",
            (Device::Crush, 3) => "fuzz: an analog comparator, square but warm, follows the dynamics.",
            (Device::Error, 0) => "hold: the last good block is held and gets darker.",
            (Device::Error, 1) => "seek: gone, then the disc spins up again.",
            (Device::Error, 2) => "jump: reads on from another place in the bar.",
            (Device::Error, 3) => "smear: interpolation, dull and smeared.",
            _ => "",
        }
    }
    pub fn knobs(self) -> &'static [Knob; NK] {
        match self {
            Device::Skip => &SKIP_K,
            Device::Scratch => &SCRATCH_K,
            Device::Spin => &SPIN_K,
            Device::Crush => &CRUSH_K,
            Device::Error => &ERROR_K,
        }
    }
    pub fn defaults(self) -> [f32; NK] {
        let mut d = [0.0; NK];
        for (i, k) in self.knobs().iter().enumerate() {
            d[i] = k.def;
        }
        d
    }
    /// Devices that sound continuously while a trigger runs, rather than doing a gesture.
    pub fn continuous(self) -> bool {
        matches!(self, Device::Crush)
    }
}

pub fn pick(labels: &[&str], v: f32) -> usize {
    ((v.clamp(0.0, 1.0) * labels.len() as f32) as usize).min(labels.len() - 1)
}

pub fn semis(range: f32, v: f32) -> f32 {
    (v.clamp(0.0, 1.0) - 0.5) * 2.0 * range
}

pub fn crush_rate(v: f32) -> f32 {
    // 0 = 44.1 kHz, 1 = 2 kHz, exponential
    44100.0 * (2000.0f32 / 44100.0).powf(v.clamp(0.0, 1.0))
}

pub fn crush_bits(v: f32) -> f32 {
    16.0 - v.clamp(0.0, 1.0) * 15.0
}

pub fn knob_label(k: &Knob, v: f32) -> String {
    match k.unit {
        Unit::Pct => format!("{:.0} %", v * 100.0),
        Unit::Pick(l) => l[pick(l, v)].to_string(),
        Unit::Semi(r) => format!("{:+.1} st", semis(r, v)),
        Unit::Bi => format!("{:+.0} %", (v - 0.5) * 200.0),
        Unit::Rate => format!("{:.1} kHz", crush_rate(v) / 1000.0),
        Unit::Bits => format!("{:.1} bit", crush_bits(v)),
    }
}

// ------------------------------------------------------------------ motion, conditions, timing

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Motion {
    Off,
    Repeat,
    Roll,
    Stretch,
}

impl Motion {
    pub const ALL: [Motion; 4] = [Motion::Off, Motion::Repeat, Motion::Roll, Motion::Stretch];
    pub fn name(self) -> &'static str {
        match self {
            Motion::Off => "off",
            Motion::Repeat => "repeat",
            Motion::Roll => "roll",
            Motion::Stretch => "stretch",
        }
    }
    pub fn tip(self) -> &'static str {
        match self {
            Motion::Off => "Motion off: the device sounds on its own.",
            Motion::Repeat => "repeat: the device's output is looped, with soft edges.",
            Motion::Roll => "roll: short loops that swell or fade, random per trigger.",
            Motion::Stretch => "stretch: tiny grains crawling slowly forward. Freeze and stretch.",
        }
    }
}

pub const MOTION_RATES: &[&str] = &["1/4", "1/8", "1/8t", "1/16", "1/16t", "1/32", "1/64"];
pub const MOTION_BEATS: [f64; 7] = [1.0, 0.5, 1.0 / 3.0, 0.25, 1.0 / 6.0, 0.125, 0.0625];

/// Probability of every motion rate for a trigger, given the chosen rate and the dice amount.
/// Dice 0 = always the chosen rate. More dice = a wider spread around it, like a glitch repeater rolling
/// a new loop length on every trigger (shorter loops a little more likely than longer ones).
pub fn motion_weights(rate: u8, dice: f32) -> [f32; 7] {
    let mut w = [0.0f32; 7];
    let d = dice.clamp(0.0, 1.0);
    if d < 0.01 {
        w[(rate as usize).min(6)] = 1.0;
        return w;
    }
    let width = 0.35 + d * 2.6;
    let mut sum = 0.0;
    for (i, item) in w.iter_mut().enumerate() {
        let x = i as f32 - f32::from(rate);
        let bias = if x > 0.0 { 1.0 } else { 0.8 };
        *item = (-(x * x) / (2.0 * width * width)).exp() * bias;
        sum += *item;
    }
    for item in w.iter_mut() {
        *item /= sum;
    }
    w
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cond {
    Always,
    Fill,
    NotFill,
    Half,
    Quarter,
    P75,
    P50,
    P25,
}

impl Cond {
    pub const ALL: [Cond; 8] = [
        Cond::Always,
        Cond::Fill,
        Cond::NotFill,
        Cond::Half,
        Cond::Quarter,
        Cond::P75,
        Cond::P50,
        Cond::P25,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Cond::Always => "always",
            Cond::Fill => "fill",
            Cond::NotFill => "!fill",
            Cond::Half => "1:2",
            Cond::Quarter => "1:4",
            Cond::P75 => "75%",
            Cond::P50 => "50%",
            Cond::P25 => "25%",
        }
    }
    pub fn short(self) -> &'static str {
        match self {
            Cond::Always => "",
            Cond::Fill => "f",
            Cond::NotFill => "¬",
            Cond::Half => "½",
            Cond::Quarter => "¼",
            Cond::P75 | Cond::P50 | Cond::P25 => "%",
        }
    }
    pub fn tip(self) -> &'static str {
        match self {
            Cond::Always => "always: the step fires every time.",
            Cond::Fill => "fill: only in the cycle that is a fill (see Fill: every x).",
            Cond::NotFill => "!fill: in every cycle except the fill.",
            Cond::Half => "1:2: every second cycle of the lane.",
            Cond::Quarter => "1:4: every fourth cycle of the lane.",
            Cond::P75 => "75 %: fires with this probability.",
            Cond::P50 => "50 %: fires with this probability.",
            Cond::P25 => "25 %: fires with this probability.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rate {
    Quarter,
    Eighth,
    EighthDotted,
    EighthTriplet,
    Sixteenth,
    SixteenthDotted,
    SixteenthTriplet,
    Quintuplet,
    Septuplet,
    ThirtySecond,
}

impl Rate {
    pub const ALL: [Rate; 10] = [
        Rate::Quarter,
        Rate::Eighth,
        Rate::EighthDotted,
        Rate::EighthTriplet,
        Rate::Sixteenth,
        Rate::SixteenthDotted,
        Rate::SixteenthTriplet,
        Rate::Quintuplet,
        Rate::Septuplet,
        Rate::ThirtySecond,
    ];

    pub fn beats(self) -> f64 {
        match self {
            Rate::Quarter => 1.0,
            Rate::Eighth => 0.5,
            Rate::EighthDotted => 0.75,
            Rate::EighthTriplet => 1.0 / 3.0,
            Rate::Sixteenth => 0.25,
            Rate::SixteenthDotted => 0.375,
            Rate::SixteenthTriplet => 1.0 / 6.0,
            Rate::Quintuplet => 0.2,
            Rate::Septuplet => 1.0 / 7.0,
            Rate::ThirtySecond => 0.125,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Rate::Quarter => "1/4",
            Rate::Eighth => "1/8",
            Rate::EighthDotted => "1/8.",
            Rate::EighthTriplet => "1/8t",
            Rate::Sixteenth => "1/16",
            Rate::SixteenthDotted => "1/16.",
            Rate::SixteenthTriplet => "1/16t",
            Rate::Quintuplet => "1/20",
            Rate::Septuplet => "1/28",
            Rate::ThirtySecond => "1/32",
        }
    }

    /// dir > 0 = shorter steps.
    pub fn step(self, dir: i32) -> Rate {
        let i = Rate::ALL.iter().position(|r| *r == self).unwrap_or(0) as i32;
        Rate::ALL[(i + dir).clamp(0, Rate::ALL.len() as i32 - 1) as usize]
    }
}

pub const SPANS: [u8; 5] = [1, 2, 4, 8, 16];
pub const FILL_EVERY: [u8; 5] = [1, 2, 4, 8, 16];
pub const FILL_LEN: [u8; 5] = [1, 2, 4, 8, 16];

// ------------------------------------------------------------------ steps, lanes, pattern

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub on: bool,
    /// 0..3 = variant, 4 = random per trigger.
    pub var: u8,
    pub cond: Cond,
    /// Knob locks, `NO_LOCK` = lane value.
    pub lock: [f32; NK],
}

impl Default for Step {
    fn default() -> Self {
        Step {
            on: false,
            var: 0,
            cond: Cond::Always,
            lock: [NO_LOCK; NK],
        }
    }
}

impl Step {
    pub fn new(var: u8) -> Self {
        Step {
            on: true,
            var,
            ..Default::default()
        }
    }
    pub fn c(mut self, cond: Cond) -> Self {
        self.cond = cond;
        self
    }
    pub fn l(mut self, k: usize, v: f32) -> Self {
        self.lock[k] = v;
        self
    }
    pub fn has_lock(&self) -> bool {
        self.lock.iter().any(|v| *v >= 0.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Every step triggers; set steps change variant, condition and locks.
    Whole,
    /// Only set steps trigger.
    Steps,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    pub device: Device,
    pub mode: Mode,
    pub len: u8,
    pub rate: Rate,
    pub steps: [Step; MAX_STEPS],
    pub knobs: [f32; NK],
    /// Lane variant (used by steps that are not set, in mode Whole, and by fills).
    pub var: u8,
    /// Index into SPANS: how many steps one trigger lasts.
    pub span: u8,
    pub vary: f32,
    pub mix: f32,
    pub motion: Motion,
    pub motion_rate: u8,
    pub motion_amt: f32,
    /// 0 = fixed loop length, more = rolled per trigger around `motion_rate`.
    #[serde(default)]
    pub motion_dice: f32,
    pub fill_on: bool,
    pub fill_every: u8,
    pub fill_len: u8,
    pub fill_amt: f32,
    pub on: bool,
}

impl Lane {
    pub fn new(device: Device) -> Self {
        Lane {
            device,
            mode: if device.continuous() {
                Mode::Whole
            } else {
                Mode::Steps
            },
            len: 16,
            rate: Rate::Sixteenth,
            steps: [Step::default(); MAX_STEPS],
            knobs: device.defaults(),
            var: 0,
            span: if device == Device::Skip { 2 } else { 0 },
            vary: 0.3,
            mix: 1.0,
            motion: Motion::Off,
            motion_rate: 3,
            motion_amt: 0.3,
            motion_dice: 0.0,
            fill_on: false,
            fill_every: 1,
            fill_len: 2,
            fill_amt: 0.5,
            on: true,
        }
    }

    pub fn set_device(&mut self, d: Device) {
        if d != self.device {
            self.device = d;
            self.knobs = d.defaults();
            for s in self.steps.iter_mut() {
                s.lock = [NO_LOCK; NK];
            }
        }
    }

    pub fn sanitize(&mut self) {
        self.len = self.len.clamp(1, MAX_STEPS as u8);
        self.var = self.var.min(VAR_RND);
        self.span = self.span.min(SPANS.len() as u8 - 1);
        self.motion_rate = self.motion_rate.min(MOTION_RATES.len() as u8 - 1);
        self.fill_every = self.fill_every.min(FILL_EVERY.len() as u8 - 1);
        self.fill_len = self.fill_len.min(FILL_LEN.len() as u8 - 1);
        for v in self.knobs.iter_mut() {
            *v = if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.5
            };
        }
        for s in self.steps.iter_mut() {
            s.var = s.var.min(VAR_RND);
            for v in s.lock.iter_mut() {
                if !v.is_finite() || *v < 0.0 {
                    *v = NO_LOCK;
                } else {
                    *v = v.min(1.0);
                }
            }
        }
        for v in [
            &mut self.vary,
            &mut self.mix,
            &mut self.motion_amt,
            &mut self.motion_dice,
            &mut self.fill_amt,
        ] {
            *v = if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.5
            };
        }
    }

    pub fn knob(&self, s: &Step, i: usize) -> f32 {
        if s.lock[i] >= 0.0 {
            s.lock[i]
        } else {
            self.knobs[i]
        }
    }

    pub fn span_steps(&self) -> u32 {
        u32::from(SPANS[self.span as usize])
    }

    fn steps(mut self, list: &[(usize, Step)]) -> Self {
        for (i, s) in list {
            self.steps[*i] = *s;
        }
        self
    }
    fn knob_set(mut self, list: &[(usize, f32)]) -> Self {
        for (i, v) in list {
            self.knobs[*i] = *v;
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    pub n: u8,
    pub lanes: [Lane; MAX_LANES],
}

impl Default for Pattern {
    fn default() -> Self {
        presets()[1].pattern.clone()
    }
}

impl Pattern {
    pub fn empty() -> Self {
        Pattern {
            n: 1,
            lanes: [
                Lane::new(Device::Skip),
                Lane::new(Device::Crush),
                Lane::new(Device::Error),
            ],
        }
    }
    pub fn sanitize(&mut self) {
        self.n = self.n.clamp(1, MAX_LANES as u8);
        for l in self.lanes.iter_mut() {
            l.sanitize();
        }
    }
    pub fn count(&self) -> usize {
        self.n as usize
    }
}

// ------------------------------------------------------------------ presets

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    #[serde(default)]
    pub category: String,
    pub pattern: Pattern,
    pub wear: f32,
}

/// Preset categories, in menu order.
pub const CATEGORIES: [&str; 5] = [
    "Single · Effect",
    "Single · Rhythm",
    "Multi · Poly",
    "Multi · Effect",
    "Generate",
];

fn s(v: u8) -> Step {
    Step::new(v)
}

// short builders for the factory presets
impl Lane {
    fn len(mut self, n: u8) -> Self {
        self.len = n;
        self
    }
    fn rate(mut self, r: Rate) -> Self {
        self.rate = r;
        self
    }
    /// Index into SPANS (1, 2, 4, 8, 16 steps).
    fn span(mut self, i: u8) -> Self {
        self.span = i;
        self
    }
    fn var(mut self, v: u8) -> Self {
        self.var = v;
        self
    }
    fn whole(mut self) -> Self {
        self.mode = Mode::Whole;
        self
    }
    fn stepped(mut self) -> Self {
        self.mode = Mode::Steps;
        self
    }
    fn mix(mut self, m: f32) -> Self {
        self.mix = m;
        self
    }
    /// Motion with rate index (1/4, 1/8, 1/8t, 1/16, 1/16t, 1/32, 1/64), amount and dice.
    fn motion(mut self, m: Motion, rate: u8, amt: f32, dice: f32) -> Self {
        self.motion = m;
        self.motion_rate = rate;
        self.motion_amt = amt;
        self.motion_dice = dice;
        self
    }
    /// Fill mode on: every (index into x1..x16), last (index into 1..16 steps), wild.
    fn fill(mut self, every: u8, last: u8, wild: f32) -> Self {
        self.fill_on = true;
        self.fill_every = every;
        self.fill_len = last;
        self.fill_amt = wild;
        self
    }
    /// Only set the fill cycle (for steps with the condition fill / !fill).
    fn fill_cycle(mut self, every: u8) -> Self {
        self.fill_every = every;
        self
    }
    /// The same step on every n-th position from `start`.
    fn every(mut self, start: usize, n: usize, st: Step) -> Self {
        let mut i = start;
        while i < MAX_STEPS {
            self.steps[i] = st;
            i += n;
        }
        self
    }
}

pub fn presets() -> Vec<Preset> {
    use Cond::*;
    use Device::*;
    use Motion::{Off, Repeat, Roll, Stretch};
    let p = |cat: &str, name: &str, lanes: Vec<Lane>, wear: f32| {
        let mut pat = Pattern::empty();
        pat.n = lanes.len() as u8;
        for (i, l) in lanes.into_iter().enumerate() {
            pat.lanes[i] = l;
        }
        Preset {
            name: name.into(),
            category: cat.into(),
            pattern: pat,
            wear,
        }
    };
    let n = Lane::new;
    let se = CATEGORIES[0];
    let sr = CATEGORIES[1];
    let mp = CATEGORIES[2];
    let me = CATEGORIES[3];
    let ge = CATEGORIES[4];
    vec![
        p("", "Init", vec![n(Skip)], 0.0),
        // ---------------------------------------------------------- single lane, one effect
        // the default: the CD player skips on the last beat, a different skip in every second bar
        p(
            se,
            "Portable Skip",
            vec![n(Skip)
                .steps(&[
                    (6, s(0).c(P25).l(0, 0.8)),
                    (12, s(0).c(NotFill)),
                    (13, s(2).c(Fill)),
                ])
                .span(2)
                .fill_cycle(1)],
            0.0,
        ),
        p(
            se,
            "Scratch Hook",
            vec![n(Scratch)
                .steps(&[(4, s(0)), (12, s(1)), (14, s(2).c(Fill)), (15, s(3).c(P50))])
                .span(1)
                .fill_cycle(1)],
            0.0,
        ),
        p(
            se,
            "Battery Low",
            vec![n(Spin).steps(&[(12, s(0)), (28, s(2))]).len(32).span(2)],
            0.1,
        ),
        p(
            se,
            "Lock Groove",
            vec![n(Skip)
                .steps(&[
                    (4, s(2)),
                    (12, s(2).c(NotFill)),
                    (13, s(2).c(Fill).l(5, 0.7)),
                ])
                .span(2)
                .fill_cycle(1)
                .knob_set(&[(3, 0.4)])],
            0.0,
        ),
        p(
            se,
            "Stuck Again",
            vec![n(Skip)
                .steps(&[(13, s(3).c(Half))])
                .span(2)
                .knob_set(&[(3, 0.5), (0, 0.3)])],
            0.0,
        ),
        p(
            se,
            "Hold Last Block",
            vec![n(Error)
                .steps(&[(8, s(0)), (14, s(0).c(P50).l(1, 0.7))])
                .span(1)
                .knob_set(&[(2, 0.6)])],
            0.0,
        ),
        p(
            se,
            "Seek and Rejoin",
            vec![n(Error)
                .steps(&[(12, s(1).l(4, 0.85))])
                .span(2)
                .knob_set(&[(0, 0.5), (3, 0.5)])],
            0.0,
        ),
        p(
            se,
            "Brake Drop",
            vec![n(Spin)
                .steps(&[(12, s(2))])
                .span(2)
                .knob_set(&[(2, 0.6), (3, 0.5)])],
            0.0,
        ),
        p(
            se,
            "Chirp Bar",
            vec![n(Scratch)
                .steps(&[(14, s(1)), (15, s(1).c(Fill)), (6, s(2).c(P25))])
                .fill_cycle(1)
                .knob_set(&[(1, 0.5), (3, 0.6)])],
            0.0,
        ),
        p(
            se,
            "12-Bit Grit",
            vec![n(Crush)
                .knob_set(&[(0, 0.5), (1, 0.38), (2, 0.4), (3, 0.45)])
                .mix(0.75)],
            0.0,
        ),
        p(
            se,
            "Broken Wire",
            vec![n(Crush)
                .stepped()
                .var(2)
                .every(2, 4, s(2).c(P75))
                .knob_set(&[(4, 0.55), (1, 0.5)])],
            0.0,
        ),
        p(
            se,
            "Roll Machine",
            vec![n(Crush)
                .steps(&[(8, s(0)), (12, s(1)), (14, s(3))])
                .stepped()
                .span(0)
                .motion(Roll, 5, 0.3, 0.0)],
            0.0,
        ),
        p(
            se,
            "Frozen Disc",
            vec![n(Scratch)
                .steps(&[(8, s(0).l(0, 0.15)), (24, s(3))])
                .len(32)
                .span(3)
                .motion(Stretch, 3, 0.2, 0.0)],
            0.0,
        ),
        // ---------------------------------------------------------- single lane, rhythm
        p(
            sr,
            "Fill Every 4",
            vec![n(Skip).fill(2, 3, 0.7).var(2)],
            0.0,
        ),
        p(
            sr,
            "Fill Every 8 Wild",
            vec![n(Skip).fill(3, 3, 0.95).var(VAR_RND)],
            0.1,
        ),
        p(
            sr,
            "Five Against Four",
            vec![n(Skip)
                .len(5)
                .span(0)
                .steps(&[(0, s(0))])
                .knob_set(&[(2, 0.2)])],
            0.0,
        ),
        p(
            sr,
            "Quintuplet Roll",
            vec![n(Crush)
                .stepped()
                .rate(Rate::Quintuplet)
                .len(10)
                .span(0)
                .steps(&[(0, s(0)), (3, s(1)), (7, s(3).c(P50))])
                .motion(Roll, 6, 0.5, 0.3)],
            0.0,
        ),
        p(
            sr,
            "Triplet Scratch",
            vec![n(Scratch)
                .rate(Rate::SixteenthTriplet)
                .len(12)
                .span(0)
                .steps(&[(0, s(0)), (5, s(1)), (9, s(2).c(P75))])],
            0.0,
        ),
        p(
            sr,
            "Probability Skip",
            vec![n(Skip)
                .span(0)
                .every(1, 2, s(VAR_RND).c(P25))
                .knob_set(&[(5, 0.6)])],
            0.0,
        ),
        p(
            sr,
            "Last Beat Repeat",
            vec![n(Skip)
                .span(2)
                .steps(&[(12, s(0).c(NotFill)), (14, s(1).c(Fill))])
                .fill_cycle(1)
                .motion(Repeat, 3, 0.3, 0.5)],
            0.0,
        ),
        p(
            sr,
            "Dotted Error",
            vec![n(Error).rate(Rate::EighthDotted).len(8).span(0).steps(&[
                (2, s(0)),
                (5, s(2)),
                (7, s(1).c(Half)),
            ])],
            0.0,
        ),
        // ---------------------------------------------------------- multi lane, polyrhythm
        p(
            mp,
            "Three Against Four",
            vec![
                n(Skip).len(12).span(1).steps(&[(0, s(0)), (6, s(2))]),
                n(Error).steps(&[(12, s(0).c(Half)), (15, s(2))]).span(0),
            ],
            0.0,
        ),
        p(
            mp,
            "Odd Chain",
            vec![
                n(Scratch).len(7).span(0).steps(&[(0, s(0)), (4, s(1))]),
                n(Crush).stepped().len(9).steps(&[(3, s(0)), (6, s(3))]),
                n(Skip).steps(&[(14, s(0))]).span(1),
            ],
            0.0,
        ),
        p(
            mp,
            "Quint vs Sept",
            vec![
                n(Crush)
                    .stepped()
                    .rate(Rate::Quintuplet)
                    .len(5)
                    .steps(&[(0, s(1))]),
                n(Skip)
                    .rate(Rate::Septuplet)
                    .len(7)
                    .span(0)
                    .steps(&[(3, s(0))]),
            ],
            0.0,
        ),
        p(
            mp,
            "Bad Sector",
            vec![
                n(Error)
                    .steps(&[(3, s(0)), (10, s(1).c(Half)), (13, s(VAR_RND).c(P50))])
                    .span(0),
                n(Crush)
                    .steps(&[(2, s(2)), (9, s(2)), (11, s(1))])
                    .stepped()
                    .len(12),
            ],
            0.15,
        ),
        p(
            mp,
            "Drift Lanes",
            vec![
                n(Spin).whole().var(3).len(11).rate(Rate::Eighth).mix(0.6),
                n(Skip).len(13).span(1).steps(&[(0, s(0)), (7, s(2))]),
            ],
            0.0,
        ),
        // ---------------------------------------------------------- multi lane, effect
        p(
            me,
            "12-Bit Dust",
            vec![
                {
                    let mut l = n(Crush)
                        .knob_set(&[(0, 0.55), (1, 0.3)])
                        .whole()
                        .len(8)
                        .rate(Rate::Eighth)
                        .mix(0.8);
                    l.steps[3] = s(2).l(4, 0.4);
                    l.steps[7] = s(1).l(5, 0.1);
                    l
                },
                n(Skip)
                    .steps(&[(6, s(0).c(P50)), (14, s(2))])
                    .motion(Off, 3, 0.3, 0.0),
            ],
            0.0,
        ),
        p(
            me,
            "Full Wreck",
            vec![
                n(Skip).steps(&[(4, s(0)), (11, s(3)), (14, s(2))]),
                n(Spin)
                    .steps(&[(6, s(3)), (12, s(0).c(Fill))])
                    .len(12)
                    .fill_cycle(1),
                n(Error).fill(2, 1, 0.5).var(VAR_RND),
            ],
            0.35,
        ),
        p(
            me,
            "Scratch into Crush",
            vec![
                n(Scratch).steps(&[(4, s(0)), (12, s(2))]).span(1),
                n(Crush).var(1).mix(0.6).knob_set(&[(0, 0.6)]),
            ],
            0.0,
        ),
        p(
            me,
            "Skip then Error",
            vec![
                n(Skip).steps(&[(6, s(0).c(P50)), (14, s(0))]),
                n(Error).fill(1, 1, 0.6).var(0),
            ],
            0.0,
        ),
        p(
            me,
            "Dying Portable",
            vec![
                n(Spin).steps(&[(8, s(0))]).span(3).knob_set(&[(2, 0.7)]),
                n(Crush).knob_set(&[(1, 0.55), (0, 0.4)]).mix(0.5),
                n(Error).steps(&[(15, s(3))]).span(0),
            ],
            0.2,
        ),
        // ---------------------------------------------------------- generate: material to resample and cut up
        p(
            ge,
            "Lock Buzz",
            vec![n(Skip)
                .whole()
                .var(2)
                .span(4)
                .knob_set(&[(5, 0.1), (3, 0.3)])],
            0.0,
        ),
        p(
            ge,
            "Frame Choir",
            vec![n(Skip).whole().var(2).span(3).motion(Stretch, 6, 0.2, 0.4)],
            0.0,
        ),
        p(
            ge,
            "Glass Shards",
            vec![n(Crush)
                .var(3)
                .knob_set(&[(0, 0.8), (4, 0.7)])
                .motion(Roll, 6, 0.6, 0.8)],
            0.1,
        ),
        p(
            ge,
            "Endless Brake",
            vec![n(Spin)
                .whole()
                .var(3)
                .span(3)
                .knob_set(&[(2, 0.8), (3, 0.8)])
                .motion(Stretch, 5, 0.3, 0.0)],
            0.0,
        ),
        p(
            ge,
            "Grain Cloud",
            vec![n(Error)
                .whole()
                .var(1)
                .span(2)
                .knob_set(&[(0, 1.0), (3, 1.0)])
                .motion(Stretch, 4, 0.4, 0.7)],
            0.0,
        ),
        p(
            ge,
            "Scratch Loops",
            vec![n(Scratch)
                .whole()
                .var(3)
                .span(0)
                .knob_set(&[(1, 0.95), (4, 0.8)])
                .motion(Repeat, 4, 0.2, 0.6)],
            0.0,
        ),
        p(
            ge,
            "Dice Repeats",
            vec![n(Error)
                .whole()
                .var(2)
                .span(0)
                .knob_set(&[(0, 1.0), (5, 0.8)])
                .motion(Repeat, 3, 0.25, 0.8)],
            0.0,
        ),
        p(
            ge,
            "Bit Rain",
            vec![
                n(Crush).var(2).knob_set(&[(4, 0.9), (1, 0.7)]),
                n(Skip).var(2).span(0).every(0, 1, s(2).c(P50)),
            ],
            0.0,
        ),
    ]
}
