//! Measures the crush device: clicks, inharmonic junk (aliasing / noise) and the noise floor.
//! cargo run --release --example crush_measure [out_dir]
//! With out_dir, every case is also written as a WAV for listening.
use dvd_step::pattern::*;
use dvd_step::{Engine, Globals};
#[path = "render.rs"]
#[allow(dead_code)]
mod render;

const SR: f32 = 44100.0;

fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        for s in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (c, si) = ((ang * k as f64).cos(), (ang * k as f64).sin());
                let (a, b) = (s + k, s + k + len / 2);
                let tr = re[b] * c - im[b] * si;
                let ti = re[b] * si + im[b] * c;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

/// Energy at harmonics of f0 vs everything else (dB). Lower = cleaner distortion.
fn inharmonic_db(x: &[f32], f0: f32) -> (f64, f64) {
    let n = 65536;
    let off = x.len().saturating_sub(n) / 2;
    let mut re: Vec<f64> = (0..n)
        .map(|i| {
            let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
            f64::from(x[off + i]) * w
        })
        .collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im);
    let bw = SR as f64 / n as f64;
    let (mut harm, mut junk, mut hf) = (0.0, 0.0, 0.0);
    for k in 1..n / 2 {
        let p = re[k] * re[k] + im[k] * im[k];
        let f = k as f64 * bw;
        let h = (f / f64::from(f0)).round();
        if h >= 1.0 && (f - h * f64::from(f0)).abs() < 4.0 * bw {
            harm += p;
        } else {
            junk += p;
        }
        if f > 8000.0 {
            hf += p;
        }
    }
    let tot = harm + junk + 1e-30;
    (
        10.0 * (junk / (harm + 1e-30)).log10(),
        10.0 * (hf / tot).log10(),
    )
}

/// New clicks: spikes in the output's second difference (against its local level, 50 ms
/// blocks) that the input does not have nearby.
fn clicks(x: &[f32], inp: &[f32]) -> (usize, f64) {
    let d: Vec<f32> = (2..x.len())
        .map(|i| x[i] - 2.0 * x[i - 1] + x[i - 2])
        .collect();
    let di: Vec<f32> = (2..inp.len())
        .map(|i| (inp[i] - 2.0 * inp[i - 1] + inp[i - 2]).abs())
        .collect();
    let blk = 2205;
    let mut count = 0;
    let mut worst = 0.0f64;
    for (ci, c) in d.chunks(blk * 4).enumerate() {
        // local level = median of block RMS around it
        let mut rms: Vec<f32> = c
            .chunks(blk / 4)
            .map(|b| (b.iter().map(|v| v * v).sum::<f32>() / b.len() as f32).sqrt())
            .collect();
        rms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let med = rms[rms.len() / 2].max(1e-5);
        let mut last = -1000i64;
        for (i, v) in c.iter().enumerate() {
            let gi = ci * blk * 4 + i;
            let near = di[gi.saturating_sub(100)..(gi + 100).min(di.len())]
                .iter()
                .fold(0.0f32, |m, a| m.max(*a));
            if v.abs() < near * 2.0 {
                continue;
            }
            let r = f64::from(v.abs() / med);
            worst = worst.max(r);
            if r > 8.0 && i as i64 - last > 200 {
                if std::env::var("POS").is_ok() {
                    eprint!("{:.4} ", gi as f32 / SR);
                }
                count += 1;
                last = i as i64;
            }
        }
    }
    (count, worst)
}

fn rms_db(x: &[f32]) -> f64 {
    let r = (x.iter().map(|v| f64::from(*v) * f64::from(*v)).sum::<f64>() / x.len() as f64).sqrt();
    20.0 * (r + 1e-12).log10()
}

fn sine(amp: f32, f: f32, secs: f32) -> Vec<f32> {
    (0..(secs * SR) as usize)
        .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / SR).sin())
        .collect()
}

/// A plain loop: kick, snare, hats, a filtered saw bass, 120 bpm.
fn drums(secs: f32) -> Vec<f32> {
    let n = (secs * SR) as usize;
    let spb = SR * 0.5;
    let mut s = 1u32;
    let mut noise = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s as f32 / u32::MAX as f32) * 2.0 - 1.0
    };
    let mut lp = 0.0f32;
    let mut hp_prev = 0.0f32;
    (0..n)
        .map(|i| {
            let t = i as f32;
            let tb = t % spb;
            let kick = (std::f32::consts::TAU
                * (45.0 * tb / SR + 5.0 * (1.0 - (-tb / SR * 30.0).exp())))
            .sin()
                * (-tb / SR * 8.0).exp();
            let ts = (t + spb) % (2.0 * spb);
            let nz = noise();
            let snare = nz * (-ts / SR * 18.0).exp() * 0.5;
            let th = t % (spb * 0.5);
            let hh = nz - hp_prev;
            hp_prev = nz;
            let hat = hh * (-th / SR * 60.0).exp() * 0.25;
            let saw = ((t * 55.0 / SR) % 1.0) * 2.0 - 1.0;
            lp += 0.05 * (saw - lp);
            (kick * 0.6 + snare + hat + lp * 0.3) * 0.8
        })
        .collect()
}

fn run(knobs: [f32; NK], var: u8, vary: f32, x: &[f32]) -> Vec<f32> {
    let mut p = Pattern::empty();
    let mut l = Lane::new(Device::Crush);
    l.knobs = knobs;
    l.var = var;
    l.vary = vary;
    p.lanes[0] = l;
    let mut eng = Engine::new();
    let g = Globals {
        sr: SR,
        tempo: 120.0,
        seed: 7,
        wear: 0.0,
    };
    let spb = 60.0 / 120.0 * f64::from(SR);
    x.iter()
        .enumerate()
        .map(|(i, s)| eng.process([*s, *s], i as f64 / spb, &p, &g)[0])
        .collect()
}

fn main() {
    let out_dir = std::env::args().nth(1);
    let def = Device::Crush.defaults();
    let mut hard = def;
    hard[0] = 0.8; // ~3.6 kHz
    hard[1] = 0.6; // 7 bit
    hard[4] = 0.6;
    let mut lowbit = def;
    lowbit[1] = 0.85; // ~3 bit
    let loud = sine(0.5, 220.0, 3.0);
    let quiet = sine(0.03, 220.0, 3.0);
    let loop_ = drums(6.0);
    let silent = vec![0.0f32; (2.0 * SR) as usize];
    let dry = clicks(&loop_, &loop_);
    println!("dry loop: clicks {} worst {:.1}", dry.0, dry.1);
    println!(
        "{:<8} {:<7} | {:>9} {:>8} | {:>9} {:>8} | {:>6} {:>6} | {:>7}",
        "variant", "knobs", "junk-6dB", "hf-6dB", "junk-30", "rms-30", "clk-lp", "worst", "silence"
    );
    for v in 0..NV as u8 {
        for (kn, kname) in [(def, "default"), (hard, "hard"), (lowbit, "lowbit")] {
            let a = run(kn, v, 0.0, &loud);
            let b = run(kn, v, 0.0, &quiet);
            let c = run(kn, v, 0.3, &loop_);
            let d = run(kn, v, 0.3, &silent);
            let (ja, ha) = inharmonic_db(&a, 220.0);
            let (jb, _) = inharmonic_db(&b, 220.0);
            let (cc, cw) = clicks(&c, &loop_);
            let a2 = run(kn, v, 0.3, &loud);
            let (sc, _) = clicks(&a2, &loud);
            println!(
                "{:<8} {:<7} | {:>9.1} {:>8.1} | {:>9.1} {:>8.1} | {:>6} {:>6.1} | {:>7.1} | sine-clk {}",
                Device::Crush.variants()[v as usize],
                kname,
                ja,
                ha,
                jb,
                rms_db(&b[22050..]),
                cc,
                cw,
                rms_db(&d),
                sc
            );
            if let Some(dir) = &out_dir {
                let st: Vec<[f32; 2]> = c.iter().map(|s| [*s, *s]).collect();
                render::write_wav(
                    &format!("{dir}/{}-{kname}.wav", Device::Crush.variants()[v as usize]),
                    SR as u32,
                    &st,
                );
            }
        }
    }
    if let Some(dir) = &out_dir {
        let st: Vec<[f32; 2]> = loop_.iter().map(|s| [*s, *s]).collect();
        render::write_wav(&format!("{dir}/dry.wav"), SR as u32, &st);
    }
}
