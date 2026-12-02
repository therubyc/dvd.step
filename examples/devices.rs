//! Renders every device × variant (and the motions) on its own, for listening tests.
//! cargo run --release --example devices -- input.wav out_dir [bpm]
use dvd_step::pattern::*;
use dvd_step::{Engine, Globals};
#[path = "render.rs"]
#[allow(dead_code)]
mod render;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (sr, input) = render::read_wav(&args[1]);
    let dir = &args[2];
    let tempo: f64 = args.get(3).map(|s| s.parse().unwrap()).unwrap_or(120.0);
    let spb = 60.0 / tempo * f64::from(sr);
    let mut jobs: Vec<(String, Pattern)> = Vec::new();
    for d in Device::ALL {
        for v in 0..NV as u8 {
            let mut p = Pattern::empty();
            let mut l = Lane::new(d);
            l.steps[4] = Step::new(v);
            l.steps[12] = Step::new(v);
            l.span = 2;
            l.vary = 0.0;
            p.lanes[0] = l;
            jobs.push((format!("{}-{}", d.name(), d.variants()[v as usize]), p));
        }
    }
    for v in [0u8, 3] {
        let mut p = Pattern::empty();
        let mut l = Lane::new(Device::Skip);
        l.steps[0] = Step::new(v);
        l.span = 4;
        l.vary = 0.0;
        p.lanes[0] = l;
        jobs.push((
            format!("skip-{}-long", Device::Skip.variants()[v as usize]),
            p,
        ));
    }
    for m in [Motion::Repeat, Motion::Roll, Motion::Stretch] {
        let mut p = Pattern::empty();
        let mut l = Lane::new(Device::Crush);
        l.knobs[0] = 0.1;
        l.knobs[1] = 0.1;
        l.steps[8] = Step::new(1);
        l.span = 3;
        l.motion = m;
        p.lanes[0] = l;
        jobs.push((format!("motion-{}", m.name()), p));
    }
    for (name, pat) in jobs {
        let mut eng = Engine::new();
        let g = Globals {
            sr: sr as f32,
            tempo,
            seed: 20,
            wear: 0.0,
        };
        let out: Vec<[f32; 2]> = input
            .iter()
            .enumerate()
            .map(|(i, x)| eng.process(*x, i as f64 / spb, &pat, &g))
            .collect();
        render::write_wav(&format!("{dir}/{name}.wav"), sr, &out);
    }
}
