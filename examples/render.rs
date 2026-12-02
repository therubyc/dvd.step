//! Offline render of every factory preset through the real engine.
//! cargo run --release --example render -- input.wav out_dir [bpm]
//! The input is a 16-bit PCM WAV (mono or stereo). Bars 1-2 stay dry.
use dvd_step::pattern::presets;
use dvd_step::{Engine, Globals};
use std::io::Write;

pub fn read_wav(path: &str) -> (u32, Vec<[f32; 2]>) {
    let b = std::fs::read(path).expect("read wav");
    let mut i = 12;
    let (mut ch, mut sr, mut data) = (1u16, 44100u32, &b[0..0]);
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let len = u32::from_le_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        let body = &b[i + 8..(i + 8 + len).min(b.len())];
        if id == b"fmt " {
            ch = u16::from_le_bytes(body[2..4].try_into().unwrap());
            sr = u32::from_le_bytes(body[4..8].try_into().unwrap());
        } else if id == b"data" {
            data = body;
        }
        i += 8 + len + (len & 1);
    }
    let frames = data.len() / 2 / ch as usize;
    let s = |k: usize| f32::from(i16::from_le_bytes([data[2 * k], data[2 * k + 1]])) / 32768.0;
    let out = (0..frames)
        .map(|f| {
            if ch == 1 {
                [s(f), s(f)]
            } else {
                [s(2 * f), s(2 * f + 1)]
            }
        })
        .collect();
    (sr, out)
}

pub fn write_wav(path: &str, sr: u32, data: &[[f32; 2]]) {
    let mut f = std::fs::File::create(path).unwrap();
    let n = data.len() as u32 * 4;
    f.write_all(b"RIFF").unwrap();
    f.write_all(&(36 + n).to_le_bytes()).unwrap();
    f.write_all(b"WAVEfmt ").unwrap();
    f.write_all(&16u32.to_le_bytes()).unwrap();
    f.write_all(&1u16.to_le_bytes()).unwrap();
    f.write_all(&2u16.to_le_bytes()).unwrap();
    f.write_all(&sr.to_le_bytes()).unwrap();
    f.write_all(&(sr * 4).to_le_bytes()).unwrap();
    f.write_all(&4u16.to_le_bytes()).unwrap();
    f.write_all(&16u16.to_le_bytes()).unwrap();
    f.write_all(b"data").unwrap();
    f.write_all(&n.to_le_bytes()).unwrap();
    for s in data {
        for c in s {
            f.write_all(&((c.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
                .unwrap();
        }
    }
}

fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    s.split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (sr, input) = read_wav(&args[1]);
    let dir = &args[2];
    let tempo: f64 = args.get(3).map(|s| s.parse().unwrap()).unwrap_or(120.0);
    let spb = 60.0 / tempo * f64::from(sr);
    let dry_end = (8.0 * spb) as usize;
    for p in presets().into_iter().skip(1) {
        let mut pat = p.pattern.clone();
        pat.sanitize();
        let mut eng = Engine::new();
        let g = Globals {
            sr: sr as f32,
            tempo,
            seed: 20,
            wear: p.wear,
        };
        let t0 = std::time::Instant::now();
        let mut peak = 0.0f32;
        let mut bad = 0;
        let out: Vec<[f32; 2]> = input
            .iter()
            .enumerate()
            .map(|(i, x)| {
                let y = eng.process(*x, i as f64 / spb, &pat, &g);
                if !y[0].is_finite() || !y[1].is_finite() {
                    bad += 1;
                }
                let fade = ((i as f32 - dry_end as f32) / 256.0).clamp(0.0, 1.0);
                let o = [x[0] + (y[0] - x[0]) * fade, x[1] + (y[1] - x[1]) * fade];
                peak = peak.max(o[0].abs()).max(o[1].abs());
                o
            })
            .collect();
        let secs = input.len() as f64 / f64::from(sr);
        let path = format!("{dir}/{}.wav", slug(&p.name));
        println!(
            "{:24} peak {peak:.2} nan {bad} realtime x{:.0} -> {path}",
            p.name,
            secs / t0.elapsed().as_secs_f64()
        );
        write_wav(&path, sr, &out);
    }
}
