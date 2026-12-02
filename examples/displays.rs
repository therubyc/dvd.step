//! Renders every knob display of every device (and the fill timeline) into one PPM sheet.
//! cargo run --example displays -- out.ppm
use dvd_step::display::{self, Canvas, Look, CH, CW};
use dvd_step::pattern::*;
use std::io::Write;

fn main() {
    let out = std::env::args().nth(1).unwrap_or("displays.ppm".into());
    let look = std::env::args()
        .nth(2)
        .map(|s| Look::from_index(s.parse().unwrap()))
        .unwrap_or(Look::Dither);
    let (gw, gh) = (6 * (CW + 2), Device::ALL.len() * (CH + 2) + 16);
    let mut img = vec![[60u8, 60, 60]; gw * gh];
    for (r, d) in Device::ALL.iter().enumerate() {
        let k = d.defaults();
        for i in 0..NK {
            let mut c = Canvas::new(look, CW, CH);
            display::knob(&mut c, *d, 0, i, &k, 0.4, 100);
            let px = c.rgba();
            for y in 0..CH {
                for x in 0..CW {
                    img[(r * (CH + 2) + y) * gw + i * (CW + 2) + x] = px[y * CW + x];
                }
            }
        }
    }
    let mut l = Lane::new(Device::Skip);
    l.fill_on = true;
    l.fill_every = 2;
    let mut c = Canvas::new(look, 150, 14);
    display::fill(&mut c, &l, 2, 9);
    let px = c.rgba();
    let y0 = Device::ALL.len() * (CH + 2) + 1;
    for y in 0..14 {
        for x in 0..150 {
            img[(y0 + y) * gw + x] = px[y * 150 + x];
        }
    }
    let mut f = std::fs::File::create(out).unwrap();
    write!(f, "P6 {gw} {gh} 255\n").unwrap();
    for p in img {
        f.write_all(&p).unwrap();
    }
}
