//! The window, old text-installer style: blue backdrop, grey cards with hard black
//! shadows, red selection, a 1-bit dithered disc cut off by the window edge.
//! Up to three lanes; the panel at the bottom is the front of the selected lane's
//! device (or of one step, with its variant, condition and parameter locks).
//! The disc shows what the lead device does to it.

use crate::display::{self, Canvas, Look, CH, CW};
use crate::dsp::Rng;
use crate::pattern::*;
use crate::{DvdParams, Vis};
use nih_plug::prelude::*;
use nih_plug_egui::create_egui_editor;
use nih_plug_egui::egui::{
    self, Align2, Color32, ColorImage, FontFamily, FontId, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Vec2,
};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub const WIDTH: u32 = 1040;
/// Height with three lanes, the largest the window gets.
pub const HEIGHT: u32 = 842;

/// The window grows and shrinks with the lanes, so one lane leaves no empty space.
pub fn height_for(lanes: usize) -> u32 {
    let lanes_bottom = 196 + 30 + 80 * lanes as u32 + 4;
    lanes_bottom + 22 + PANEL_H as u32 + 8 + 40
}

const BLUE: Color32 = Color32::from_rgb(0x00, 0x00, 0xAA);
const GREY: Color32 = Color32::from_rgb(0xAA, 0xAA, 0xAA);
const CTL: Color32 = Color32::from_rgb(0xC6, 0xC6, 0xC6);
const CTLH: Color32 = Color32::from_rgb(0xD6, 0xD6, 0xD6);
const WHITE: Color32 = Color32::WHITE;
const BLACK: Color32 = Color32::BLACK;
const RED: Color32 = Color32::from_rgb(0xAA, 0x00, 0x00);
const CELL2: Color32 = Color32::from_rgb(0xE3, 0xE3, 0xE3);
const DOT: Color32 = Color32::from_rgb(0x7A, 0x7A, 0x7A);
const TRACK: Color32 = Color32::from_rgb(0xE6, 0xE6, 0xE6);
const TRACK_INH: Color32 = Color32::from_rgb(0xF2, 0xF2, 0xF2);
const DIM: Color32 = Color32::from_rgb(0x2B, 0x2B, 0x2B);
const CYAN: Color32 = Color32::from_rgb(0x55, 0xFF, 0xFF);
const YELLOW: Color32 = Color32::from_rgb(0xFF, 0xFF, 0x55);
const LRED: Color32 = Color32::from_rgb(0xFF, 0x55, 0x55);
const RULE: Color32 = Color32::from_rgb(0x8A, 0x8A, 0x8A);

const BAYER: [[f32; 4]; 4] = [
    [0.0, 8.0, 2.0, 10.0],
    [12.0, 4.0, 14.0, 6.0],
    [3.0, 11.0, 1.0, 9.0],
    [15.0, 7.0, 13.0, 5.0],
];
const LANE_NAMES: [&str; 3] = ["A", "B", "C"];

const SEQ_X: f32 = 38.0;
const SEQ_W: f32 = 964.0;
const ROW: f32 = 28.0;
const LANE_H: f32 = 80.0;
const TILE_H: f32 = 22.0 + 80.0;
/// The device panel has the same height for a lane and for a step (4 rows under the tiles).
const PANEL_H: f32 = 30.0 + 4.0 * 38.0 + TILE_H + 18.0;

struct UiState {
    lane: usize,
    step: Option<usize>,
    painting: Option<(usize, bool)>,
    menu: bool,
    tip: Option<String>,
    say: Option<(String, f64)>,
    disc: Option<TextureHandle>,
    checker: Option<TextureHandle>,
    tex: std::collections::HashMap<egui::Id, TextureHandle>,
    drag_val: f32,
    frame: u64,
    /// Window height the layout wants, and the last height asked from the host.
    want_h: u32,
    asked_h: u32,
    /// Jump counters seen per lane, and the frame of the last jump (the disc flashes).
    jumps_seen: [u32; MAX_LANES],
    flash: u64,
    /// The open preset menu (from the last frame): the step cells ignore the pointer there.
    block: Option<Rect>,
}

pub fn create(params: Arc<DvdParams>, vis: Arc<Vis>) -> Option<Box<dyn Editor>> {
    let state = UiState {
        lane: 0,
        step: None,
        painting: None,
        menu: false,
        tip: None,
        say: None,
        disc: None,
        checker: None,
        tex: Default::default(),
        drag_val: 0.0,
        frame: 0,
        want_h: HEIGHT,
        asked_h: 0,
        jumps_seen: [0; MAX_LANES],
        flash: 0,
        block: None,
    };
    create_egui_editor(
        params.editor_state.clone(),
        state,
        |ctx, st| {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "vt323".to_owned(),
                Arc::new(egui::FontData::from_static(include_bytes!(
                    "../assets/VT323-Regular.ttf"
                ))),
            );
            fonts.font_data.insert(
                "dejavu".to_owned(),
                Arc::new(egui::FontData::from_static(include_bytes!(
                    "../assets/DejaVuSans.ttf"
                ))),
            );
            for fam in [FontFamily::Proportional, FontFamily::Monospace] {
                let f = fonts.families.entry(fam).or_default();
                f.insert(0, "dejavu".to_owned());
                f.insert(0, "vt323".to_owned());
            }
            fonts.families.insert(
                FontFamily::Name("sym".into()),
                vec!["dejavu".to_owned(), "vt323".to_owned()],
            );
            ctx.set_fonts(fonts);
            let mut style = (*ctx.style()).clone();
            style.visuals.panel_fill = BLUE;
            style.visuals.window_fill = BLUE;
            ctx.set_style(style);
            let mut img = ColorImage::new([2, 2], Color32::TRANSPARENT);
            img.pixels[0] = BLACK;
            img.pixels[3] = BLACK;
            st.checker = Some(ctx.load_texture("checker", img, TextureOptions::NEAREST_REPEAT));
            // a reopened window gets a fresh egui context: textures made for the old one
            // would draw as nothing, so every image is created again
            st.disc = None;
            st.tex.clear();
            st.asked_h = 0;
        },
        move |ctx, setter, st| {
            st.frame += 1;
            st.tip = None;
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(BLUE))
                .show(ctx, |ui| draw(ui, ctx, setter, &params, &vis, st));
            // follow the number of lanes: ask the host on every change, and ask again about
            // once a second while the window still has the wrong size (a host can say no,
            // e.g. while it is still opening the window)
            let size_wrong = params.editor_state.size() != (WIDTH, st.want_h);
            if st.want_h != st.asked_h || (size_wrong && st.frame % 60 == 0) {
                st.asked_h = st.want_h;
                if size_wrong {
                    params.editor_state.set_requested_size((WIDTH, st.want_h));
                }
            }
            // if the host keeps the window smaller than the layout, shrink the layout to fit
            // (measured on the real window, not on what was asked for)
            let zf = ctx.zoom_factor();
            let real = ctx.input(|i| i.screen_rect()).size() * zf;
            let z = (real.x / WIDTH as f32)
                .min(real.y / st.want_h as f32)
                .clamp(0.5, 1.0);
            if (ctx.zoom_factor() - z).abs() > 0.001 {
                ctx.set_zoom_factor(z);
            }
            ctx.request_repaint();
        },
    )
}

// ------------------------------------------------------------------ small helpers

fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}
fn sym(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("sym".into()))
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h))
}

/// Text that may start with a symbol: the symbol in DejaVu, the rest in VT323.
fn label(
    p: &egui::Painter,
    pos: Pos2,
    align: Align2,
    icon: &str,
    txt: &str,
    size: f32,
    c: Color32,
) -> Rect {
    if icon.is_empty() {
        return p.text(pos, align, txt, mono(size), c);
    }
    let gi = p.layout_no_wrap(icon.to_string(), sym(size * 0.72), c);
    let gt = p.layout_no_wrap(txt.to_string(), mono(size), c);
    let gap = if txt.is_empty() { 0.0 } else { 7.0 };
    let w = gi.size().x + gap + gt.size().x;
    let h = gt.size().y.max(gi.size().y);
    let r = align.anchor_size(pos, Vec2::new(w, h));
    p.galley(Pos2::new(r.left(), r.center().y - gi.size().y / 2.0), gi, c);
    p.galley(
        Pos2::new(r.right() - gt.size().x, r.center().y - gt.size().y / 2.0),
        gt,
        c,
    );
    r
}

fn dither(p: &egui::Painter, st: &UiState, r: Rect, c: Color32) {
    if r.width() <= 0.0 || r.height() <= 0.0 {
        return;
    }
    if let Some(t) = &st.checker {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(r.width() / 2.0, r.height() / 2.0));
        p.image(t.id(), r, uv, c);
    }
}

fn frame_rect(p: &egui::Painter, r: Rect, c: Color32) {
    p.rect_stroke(r, 0.0, Stroke::new(1.0_f32, c), StrokeKind::Inside);
}

/// A flat installer button. `on` = red selection.
fn btn(
    ui: &mut egui::Ui,
    st: &mut UiState,
    id: impl std::hash::Hash,
    r: Rect,
    icon: &str,
    txt: &str,
    on: bool,
    tip: &str,
) -> egui::Response {
    let resp = ui.interact(r, ui.id().with(id), Sense::click());
    let p = ui.painter();
    let fill = if on {
        RED
    } else if resp.hovered() {
        CTLH
    } else {
        CTL
    };
    p.rect_filled(r, 0.0, fill);
    frame_rect(p, r, BLACK);
    let size = if r.height() < 26.0 { 18.0 } else { 20.0 };
    label(
        p,
        r.center(),
        Align2::CENTER_CENTER,
        icon,
        txt,
        size,
        if on { WHITE } else { BLACK },
    );
    if resp.hovered() && !tip.is_empty() {
        st.tip = Some(tip.to_string());
    }
    resp
}

/// Horizontal value track. Returns the new value while dragging.
fn track(
    ui: &mut egui::Ui,
    st: &mut UiState,
    id: impl std::hash::Hash,
    r: Rect,
    v: f32,
    txt: &str,
    inherited: bool,
    tip: &str,
) -> Option<f32> {
    let resp = ui.interact(r, ui.id().with(id), Sense::click_and_drag());
    let p = ui.painter().clone();
    p.rect_filled(r, 0.0, if inherited { TRACK_INH } else { TRACK });
    let fill = rect(r.left(), r.top(), r.width() * v.clamp(0.0, 1.0), r.height());
    dither(
        &p,
        st,
        fill,
        if inherited {
            Color32::from_black_alpha(110)
        } else {
            BLACK
        },
    );
    p.rect_filled(
        rect(fill.right() - 2.0, r.top(), 2.0, r.height()),
        0.0,
        if inherited { DOT } else { BLACK },
    );
    if inherited {
        dashed_rect(&p, r, DIM);
    } else {
        frame_rect(&p, r, BLACK);
    }
    let g = p.layout_no_wrap(
        txt.to_string(),
        mono(19.0),
        if inherited { DIM } else { BLACK },
    );
    let vr = rect(
        r.right() - g.size().x - 10.0,
        r.top() + 3.0,
        g.size().x + 8.0,
        r.height() - 6.0,
    );
    p.rect_filled(vr, 0.0, if inherited { TRACK_INH } else { TRACK });
    p.galley(
        Pos2::new(vr.left() + 4.0, r.center().y - g.size().y / 2.0),
        g,
        BLACK,
    );
    if resp.hovered() && !tip.is_empty() {
        st.tip = Some(tip.to_string());
    }
    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            return Some(((pos.x - r.left()) / r.width()).clamp(0.0, 1.0));
        }
    }
    None
}

fn dashed_rect(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.0_f32, c);
    let mut x = r.left();
    while x < r.right() {
        let x2 = (x + 4.0).min(r.right());
        p.line_segment(
            [Pos2::new(x, r.top() + 0.5), Pos2::new(x2, r.top() + 0.5)],
            s,
        );
        p.line_segment(
            [
                Pos2::new(x, r.bottom() - 0.5),
                Pos2::new(x2, r.bottom() - 0.5),
            ],
            s,
        );
        x += 7.0;
    }
    let mut y = r.top();
    while y < r.bottom() {
        let y2 = (y + 4.0).min(r.bottom());
        p.line_segment(
            [Pos2::new(r.left() + 0.5, y), Pos2::new(r.left() + 0.5, y2)],
            s,
        );
        p.line_segment(
            [
                Pos2::new(r.right() - 0.5, y),
                Pos2::new(r.right() - 0.5, y2),
            ],
            s,
        );
        y += 7.0;
    }
}

/// ‹ value › box. Returns -1 / +1 when an arrow was clicked.
fn stepper(
    ui: &mut egui::Ui,
    st: &mut UiState,
    id: impl std::hash::Hash + Copy,
    r: Rect,
    val: &str,
    tip_l: &str,
    tip_v: &str,
    tip_r: &str,
) -> i32 {
    let a = rect(r.left(), r.top(), 24.0, r.height());
    let b = rect(r.right() - 24.0, r.top(), 24.0, r.height());
    let m = Rect::from_min_max(
        Pos2::new(a.right() + 4.0, r.top()),
        Pos2::new(b.left() - 4.0, r.bottom()),
    );
    let mut d = 0;
    if btn(ui, st, (id, "l"), a, "", "‹", false, tip_l).clicked() {
        d = -1;
    }
    btn(ui, st, (id, "v"), m, "", val, false, tip_v);
    if btn(ui, st, (id, "r"), b, "", "›", false, tip_r).clicked() {
        d = 1;
    }
    d
}

/// A grey card with a hard black shadow, an inset frame and a centred title.
fn card(p: &egui::Painter, r: Rect, title: &str) {
    p.rect_filled(r.translate(Vec2::new(10.0, 10.0)), 0.0, BLACK);
    p.rect_filled(r, 0.0, GREY);
    let f = r.shrink(7.0);
    let s = 2.0;
    p.rect_filled(rect(f.left(), f.top(), f.width(), s), 0.0, WHITE);
    p.rect_filled(rect(f.left(), f.top(), s, f.height()), 0.0, WHITE);
    p.rect_filled(rect(f.left(), f.bottom() - s, f.width(), s), 0.0, BLACK);
    p.rect_filled(rect(f.right() - s, f.top(), s, f.height()), 0.0, BLACK);
    let g = p.layout_no_wrap(title.to_string(), mono(21.0), BLACK);
    let tr = rect(
        r.center().x - g.size().x / 2.0 - 8.0,
        r.top() - 3.0,
        g.size().x + 16.0,
        20.0,
    );
    p.rect_filled(tr, 0.0, GREY);
    p.galley(
        Pos2::new(tr.left() + 8.0, tr.center().y - g.size().y / 2.0),
        g,
        BLACK,
    );
}

// ------------------------------------------------------------------ main draw

fn draw(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    setter: &ParamSetter,
    params: &DvdParams,
    vis: &Vis,
    st: &mut UiState,
) {
    let painter = ui.painter().clone();
    painter.rect_filled(rect(0.0, 0.0, WIDTH as f32, 2000.0), 0.0, BLUE);

    let mut pat: Pattern = params.pattern.read().map(|p| p.clone()).unwrap_or_default();
    pat.sanitize();
    let before = pat.clone();
    if st.lane >= pat.count() {
        st.lane = 0;
        st.step = None;
    }
    st.want_h = height_for(pat.count());

    draw_disc(ui, ctx, vis, st, &pat);
    painter.text(
        Pos2::new(264.0, 10.0),
        Align2::LEFT_TOP,
        "dvd.step",
        mono(36.0),
        WHITE,
    );

    let y = 64.0;
    card(&painter, rect(264.0, y, 184.0, 112.0), "Output");
    param_row(
        ui,
        st,
        setter,
        &params.mix,
        rect(286.0, y + 26.0, 140.0, ROW),
        "◐",
        "Mix",
        "Mix: amount of effect. 0 % = dry, 100 % = effect only.",
    );
    param_row(
        ui,
        st,
        setter,
        &params.gain,
        rect(286.0, y + 64.0, 140.0, ROW),
        "▶",
        "Out",
        "Out: output level, -24 to +12 dB.",
    );
    card(&painter, rect(464.0, y, 184.0, 112.0), "Disc");
    param_row(ui, st, setter, &params.wear, rect(486.0, y + 26.0, 140.0, ROW), "░", "Wear", "Wear: the big knob. Moves every device from a clean to a scratched disc. Good for automation.");
    param_row(ui, st, setter, &params.seed, rect(486.0, y + 64.0, 140.0, ROW), "#", "Seed", "Seed: same seed = same randomness at the same song position. Another seed = another version.");
    chain_card(ui, st, &mut pat, rect(664.0, y, 360.0, 112.0));

    let lanes_bottom = lanes(ui, st, &mut pat, vis, 196.0);
    let mut look = Look::from_index(params.look.read().map(|l| *l).unwrap_or(0));
    let look0 = look;
    panel(ui, st, &mut pat, vis, &mut look, lanes_bottom + 22.0);
    if look != look0 {
        if let Ok(mut w) = params.look.write() {
            *w = Look::ALL.iter().position(|x| *x == look).unwrap_or(0) as u8;
        }
    }

    preset_bar(ui, st, setter, params, &mut pat);
    status(ui, st, vis, &pat);

    if pat != before {
        if let Ok(mut w) = params.pattern.write() {
            *w = pat;
        }
    }
}

fn param_row<P: Param>(
    ui: &mut egui::Ui,
    st: &mut UiState,
    setter: &ParamSetter,
    p: &P,
    r: Rect,
    icon: &str,
    name: &str,
    tip: &str,
) {
    let painter = ui.painter().clone();
    label(
        &painter,
        Pos2::new(r.left(), r.center().y),
        Align2::LEFT_CENTER,
        icon,
        name,
        21.0,
        BLACK,
    );
    let lr = rect(r.left(), r.top(), 60.0, r.height());
    if ui
        .interact(lr, ui.id().with(("plab", name)), Sense::hover())
        .hovered()
    {
        st.tip = Some(tip.to_string());
    }
    let tr = Rect::from_min_max(Pos2::new(r.left() + 64.0, r.top()), r.right_bottom());
    let v = p.unmodulated_normalized_value();
    let txt = p.normalized_value_to_string(v, true);
    if let Some(nv) = track(ui, st, ("ptrack", name), tr, v, &txt, false, tip) {
        setter.begin_set_parameter(p);
        setter.set_parameter_normalized(p, nv);
        setter.end_set_parameter(p);
    }
}

// ------------------------------------------------------------------ chain: add / pick / remove lanes

fn chain_card(ui: &mut egui::Ui, st: &mut UiState, pat: &mut Pattern, r: Rect) {
    let painter = ui.painter().clone();
    card(&painter, r, "Chain");
    let n = pat.count();
    let w = 98.0;
    for i in 0..MAX_LANES {
        let x = r.left() + 22.0 + i as f32 * (w + 16.0);
        let br = rect(x, r.top() + 26.0, w, ROW);
        if i < n {
            let d = pat.lanes[i].device;
            let tip = format!(
                "Lane {}: {} Click to show its device below.",
                LANE_NAMES[i],
                d.tip()
            );
            if btn(
                ui,
                st,
                ("chain", i),
                br,
                d.glyph(),
                &format!("{} {}", LANE_NAMES[i], d.name()),
                st.lane == i,
                &tip,
            )
            .clicked()
            {
                st.lane = i;
                st.step = None;
            }
            if i + 1 < n {
                painter.text(
                    Pos2::new(x + w + 8.0, br.center().y),
                    Align2::CENTER_CENTER,
                    "→",
                    sym(12.0),
                    BLACK,
                );
            }
            if n > 1
                && btn(
                    ui,
                    st,
                    ("chainx", i),
                    rect(x, r.top() + 64.0, w, ROW),
                    "✕",
                    "remove",
                    false,
                    &format!("Remove lane {}.", LANE_NAMES[i]),
                )
                .clicked()
            {
                for j in i..MAX_LANES - 1 {
                    pat.lanes[j] = pat.lanes[j + 1];
                }
                pat.lanes[MAX_LANES - 1] = Lane::new(Device::Error);
                pat.n -= 1;
                st.lane = st.lane.min(pat.count() - 1);
                st.step = None;
                return;
            }
        } else if i == n {
            if btn(
                ui,
                st,
                ("chainadd", i),
                br,
                "+",
                "lane",
                false,
                "Add a lane after this one. Up to three devices in series.",
            )
            .clicked()
            {
                let used: Vec<Device> = pat.lanes[..n].iter().map(|l| l.device).collect();
                let d = [
                    Device::Crush,
                    Device::Error,
                    Device::Scratch,
                    Device::Spin,
                    Device::Skip,
                ]
                .into_iter()
                .find(|d| !used.contains(d))
                .unwrap_or(Device::Crush);
                pat.lanes[n] = Lane::new(d);
                pat.n += 1;
                st.lane = n;
                st.step = None;
            }
        } else {
            dashed_rect(&painter, br, RULE);
        }
    }
}

// ------------------------------------------------------------------ lanes

fn lanes(ui: &mut egui::Ui, st: &mut UiState, pat: &mut Pattern, vis: &Vis, top: f32) -> f32 {
    let painter = ui.painter().clone();
    let n = pat.count();
    let bottom = top + 30.0 + n as f32 * LANE_H + 4.0;
    let title = match n {
        1 => "Lane A".to_string(),
        2 => "Lanes · A → B".to_string(),
        _ => "Lanes · A → B → C".to_string(),
    };
    card(
        &painter,
        Rect::from_min_max(Pos2::new(16.0, top), Pos2::new(1024.0, bottom)),
        &title,
    );
    if !ui.input(|i| i.pointer.primary_down()) {
        st.painting = None;
    }
    for li in 0..n {
        lane(ui, st, pat, vis, li, top + 28.0 + li as f32 * LANE_H);
    }
    bottom
}

fn lane(ui: &mut egui::Ui, st: &mut UiState, pat: &mut Pattern, vis: &Vis, li: usize, y: f32) {
    let painter = ui.painter().clone();
    let x0 = SEQ_X;
    let sel_lane = st.lane == li;
    let l = &mut pat.lanes[li];

    // ---- row 1: chip, device, mode, fill, motion, steps, length, tools
    if btn(
        ui,
        st,
        ("chip", li),
        rect(x0, y, 40.0, ROW),
        "",
        LANE_NAMES[li],
        sel_lane,
        &format!("Lane {}: show its device below.", LANE_NAMES[li]),
    )
    .clicked()
    {
        st.lane = li;
        st.step = None;
    }
    let d = stepper(
        ui,
        st,
        ("dev", li),
        rect(x0 + 48.0, y, 230.0, ROW),
        &format!("{} {}", l.device.glyph(), l.device.name()),
        "Other device.",
        l.device.tip(),
        "Other device.",
    );
    if d != 0 {
        let i = (l.device.index() as i32 + d).rem_euclid(Device::ALL.len() as i32) as usize;
        l.set_device(Device::from_index(i));
        st.lane = li;
        st.step = None;
    }
    if btn(
        ui,
        st,
        ("whole", li),
        rect(x0 + 286.0, y, 80.0, ROW),
        "",
        "whole",
        l.mode == Mode::Whole,
        "whole: every step fires. Set steps switch variant, condition and values.",
    )
    .clicked()
    {
        l.mode = Mode::Whole;
    }
    if btn(
        ui,
        st,
        ("steps", li),
        rect(x0 + 370.0, y, 80.0, ROW),
        "",
        "steps",
        l.mode == Mode::Steps,
        "steps: only set steps fire, the rest stays dry.",
    )
    .clicked()
    {
        l.mode = Mode::Steps;
    }
    let ftxt = format!("fill x{}", FILL_EVERY[l.fill_every as usize]);
    if btn(ui, st, ("fill", li), rect(x0 + 458.0, y, 96.0, ROW), "", &ftxt, l.fill_on, "Fill on: the lane stays dry and only plays a varied fill at the end of every x-th cycle. Settings below.").clicked() {
        l.fill_on = !l.fill_on;
    }
    let mi = Motion::ALL.iter().position(|m| *m == l.motion).unwrap_or(0);
    let mtxt = format!("~ {}", l.motion.name());
    if btn(
        ui,
        st,
        ("motion", li),
        rect(x0 + 558.0, y, 104.0, ROW),
        "",
        &mtxt,
        l.motion != Motion::Off,
        "Motion: repeat, roll or stretch after the device. Click to cycle, details below.",
    )
    .clicked()
    {
        l.motion = Motion::ALL[(mi + 1) % Motion::ALL.len()];
    }
    let d = stepper(
        ui,
        st,
        ("len", li),
        rect(x0 + 670.0, y, 96.0, ROW),
        &format!("{:02}", l.len),
        "Fewer steps.",
        "Steps in this lane (1 to 32). Different lengths make polyrhythms.",
        "More steps.",
    );
    l.len = (i32::from(l.len) + d).clamp(1, MAX_STEPS as i32) as u8;
    let d = stepper(
        ui,
        st,
        ("rate", li),
        rect(x0 + 770.0, y, 100.0, ROW),
        l.rate.label(),
        "Shorter steps.",
        "Step length. 1/20 and 1/28 are quintuplets and septuplets.",
        "Longer steps.",
    );
    if d != 0 {
        l.rate = l.rate.step(-d);
    }
    let tw = 28.0;
    let tx = x0 + SEQ_W - 3.0 * tw - 8.0;
    if btn(
        ui,
        st,
        ("mute", li),
        rect(tx, y, tw, ROW),
        "⊘",
        "",
        !l.on,
        &format!("Mute lane {}.", LANE_NAMES[li]),
    )
    .clicked()
    {
        l.on = !l.on;
    }
    if btn(
        ui,
        st,
        ("rnd", li),
        rect(tx + tw + 4.0, y, tw, ROW),
        "⚄",
        "",
        false,
        "Rolls steps and variants, within the device.",
    )
    .clicked()
    {
        let mut r = Rng::new(st.frame.wrapping_mul(7919) ^ li as u64);
        for i in 0..MAX_STEPS {
            l.steps[i] = if i < l.len as usize && r.f32() < 0.22 {
                let mut s = Step::new(r.below(NV as u32) as u8);
                if r.f32() < 0.25 {
                    s.cond = Cond::ALL[1 + r.below(7) as usize];
                }
                s
            } else {
                Step::default()
            };
        }
        st.step = None;
    }
    if btn(
        ui,
        st,
        ("clr", li),
        rect(tx + 2.0 * (tw + 4.0), y, tw, ROW),
        "✕",
        "",
        false,
        &format!("Clears the steps of lane {}.", LANE_NAMES[li]),
    )
    .clicked()
    {
        l.steps = [Step::default(); MAX_STEPS];
        st.step = None;
    }

    // ---- row 2: 32 steps
    let cy = y + 36.0;
    let gw = (SEQ_W - 7.0 * 8.0) / 8.0;
    let cw = (gw - 6.0) / 4.0;
    let play = vis.steps[li].load(Ordering::Relaxed);
    let active = vis.active[li].load(Ordering::Relaxed);
    let hover = ui.input(|i| i.pointer.hover_pos());
    let pressed = ui.input(|i| i.pointer.primary_pressed());
    let down = ui.input(|i| i.pointer.primary_down());
    let sec = ui.input(|i| i.pointer.secondary_clicked());
    let scroll = ui.input(|i| i.raw_scroll_delta.y);
    let names = l.device.variants();
    let flen = (FILL_LEN[l.fill_len as usize]).min(l.len) as usize;
    for si in 0..MAX_STEPS {
        let g = si / 4;
        let r = rect(
            x0 + g as f32 * (gw + 8.0) + (si % 4) as f32 * (cw + 2.0),
            cy,
            cw,
            ROW,
        );
        let valid = si < l.len as usize;
        let s = l.steps[si];
        if !valid {
            dashed_rect(&painter, r, RULE);
            continue;
        }
        let playing = l.on && play == si as i32;
        let fires = s.on || l.mode == Mode::Whole;
        let bg = if playing && active && (fires || l.fill_on) {
            RED
        } else if playing {
            Color32::from_rgb(0x88, 0x88, 0x88)
        } else if g % 2 == 1 {
            CELL2
        } else {
            WHITE
        };
        let bg = if !l.on { bg.gamma_multiply(0.55) } else { bg };
        painter.rect_filled(r, 0.0, bg);
        let ink = if bg == RED { WHITE } else { BLACK };
        if s.on {
            let t = if s.var == VAR_RND {
                "?".to_string()
            } else {
                ["a", "b", "c", "d"][s.var as usize].to_string()
            };
            painter.text(
                Pos2::new(r.center().x, r.center().y + 1.0),
                Align2::CENTER_CENTER,
                t,
                mono(22.0),
                ink,
            );
            let c = s.cond.short();
            if !c.is_empty() {
                painter.text(
                    Pos2::new(r.right() - 2.0, r.top() - 1.0),
                    Align2::RIGHT_TOP,
                    c,
                    mono(15.0),
                    if ink == WHITE { WHITE } else { RED },
                );
            }
            if s.has_lock() {
                painter.rect_filled(
                    rect(r.left() + 2.0, r.top() + 2.0, 3.0, 3.0),
                    0.0,
                    if ink == WHITE { WHITE } else { RED },
                );
            }
        } else if l.mode == Mode::Whole && !l.fill_on {
            dither(
                &painter,
                st,
                rect(r.left() + 3.0, r.bottom() - 6.0, r.width() - 6.0, 3.0),
                if ink == WHITE { WHITE } else { BLACK },
            );
        } else {
            let sz = if si % 4 == 0 { 6.0 } else { 4.0 };
            painter.rect_filled(
                Rect::from_center_size(r.center(), Vec2::splat(sz)),
                0.0,
                if playing { WHITE } else { DOT },
            );
        }
        if l.fill_on && si >= l.len as usize - flen {
            painter.rect_filled(rect(r.left(), r.bottom() + 2.0, r.width(), 3.0), 0.0, RED);
        }
        if sel_lane && st.step == Some(si) {
            painter.rect_stroke(r, 0.0, Stroke::new(2.0_f32, BLACK), StrokeKind::Outside);
        }

        let blocked = st
            .block
            .zip(hover)
            .map(|(b, p)| b.contains(p))
            .unwrap_or(false);
        let over = !blocked && hover.map(|p| r.contains(p)).unwrap_or(false);
        if !over {
            continue;
        }
        let nm = format!("{}·{:02}", LANE_NAMES[li], si + 1);
        st.tip = Some(if s.on {
            let v = if s.var == VAR_RND {
                "random variant"
            } else {
                names[s.var as usize]
            };
            format!(
                "{nm}: {v}, {}. Click: edit. Right click: clear. Wheel: variant.",
                s.cond.label()
            )
        } else {
            let v = if l.var == VAR_RND {
                "?"
            } else {
                names[l.var as usize]
            };
            format!("{nm}: empty. Click sets the lane variant \"{v}\", drag to paint.")
        });
        if pressed {
            if s.on {
                let same = sel_lane && st.step == Some(si);
                st.lane = li;
                st.step = if same { None } else { Some(si) };
            } else {
                l.steps[si] = Step::new(l.var);
                st.painting = Some((li, true));
                st.lane = li;
            }
        } else if down && st.painting == Some((li, true)) && !s.on {
            l.steps[si] = Step::new(l.var);
        }
        if sec && s.on {
            l.steps[si] = Step::default();
            if sel_lane && st.step == Some(si) {
                st.step = None;
            }
        }
        if scroll != 0.0 && s.on {
            let v = (i32::from(s.var) + scroll.signum() as i32).rem_euclid(NV as i32 + 1) as u8;
            l.steps[si].var = v;
            let txt = if v == VAR_RND {
                "random"
            } else {
                names[v as usize]
            };
            st.say = Some((format!("{nm}: {txt}"), ui.input(|i| i.time)));
        }
    }
}

// ------------------------------------------------------------------ the device panel

fn panel(
    ui: &mut egui::Ui,
    st: &mut UiState,
    pat: &mut Pattern,
    vis: &Vis,
    look: &mut Look,
    top: f32,
) {
    let painter = ui.painter().clone();
    let li = st.lane;
    let step_i = st.step.filter(|s| pat.lanes[li].steps[*s].on);
    if step_i.is_none() {
        st.step = None;
    }
    let l = &mut pat.lanes[li];
    let dev = l.device;
    let bottom = top + PANEL_H;
    let title = match step_i {
        Some(si) => format!(
            "{}·{:02} · {} {} · Step",
            LANE_NAMES[li],
            si + 1,
            dev.glyph(),
            dev.name()
        ),
        None => format!(
            "{} · {} {} · {}",
            LANE_NAMES[li],
            dev.glyph(),
            dev.name(),
            dev.model()
        ),
    };
    card(
        &painter,
        Rect::from_min_max(Pos2::new(16.0, top), Pos2::new(1024.0, bottom)),
        &title,
    );
    let x0 = SEQ_X;
    let mut y = top + 28.0;
    let lx = x0 + 132.0;
    let row_label = |p: &egui::Painter,
                     st: &mut UiState,
                     ui: &egui::Ui,
                     y: f32,
                     icon: &str,
                     name: &str,
                     tip: &str| {
        label(
            p,
            Pos2::new(x0, y + ROW / 2.0),
            Align2::LEFT_CENTER,
            icon,
            name,
            21.0,
            BLUE,
        );
        if ui
            .interact(
                rect(x0, y, 120.0, ROW),
                ui.id().with(("rl", name)),
                Sense::hover(),
            )
            .hovered()
        {
            st.tip = Some(tip.to_string());
        }
    };

    // ---- variant
    let names = dev.variants();
    let cur = match step_i {
        Some(si) => l.steps[si].var,
        None => l.var,
    };
    let vtip = if step_i.is_some() {
        "Variant of this step."
    } else {
        "Lane variant: used by whole mode, by fills and by newly set steps."
    };
    row_label(&painter, st, ui, y, "◆", "Variant", vtip);
    for v in 0..=NV {
        let (txt, tip) = if v < NV {
            (names[v], dev.variant_tip(v))
        } else {
            ("?", "?: a different variant on every trigger.")
        };
        let w = if v < NV { 124.0 } else { 52.0 };
        let r = rect(lx + v as f32 * 128.0, y, w, ROW);
        if btn(ui, st, ("var", v), r, "", txt, cur as usize == v, tip).clicked() {
            match step_i {
                Some(si) => l.steps[si].var = v as u8,
                None => l.var = v as u8,
            }
        }
    }
    if step_i.is_some()
        && btn(
            ui,
            st,
            "back",
            rect(x0 + SEQ_W - 120.0, y, 120.0, ROW),
            "←",
            "Lane",
            false,
            "Back to the values of the whole lane.",
        )
        .clicked()
    {
        st.step = None;
    }
    if btn(
        ui,
        st,
        "look",
        rect(x0 + SEQ_W - 240.0, y, 110.0, ROW),
        "◫",
        look.name(),
        false,
        &format!("Switch the displays. {}", look.tip()),
    )
    .clicked()
    {
        let i = Look::ALL.iter().position(|x| x == look).unwrap_or(0);
        *look = Look::ALL[(i + 1) % Look::ALL.len()];
    }
    y += 38.0;

    // ---- six knobs as little instruments
    let lead = vis.lead.load(Ordering::Relaxed) as usize;
    let play = if lead == li && vis.active[li].load(Ordering::Relaxed) {
        vis.progress.load(Ordering::Relaxed)
    } else {
        -1.0
    };
    let var_now = if vis.active[li].load(Ordering::Relaxed) {
        vis.var[li].load(Ordering::Relaxed)
    } else {
        cur.min(NV as u8 - 1)
    };
    let specs = dev.knobs();
    let mut kv = [0.0; NK];
    for (i, item) in kv.iter_mut().enumerate() {
        *item = match step_i {
            Some(si) => l.knob(&l.steps[si], i),
            None => l.knobs[i],
        };
    }
    let tw = (SEQ_W - 5.0 * 12.0) / 6.0;
    for (i, k) in specs.iter().enumerate() {
        let tx = x0 + i as f32 * (tw + 12.0);
        let v = kv[i];
        let inherited = step_i.map(|si| l.steps[si].lock[i] < 0.0).unwrap_or(false);
        label(
            &painter,
            Pos2::new(tx, y + 10.0),
            Align2::LEFT_CENTER,
            "",
            k.name,
            21.0,
            BLACK,
        );
        painter.text(
            Pos2::new(tx + tw, y + 10.0),
            Align2::RIGHT_CENTER,
            knob_label(k, v),
            mono(19.0),
            if inherited { DIM } else { RED },
        );
        let dr = rect(tx, y + 22.0, tw, TILE_H - 22.0);
        // the display itself, pixel-native, scaled ×2
        let mut c = Canvas::new(*look, CW, CH);
        display::knob(&mut c, dev, var_now, i, &kv, play, st.frame as u32);
        show_canvas(ui, st, ("tile", i), &c, dr);
        if inherited {
            dashed_rect(&painter, dr.expand(2.0), DIM);
        } else {
            frame_rect(&painter, dr.expand(1.0), BLACK);
        }
        let resp = ui.interact(dr, ui.id().with(("tilei", i)), Sense::click_and_drag());
        let tip = if step_i.is_some() {
            format!("{} Drag to lock it for this step only (dashed = lane value). Right click removes the lock.", k.tip)
        } else {
            format!("{} Drag or wheel to change, double click = default.", k.tip)
        };
        if resp.hovered()
            || ui
                .interact(
                    rect(tx, y, tw, 22.0),
                    ui.id().with(("tl", i)),
                    Sense::hover(),
                )
                .hovered()
        {
            st.tip = Some(tip);
        }
        let mut nv: Option<f32> = None;
        if resp.drag_started() {
            st.drag_val = v;
        }
        if resp.dragged() {
            let d = resp.drag_delta();
            st.drag_val = (st.drag_val + (d.x - d.y) / 160.0).clamp(0.0, 1.0);
            nv = Some(snap(k, st.drag_val));
        }
        if resp.hovered() {
            let sc = ui.input(|inp| inp.raw_scroll_delta.y);
            if sc != 0.0 {
                let stepv = match k.unit {
                    Unit::Pick(lb) => 1.0 / lb.len() as f32,
                    _ => 0.02,
                };
                nv = Some(snap(k, (v + sc.signum() * stepv).clamp(0.0, 1.0)));
            }
        }
        if resp.double_clicked() {
            match step_i {
                Some(si) => l.steps[si].lock[i] = NO_LOCK,
                None => l.knobs[i] = k.def,
            }
        }
        if resp.secondary_clicked() {
            if let Some(si) = step_i {
                l.steps[si].lock[i] = NO_LOCK;
            }
        }
        if let Some(nv) = nv {
            match step_i {
                Some(si) => l.steps[si].lock[i] = nv,
                None => l.knobs[i] = nv,
            }
        }
    }
    y += TILE_H + 12.0;

    // ---- condition (step only)
    if let Some(si) = step_i {
        row_label(&painter, st, ui, y, "?", "Condition", "When this step fires, like on a classic groovebox: always, only in the fill, never in the fill, every 2nd or 4th cycle, probability.");
        for (i, c) in Cond::ALL.iter().enumerate() {
            let r = rect(lx + i as f32 * 104.0, y, 98.0, ROW);
            if btn(
                ui,
                st,
                ("cond", i),
                r,
                "",
                c.label(),
                l.steps[si].cond == *c,
                c.tip(),
            )
            .clicked()
            {
                l.steps[si].cond = *c;
            }
        }
        y += 38.0;
    }

    // ---- trigger: span, vary, mix
    row_label(
        &painter,
        st,
        ui,
        y,
        "◷",
        "Trigger",
        "How long one trigger lasts and how much randomness each trigger adds.",
    );
    let sp = SPANS[l.span as usize];
    let d = stepper(
        ui,
        st,
        "span",
        rect(lx, y, 150.0, ROW),
        &format!("{sp} Step{}", if sp == 1 { "" } else { "s" }),
        "Shorter.",
        "Span: how many steps one trigger lasts. Longer gestures, e.g. a stop over one bar.",
        "Longer.",
    );
    l.span = (i32::from(l.span) + d).clamp(0, SPANS.len() as i32 - 1) as u8;
    label(
        &painter,
        Pos2::new(lx + 170.0, y + ROW / 2.0),
        Align2::LEFT_CENTER,
        "",
        "Vary",
        21.0,
        BLACK,
    );
    let vt = "Vary: every trigger rolls the knobs a little and sometimes the variant. Never exactly the same twice.";
    if let Some(nv) = track(
        ui,
        st,
        "vary",
        rect(lx + 226.0, y, 240.0, ROW),
        l.vary,
        &format!("{:.0} %", l.vary * 100.0),
        false,
        vt,
    ) {
        l.vary = nv;
    }
    label(
        &painter,
        Pos2::new(lx + 486.0, y + ROW / 2.0),
        Align2::LEFT_CENTER,
        "",
        "Mix",
        21.0,
        BLACK,
    );
    if let Some(nv) = track(
        ui,
        st,
        "lmix",
        rect(lx + 532.0, y, SEQ_W - 532.0 - 132.0, ROW),
        l.mix,
        &format!("{:.0} %", l.mix * 100.0),
        false,
        "Mix of this lane.",
    ) {
        l.mix = nv;
    }
    y += 38.0;

    // ---- motion
    row_label(
        &painter,
        st,
        ui,
        y,
        "~",
        "Motion",
        "glitch-repeat style motion after the device: repeat, roll or stretch. Optional.",
    );
    for (i, m) in Motion::ALL.iter().enumerate() {
        if btn(
            ui,
            st,
            ("mot", i),
            rect(lx + i as f32 * 84.0, y, 80.0, ROW),
            "",
            m.name(),
            l.motion == *m,
            m.tip(),
        )
        .clicked()
        {
            l.motion = *m;
        }
    }
    let d = stepper(ui, st, "mrate", rect(lx + 340.0, y, 100.0, ROW), MOTION_RATES[l.motion_rate as usize], "Longer loops.", "Length of the motion loops and grains. With Dice up, the length every trigger rolls around.", "Shorter loops.");
    l.motion_rate = (i32::from(l.motion_rate) + d).clamp(0, MOTION_RATES.len() as i32 - 1) as u8;
    let mt = match l.motion {
        Motion::Repeat => "Amount: how fast the repeats fade.",
        Motion::Roll => "Amount: how much the roll swells or fades.",
        Motion::Stretch => "Amount: how fast the stretch crawls on.",
        Motion::Off => "Amount: works once a motion is on.",
    };
    // dice: a little probability display of the loop lengths, drag to spread it
    {
        label(
            &painter,
            Pos2::new(lx + 450.0, y + ROW / 2.0),
            Align2::LEFT_CENTER,
            "⚄",
            "",
            26.0,
            BLACK,
        );
        let dr = rect(lx + 476.0, y, 150.0, ROW);
        let mut c = Canvas::new(*look, 75, (ROW / 2.0) as usize);
        let playing = vis.active[li].load(Ordering::Relaxed) && l.motion != Motion::Off;
        let cur = if playing {
            vis.m_rate[li].load(Ordering::Relaxed) as i32
        } else {
            -1
        };
        display::dice(
            &mut c,
            l.motion_rate,
            l.motion_dice,
            cur,
            l.motion != Motion::Off,
        );
        show_canvas(ui, st, "dice", &c, dr);
        if l.motion == Motion::Off {
            dashed_rect(&painter, dr.expand(2.0), DIM);
        } else {
            frame_rect(&painter, dr.expand(1.0), BLACK);
        }
        let resp = ui.interact(dr, ui.id().with("dicei"), Sense::click_and_drag());
        if resp.hovered() {
            st.tip = Some(format!(
                "Dice {:.0} %: 0 = the loop length stays fixed. Turn it up and every trigger rolls a new length around {}, like a glitch repeater. Bars = probability, red = the length playing now. Drag, wheel, double click = fixed.",
                l.motion_dice * 100.0,
                MOTION_RATES[l.motion_rate as usize]
            ));
            let sc = ui.input(|inp| inp.raw_scroll_delta.y);
            if sc != 0.0 {
                l.motion_dice = (l.motion_dice + sc.signum() * 0.05).clamp(0.0, 1.0);
            }
        }
        if resp.drag_started() {
            st.drag_val = l.motion_dice;
        }
        if resp.dragged() {
            let dd = resp.drag_delta();
            st.drag_val = (st.drag_val + (dd.x - dd.y) / 160.0).clamp(0.0, 1.0);
            l.motion_dice = st.drag_val;
        }
        if resp.double_clicked() {
            l.motion_dice = 0.0;
        }
    }
    if let Some(nv) = track(
        ui,
        st,
        "mamt",
        rect(lx + 640.0, y, SEQ_W - 640.0 - 132.0, ROW),
        l.motion_amt,
        &format!("{:.0} %", l.motion_amt * 100.0),
        l.motion == Motion::Off,
        mt,
    ) {
        l.motion_amt = nv;
    }
    y += 38.0;
    // a step shows its condition instead of the lane's fill row (the panel keeps its height)
    if step_i.is_some() {
        return;
    }

    // ---- fill
    row_label(&painter, st, ui, y, "▸", "Fill", "Fill: at the end of every x-th cycle the device plays a variation. With fill on, the lane is dry otherwise.");
    if btn(ui, st, "fillon", rect(lx, y, 88.0, ROW), "", if l.fill_on { "on" } else { "off" }, l.fill_on, "Fill mode on: only fills, dry otherwise. Off: steps with the condition fill / !fill still follow the fill cycle.").clicked() {
        l.fill_on = !l.fill_on;
    }
    let bars = f64::from(l.len) * l.rate.beats() / 4.0;
    let ev = FILL_EVERY[l.fill_every as usize];
    let bar_txt = format!("x{ev}");
    let d = stepper(ui, st, "fevery", rect(lx + 96.0, y, 110.0, ROW), &bar_txt, "More often.", &format!("A fill every x cycles. One cycle of this lane = {:.2} bars, x4 at 16 steps = every 4 bars.", bars), "Less often.");
    l.fill_every = (i32::from(l.fill_every) + d).clamp(0, FILL_EVERY.len() as i32 - 1) as u8;
    let fl = FILL_LEN[l.fill_len as usize];
    let d = stepper(
        ui,
        st,
        "flen",
        rect(lx + 214.0, y, 150.0, ROW),
        &format!("last {fl}"),
        "Shorter.",
        "How many steps at the end are the fill.",
        "Longer.",
    );
    l.fill_len = (i32::from(l.fill_len) + d).clamp(0, FILL_LEN.len() as i32 - 1) as u8;
    label(
        &painter,
        Pos2::new(lx + 384.0, y + ROW / 2.0),
        Align2::LEFT_CENTER,
        "",
        "Wild",
        21.0,
        BLACK,
    );
    {
        let fr = rect(lx + 560.0, y, x0 + SEQ_W - lx - 560.0, ROW);
        let mut c = Canvas::new(*look, (fr.width() / 2.0) as usize, (ROW / 2.0) as usize);
        let cyc = if l.on {
            i64::from(vis.cycles[li].load(Ordering::Relaxed))
        } else {
            -1
        };
        display::fill(&mut c, l, cyc, vis.steps[li].load(Ordering::Relaxed));
        show_canvas(ui, st, "filltl", &c, fr);
        frame_rect(&painter, fr.expand(1.0), BLACK);
        if ui
            .interact(fr, ui.id().with("filltlh"), Sense::hover())
            .hovered()
        {
            st.tip = Some("Fill timeline: every block is one lane cycle, red = the fill at its end. With fill on, the hollow blocks stay dry.".into());
        }
    }
    if let Some(nv) = track(ui, st, "famt", rect(lx + 436.0, y, 112.0, ROW), l.fill_amt, &format!("{:.0} %", l.fill_amt * 100.0), false, "Wild: how far the fill leaves the pattern. Rises towards the end: shorter loops, more damage, other variants.") {
        l.fill_amt = nv;
    }
    let _ = y;
}

/// Upload a canvas as a texture (nearest neighbour, integer scale) and draw it into `r`.
fn show_canvas(ui: &mut egui::Ui, st: &mut UiState, id: impl std::hash::Hash, c: &Canvas, r: Rect) {
    let id = ui.id().with(("canvas", id));
    let px: Vec<Color32> = c
        .rgba()
        .iter()
        .map(|p| Color32::from_rgb(p[0], p[1], p[2]))
        .collect();
    let img = ColorImage {
        size: [c.w, c.h],
        pixels: px,
    };
    let tex = st.tex.entry(id).or_insert_with(|| {
        ui.ctx().load_texture(
            format!("{id:?}"),
            ColorImage::new([1, 1], Color32::BLACK),
            TextureOptions::NEAREST,
        )
    });
    tex.set(img, TextureOptions::NEAREST);
    ui.painter().image(
        tex.id(),
        r,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        WHITE,
    );
}

fn r_contains(r: &Rect, p: Pos2) -> bool {
    r.contains(p)
}

/// Stepped knobs snap to their choices so the label never lies.
fn snap(k: &Knob, v: f32) -> f32 {
    match k.unit {
        Unit::Pick(l) => {
            let n = l.len() as f32;
            ((pick(l, v) as f32) + 0.5) / n
        }
        _ => v,
    }
}

// ------------------------------------------------------------------ presets

fn preset_bar(
    ui: &mut egui::Ui,
    st: &mut UiState,
    setter: &ParamSetter,
    params: &DvdParams,
    pat: &mut Pattern,
) {
    let painter = ui.painter().clone();
    let factory = presets();
    let user: Vec<Preset> = params
        .user_presets
        .read()
        .map(|u| u.clone())
        .unwrap_or_default();
    let mut names: Vec<String> = factory.iter().map(|p| p.name.clone()).collect();
    names.extend(user.iter().map(|p| p.name.clone()));
    let cur = params
        .preset_name
        .read()
        .map(|n| n.clone())
        .unwrap_or_default();
    let idx = names.iter().position(|n| *n == cur).unwrap_or(0);
    let y = 16.0;
    painter.text(
        Pos2::new(400.0, y + 14.0),
        Align2::LEFT_CENTER,
        "Preset",
        mono(21.0),
        WHITE,
    );
    let mut pick_name: Option<String> = None;
    if btn(
        ui,
        st,
        "pprev",
        rect(466.0, y, 28.0, ROW),
        "",
        "‹",
        false,
        "Previous preset.",
    )
    .clicked()
    {
        pick_name = Some(names[(idx + names.len() - 1) % names.len()].clone());
    }
    let nr = rect(500.0, y, 230.0, ROW);
    let resp = ui.interact(nr, ui.id().with("pname"), Sense::click());
    painter.rect_filled(nr, 0.0, if resp.hovered() { CTLH } else { CTL });
    frame_rect(&painter, nr, BLACK);
    painter.text(
        Pos2::new(nr.left() + 10.0, nr.center().y),
        Align2::LEFT_CENTER,
        &cur,
        mono(20.0),
        BLACK,
    );
    painter.text(
        Pos2::new(nr.right() - 10.0, nr.center().y),
        Align2::RIGHT_CENTER,
        "▼",
        sym(12.0),
        BLACK,
    );
    if resp.hovered() {
        st.tip = Some("Open the preset list.".into());
    }
    if resp.clicked() {
        st.menu = !st.menu;
    }
    if btn(
        ui,
        st,
        "pnext",
        rect(736.0, y, 28.0, ROW),
        "",
        "›",
        false,
        "Next preset.",
    )
    .clicked()
    {
        pick_name = Some(names[(idx + 1) % names.len()].clone());
    }
    if btn(
        ui,
        st,
        "psave",
        rect(770.0, y, 72.0, ROW),
        "▼",
        "save",
        false,
        "Saves the current state as a user preset (in the project).",
    )
    .clicked()
    {
        let mut n = 1;
        while names.iter().any(|x| *x == format!("User {n}")) {
            n += 1;
        }
        let name = format!("User {n}");
        if let Ok(mut u) = params.user_presets.write() {
            u.push(Preset {
                name: name.clone(),
                category: "User".into(),
                pattern: pat.clone(),
                wear: params.wear.value(),
            });
        }
        if let Ok(mut w) = params.preset_name.write() {
            *w = name.clone();
        }
        st.say = Some((format!("Saved as \"{name}\"."), ui.input(|i| i.time)));
    }
    if btn(
        ui,
        st,
        "pinit",
        rect(848.0, y, 72.0, ROW),
        "○",
        "init",
        false,
        "Clear everything and start over.",
    )
    .clicked()
    {
        pick_name = Some("Init".into());
    }
    let byp = params.bypass.value();
    if btn(
        ui,
        st,
        "bypass",
        rect(928.0, y, 96.0, ROW),
        "⊙",
        "bypass",
        byp,
        "Bypass: passes the audio through.",
    )
    .clicked()
    {
        setter.begin_set_parameter(&params.bypass);
        setter.set_parameter(&params.bypass, !byp);
        setter.end_set_parameter(&params.bypass);
    }

    if !st.menu {
        st.block = None;
    }
    if st.menu {
        // all presets at once, one column per category; an egui Area so nothing below gets the clicks
        let mut cols: Vec<(String, Vec<String>)> = CATEGORIES
            .iter()
            .map(|c| {
                (
                    c.to_string(),
                    factory
                        .iter()
                        .filter(|p| p.category == *c)
                        .map(|p| p.name.clone())
                        .collect(),
                )
            })
            .collect();
        if !user.is_empty() {
            cols.push(("User".into(), user.iter().map(|p| p.name.clone()).collect()));
        }
        let rows = cols.iter().map(|c| c.1.len()).max().unwrap_or(1);
        let mr = rect(16.0, y + 34.0, 1008.0, 40.0 + rows as f32 * 24.0 + 10.0);
        let cw = (mr.width() - 16.0) / cols.len() as f32;
        let click = ui.input(|inp| inp.pointer.primary_clicked());
        let hover = ui.input(|inp| inp.pointer.hover_pos());
        let mut inside = false;
        st.block = Some(mr.expand(8.0));
        egui::Area::new(egui::Id::new("presetmenu"))
            .order(egui::Order::Foreground)
            .fixed_pos(mr.min)
            .show(ui.ctx(), |aui| {
                let resp = aui.allocate_rect(
                    Rect::from_min_size(mr.min, mr.size() + Vec2::splat(6.0)),
                    Sense::click(),
                );
                inside = resp.hovered();
                let p = aui.painter();
                p.rect_filled(mr.translate(Vec2::new(6.0, 6.0)), 0.0, BLACK);
                p.rect_filled(mr, 0.0, GREY);
                frame_rect(p, mr, BLACK);
                for (ci, (cat, names)) in cols.iter().enumerate() {
                    let x = mr.left() + 8.0 + ci as f32 * cw;
                    p.text(
                        Pos2::new(x + 8.0, mr.top() + 18.0),
                        Align2::LEFT_CENTER,
                        cat,
                        mono(19.0),
                        BLUE,
                    );
                    p.rect_filled(rect(x + 8.0, mr.top() + 32.0, cw - 24.0, 1.0), 0.0, RULE);
                    for (i, name) in names.iter().enumerate() {
                        let r = rect(x, mr.top() + 40.0 + i as f32 * 24.0, cw - 8.0, 24.0);
                        let hov = hover.map(|pp| r.contains(pp)).unwrap_or(false);
                        let on = hov || *name == cur;
                        if on {
                            p.rect_filled(r, 0.0, RED);
                        }
                        p.text(
                            Pos2::new(r.left() + 8.0, r.center().y),
                            Align2::LEFT_CENTER,
                            name,
                            mono(20.0),
                            if on { WHITE } else { BLACK },
                        );
                        if hov && click {
                            pick_name = Some(name.clone());
                        }
                    }
                }
            });
        if !inside && hover.map(|pp| r_contains(&mr, pp)).unwrap_or(false) {
            inside = true;
        }
        let ip = ui
            .input(|inp| inp.pointer.interact_pos())
            .unwrap_or_default();
        if click && !mr.contains(ip) && !nr.contains(ip) {
            st.menu = false;
        }
        if inside {
            st.tip = Some(
                "Presets: single lane or several, effects, rhythms and material to resample."
                    .into(),
            );
        }
    }

    if let Some(name) = pick_name {
        if let Some(p) = factory
            .iter()
            .chain(user.iter())
            .find(|p| p.name == name)
            .cloned()
        {
            *pat = p.pattern.clone();
            pat.sanitize();
            setter.begin_set_parameter(&params.wear);
            setter.set_parameter(&params.wear, p.wear);
            setter.end_set_parameter(&params.wear);
            if let Ok(mut w) = params.preset_name.write() {
                *w = name;
            }
            st.lane = 0;
            st.step = None;
            st.menu = false;
        }
    }
}

// ------------------------------------------------------------------ status line + disc

fn status(ui: &mut egui::Ui, st: &mut UiState, vis: &Vis, pat: &Pattern) {
    let p = ui.painter().clone();
    let y = st.want_h as f32 - 40.0;
    p.rect_filled(rect(0.0, y, WIDTH as f32, 40.0), 0.0, BLUE);
    p.rect_filled(rect(20.0, y + 16.0, 8.0, 8.0), 0.0, LRED);
    let now = ui.input(|i| i.time);
    let say = st.say.clone().filter(|(_, t0)| now - t0 < 2.5);
    if say.is_none() {
        st.say = None;
    }
    let (key, kc, msg) = if let Some(t) = &st.tip {
        ("?".to_string(), CYAN, t.clone())
    } else if let Some((s, _)) = say {
        ("»".to_string(), YELLOW, s)
    } else {
        let lead = (vis.lead.load(Ordering::Relaxed) as usize).min(pat.count() - 1);
        let l = &pat.lanes[lead];
        let lname = LANE_NAMES[lead];
        let msg = if !vis.playing.load(Ordering::Relaxed) {
            "disc idle. Press play in the host to start the sequencer.".to_string()
        } else if vis.active[lead].load(Ordering::Relaxed) {
            let v = vis.var[lead].load(Ordering::Relaxed) as usize;
            let vn = l.device.variants().get(v).copied().unwrap_or("?");
            let fill = if vis.fill[lead].load(Ordering::Relaxed) {
                " · fill"
            } else {
                ""
            };
            if vis.error.load(Ordering::Relaxed) {
                format!("read error: {vn}{fill}")
            } else {
                format!("{} {}: {vn}{fill}", l.device.glyph(), l.device.name())
            }
        } else {
            "reading ok".to_string()
        };
        (format!("[{lname}]"), YELLOW, msg)
    };
    let x = 40.0;
    let g = p.layout_no_wrap(key, mono(22.0), kc);
    let kw = g.size().x;
    p.galley(Pos2::new(x, y + 20.0 - g.size().y / 2.0), g, kc);
    p.with_clip_rect(rect(0.0, y, WIDTH as f32 - 16.0, 40.0))
        .text(
            Pos2::new(x + kw + 10.0, y + 20.0),
            Align2::LEFT_CENTER,
            msg,
            mono(22.0),
            WHITE,
        );
}

/// 1-bit dithered disc, 100×100 pixels scaled ×3, cut off by the top-left window edge.
/// The angle follows the lead device's read head, so skip jumps back, scratch rocks,
/// spin slows down and error freezes. Crush pixelates, error scratches, a fill flashes
/// the rim, a motion leaves ghost rings.
fn draw_disc(ui: &mut egui::Ui, ctx: &egui::Context, vis: &Vis, st: &mut UiState, pat: &Pattern) {
    const N: usize = 100;
    let lead = (vis.lead.load(Ordering::Relaxed) as usize).min(pat.count() - 1);
    let active = vis.active[lead].load(Ordering::Relaxed);
    let dev = pat.lanes[lead].device;
    let a = vis.angle.load(Ordering::Relaxed) * std::f32::consts::TAU;
    let crush = if active && dev == Device::Crush {
        vis.crush.load(Ordering::Relaxed)
    } else {
        0.0
    };
    let error = active && vis.error.load(Ordering::Relaxed);
    let fill = active && vis.fill[lead].load(Ordering::Relaxed);
    let motion = active && vis.motion.load(Ordering::Relaxed);
    let prog = vis.progress.load(Ordering::Relaxed);
    // every jump of the read head (a skip round, a held block, a motion loop restarting)
    // tears the data rings for a few frames
    for i in 0..MAX_LANES {
        let j = vis.jumps[i].load(Ordering::Relaxed);
        if j != st.jumps_seen[i] {
            st.jumps_seen[i] = j;
            if i == lead && active {
                st.flash = st.frame;
            }
        }
    }
    let tear = active && st.frame.saturating_sub(st.flash) < 5;
    let tear_off = 0.18 + 0.1 * ((st.flash % 7) as f32);
    // the segment being looped, as a wedge on the disc (angle per beat = half a turn)
    let loop_beats = if active {
        vis.loop_beats.load(Ordering::Relaxed)
    } else {
        0.0
    };
    let loop_pos = vis.loop_pos.load(Ordering::Relaxed);
    let wedge = if loop_beats > 0.0 {
        let span =
            (loop_beats * 0.5 * std::f32::consts::TAU).clamp(0.1, std::f32::consts::TAU * 0.92);
        // the laser is fixed at 0.95 rad and the disc turns under it: the segment it loops
        // sits on the laser, turns with the disc and snaps back at every restart
        Some((0.95 - (1.0 - loop_pos) * span, span))
    } else {
        None
    };
    let in_wedge = |phi: f32| -> bool {
        match wedge {
            Some((w0, span)) => (phi - w0).rem_euclid(std::f32::consts::TAU) < span,
            None => false,
        }
    };
    let on_edge = |phi: f32, r: f32| -> bool {
        match wedge {
            Some((w0, span)) => {
                let d0 = (phi - w0).rem_euclid(std::f32::consts::TAU);
                let d1 = (phi - w0 - span).rem_euclid(std::f32::consts::TAU);
                let e = 0.035 / r.max(0.2);
                d0 < e || d0 > std::f32::consts::TAU - e || d1 < e || d1 > std::f32::consts::TAU - e
            }
            None => false,
        }
    };
    let scratching = active && dev == Device::Scratch;
    let blk = 1 + (crush * 7.0) as usize;
    let levels = if crush > 0.0 {
        16.0 - crush * 13.0
    } else {
        16.0
    };
    let mut img = ColorImage::new([N, N], Color32::TRANSPARENT);
    for j in 0..N {
        for i in 0..N {
            // crush: sample the disc on a coarser grid
            let (si, sj) = ((i / blk) * blk + blk / 2, (j / blk) * blk + blk / 2);
            let u = (si as f32 + 0.5) / N as f32 * 2.0 - 1.0;
            let v = (sj as f32 + 0.5) / N as f32 * 2.0 - 1.0;
            let r = (u * u + v * v).sqrt();
            if r > 1.0 || r < 0.13 {
                continue;
            }
            let mut phi = v.atan2(u);
            // a jump tears every other band of the data area sideways
            if tear && r > 0.36 && ((r * 22.0) as i32) % 2 == 0 {
                phi += tear_off;
            }
            let rim = r > 0.965;
            // the looped segment: a red rim arc and red edges across the data area
            if wedge.is_some()
                && r > 0.36
                && ((rim && in_wedge(phi)) || (r < 0.965 && on_edge(phi, r) && (i + j) % 2 == 0))
            {
                img.pixels[j * N + i] = LRED;
                continue;
            }
            let on = if rim || r < 0.18 {
                true
            } else if r < 0.36 {
                let d = (phi - a).rem_euclid(std::f32::consts::TAU);
                (r > 0.22 && r < 0.33 && d < 0.3) || (r > 0.345 && r < 0.36)
            } else {
                let c1 = (2.0 * (phi - a)).cos().max(0.0).powi(6);
                let c2 = (2.0 * (phi - a - 0.7)).cos().max(0.0).powi(16);
                let lum = 0.06 + 0.8 * c1 + 0.35 * c2 + (r - 0.36) * 0.2;
                let lum = (lum * levels).floor() / levels;
                let ghost = motion && ((r * 14.0 - prog * 6.0).fract() < 0.12);
                lum > (BAYER[j & 3][i & 3] + 0.5) / 16.0 || ghost
            };
            if on {
                let c = if rim && fill && (st.frame / 4) % 2 == 0 {
                    LRED
                } else if r > 0.36 && r < 0.965 {
                    WHITE
                } else {
                    CYAN
                };
                img.pixels[j * N + i] = c;
            }
        }
    }
    // error: scratches across the data area
    if error {
        let mut rng = Rng::new(0xD15C);
        for _ in 0..5 {
            let a0 = rng.f32() * std::f32::consts::TAU;
            let a1 = a0 + 0.6 + rng.f32() * 1.4;
            let r0 = 0.4 + rng.f32() * 0.5;
            for s in 0..60 {
                let t = s as f32 / 59.0;
                let ang = a0 + (a1 - a0) * t + a;
                let rr = r0 + (t - 0.5) * 0.25;
                let x = (N as f32 / 2.0 + ang.cos() * rr * N as f32 / 2.0) as usize;
                let y = (N as f32 / 2.0 + ang.sin() * rr * N as f32 / 2.0) as usize;
                if x < N && y < N {
                    img.pixels[y * N + x] = BLACK;
                }
            }
        }
    }
    // scratch: a thumb on the disc
    if scratching {
        let (hx, hy) = (
            N as f32 / 2.0 + 0.42f32.cos() * N as f32 * 0.4,
            N as f32 / 2.0 + 0.42f32.sin() * N as f32 * 0.4,
        );
        for j in 0..N {
            for i in 0..N {
                let d = ((i as f32 - hx).powi(2) + (j as f32 - hy).powi(2)).sqrt();
                if d < 6.5 {
                    img.pixels[j * N + i] = if d > 5.3 { WHITE } else { BLACK };
                }
            }
        }
    }
    // a jump: the laser streaks across the tracks
    if tear {
        for s in 0..24 {
            let rr = 0.4 + s as f32 * 0.022;
            let x = (N as f32 / 2.0 + 0.95f32.cos() * N as f32 * rr / 2.0) as usize;
            let y = (N as f32 / 2.0 + 0.95f32.sin() * N as f32 * rr / 2.0) as usize;
            if x < N && y < N && s % 2 == 0 {
                img.pixels[y * N + x] = LRED;
            }
        }
    }
    // the laser: still while reading, searching on an error
    let lr = if error {
        0.4 + 0.5 * (st.frame as f32 * 0.37).sin().abs()
    } else {
        0.66
    };
    let blink = active && dev == Device::Skip && (prog * 16.0).fract() < 0.5;
    let dx = (N as f32 / 2.0 + 0.95f32.cos() * N as f32 * lr / 2.0).round() as usize;
    let dy = (N as f32 / 2.0 + 0.95f32.sin() * N as f32 * lr / 2.0).round() as usize;
    if !blink {
        for (ox, oy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            if dy + oy < N && dx + ox < N {
                img.pixels[(dy + oy) * N + dx + ox] = LRED;
            }
        }
    }
    match &mut st.disc {
        Some(t) => t.set(img, TextureOptions::NEAREST),
        None => st.disc = Some(ctx.load_texture("disc", img, TextureOptions::NEAREST)),
    }
    if let Some(t) = &st.disc {
        let r = rect(110.0 - 150.0, 4.0 - 150.0, 300.0, 300.0);
        ui.painter().image(
            t.id(),
            r,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            WHITE,
        );
    }
}
