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
pub const HEIGHT: u32 = 874;

/// The window grows and shrinks with the lanes, so one lane leaves no empty space.
pub fn height_for(lanes: usize) -> u32 {
    196 + lanes_h(lanes) as u32 + 22 + PANEL_H as u32 + 8 + 40
}

/// Height of the lanes card: the lanes, plus the "+ lane" row while there is room for one.
fn lanes_h(n: usize) -> f32 {
    if n < MAX_LANES {
        66.0 + 80.0 * n as f32
    } else {
        34.0 + 80.0 * n as f32
    }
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
/// The device panel: title, variant row, the six displays, the three boxes. Same for a lane and a step.
const PANEL_H: f32 = 28.0 + 38.0 + TILE_H + 22.0 + BOX_H + 16.0;
/// The Trigger / Motion / Fill boxes: three rows each.
const BOX_H: f32 = 128.0;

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
    /// The popup drawn this frame (blocks the step cells next frame).
    block_next: Option<Rect>,
    /// The open popup list (device, lane menu, condition), if any.
    pop: Option<egui::Id>,
    /// Drag distance not yet turned into steps by a drag number.
    drag_acc: f32,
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
        block_next: None,
        pop: None,
        drag_acc: 0.0,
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
    // popups drawn last frame keep the step cells under them quiet this frame
    st.block = st.block_next.take();
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        st.pop = None;
        st.menu = false;
        st.step = None;
    }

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

    // ---- master: the global controls in one card
    let y = 64.0;
    card(&painter, rect(264.0, y, 760.0, 112.0), "Master");
    param_row(ui, st, setter, &params.wear, rect(286.0, y + 26.0, 390.0, ROW), "░", "Wear", "Wear: the big knob. Moves every device from a clean to a scratched disc. Good for automation.");
    param_row(ui, st, setter, &params.mix, rect(694.0, y + 26.0, 308.0, ROW), "◐", "Mix", "Mix: amount of effect for the whole plugin. 0 % = dry, 100 % = effect only.");
    param_row(ui, st, setter, &params.seed, rect(286.0, y + 64.0, 250.0, ROW), "#", "Seed", "Seed: same seed = same randomness at the same song position. Another seed = another take.");
    if btn(ui, st, "take", rect(546.0, y + 64.0, 130.0, ROW), "⚄", "new take", false, "Rolls a new seed: the same pattern plays another take.").clicked() {
        let mut r = Rng::new(st.frame.wrapping_mul(6007) ^ 0x5eed);
        let s = r.below(1000) as i32;
        setter.begin_set_parameter(&params.seed);
        setter.set_parameter(&params.seed, s);
        setter.end_set_parameter(&params.seed);
    }
    param_row(ui, st, setter, &params.gain, rect(694.0, y + 64.0, 200.0, ROW), "▶", "Out", "Out: output level, -24 to +12 dB.");
    let byp = params.bypass.value();
    if btn(ui, st, "bypass", rect(906.0, y + 64.0, 96.0, ROW), "⊙", "bypass", byp, "Bypass: passes the audio through.").clicked() {
        setter.begin_set_parameter(&params.bypass);
        setter.set_parameter(&params.bypass, !byp);
        setter.end_set_parameter(&params.bypass);
    }

    let lanes_bottom = lanes(ui, st, &mut pat, vis, 196.0);
    let mut look = Look::from_index(params.look.read().map(|l| *l).unwrap_or(0));
    let look0 = look;
    panel(ui, st, &mut pat, vis, look, lanes_bottom + 22.0);
    // the display look is a view setting: top right, next to the presets
    if btn(ui, st, "look", rect(928.0, 16.0, 96.0, ROW), "◫", look.name(), false, &format!("Switch the displays. {}", look.tip())).clicked() {
        let i = Look::ALL.iter().position(|x| *x == look).unwrap_or(0);
        look = Look::ALL[(i + 1) % Look::ALL.len()];
    }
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

// ------------------------------------------------------------------ popups and drag numbers

/// Opens or closes the popup `key`.
fn pop_toggle(st: &mut UiState, key: egui::Id) {
    st.pop = if st.pop == Some(key) { None } else { Some(key) };
}

/// A list under `anchor` while popup `key` is open. Items: (text, explanation).
/// Returns the picked item; a click anywhere else closes it.
fn popup(
    ui: &mut egui::Ui,
    st: &mut UiState,
    key: egui::Id,
    anchor: Rect,
    w: f32,
    items: &[(String, String)],
    cur: Option<usize>,
    up: bool,
) -> Option<usize> {
    if st.pop != Some(key) {
        return None;
    }
    let ih = 26.0;
    let mh = 8.0 + items.len() as f32 * ih + 8.0;
    let my = if up { anchor.top() - 4.0 - mh } else { anchor.bottom() + 4.0 };
    let mr = rect(anchor.left(), my, w, mh);
    let click = ui.input(|i| i.pointer.primary_clicked());
    let hover = ui.input(|i| i.pointer.hover_pos());
    let mut picked = None;
    st.block_next = Some(mr.expand(8.0));
    egui::Area::new(key.with("area"))
        .order(egui::Order::Foreground)
        .fixed_pos(mr.min)
        .show(ui.ctx(), |aui| {
            aui.allocate_rect(Rect::from_min_size(mr.min, mr.size() + Vec2::splat(6.0)), Sense::click());
            let p = aui.painter();
            p.rect_filled(mr.translate(Vec2::new(6.0, 6.0)), 0.0, BLACK);
            p.rect_filled(mr, 0.0, GREY);
            frame_rect(p, mr, BLACK);
            for (i, (txt, sub)) in items.iter().enumerate() {
                let r = rect(mr.left() + 4.0, mr.top() + 8.0 + i as f32 * ih, w - 8.0, ih);
                let hov = hover.map(|pp| r.contains(pp)).unwrap_or(false);
                let on = hov || cur == Some(i);
                if on {
                    p.rect_filled(r, 0.0, RED);
                }
                label(p, Pos2::new(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, "", txt, 20.0, if on { WHITE } else { BLACK });
                if !sub.is_empty() {
                    p.text(Pos2::new(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, sub, mono(17.0), if on { WHITE } else { DIM });
                }
                if hov && click {
                    picked = Some(i);
                }
            }
        });
    let ip = ui.input(|i| i.pointer.interact_pos()).unwrap_or_default();
    if picked.is_some() || (click && !mr.contains(ip) && !anchor.contains(ip)) {
        st.pop = None;
    }
    if hover.map(|pp| mr.contains(pp)).unwrap_or(false) {
        st.tip = Some("Pick one. Esc or a click elsewhere closes the list.".into());
    }
    picked
}

/// A value box you drag up/down (or scroll). Click = one up, right click = one down.
/// Returns the change in steps (up = positive).
fn dragnum(ui: &mut egui::Ui, st: &mut UiState, id: impl std::hash::Hash, r: Rect, txt: &str, tip: &str) -> i32 {
    let resp = ui.interact(r, ui.id().with(("dn", id)), Sense::click_and_drag());
    let p = ui.painter();
    p.rect_filled(r, 0.0, if resp.hovered() || resp.dragged() { CTLH } else { CTL });
    frame_rect(p, r, BLACK);
    p.text(Pos2::new(r.center().x - 6.0, r.center().y), Align2::CENTER_CENTER, txt, mono(20.0), BLACK);
    p.text(Pos2::new(r.right() - 8.0, r.center().y), Align2::CENTER_CENTER, "↕", sym(11.0), DIM);
    let mut d = 0;
    if resp.hovered() {
        st.tip = Some(format!("{tip} Drag up/down or scroll. Click = up, right click = down."));
        let sc = ui.input(|i| i.raw_scroll_delta.y);
        if sc != 0.0 {
            d += sc.signum() as i32;
        }
    }
    if resp.drag_started() {
        st.drag_acc = 0.0;
    }
    if resp.dragged() {
        let dd = resp.drag_delta();
        st.drag_acc += dd.x - dd.y;
        while st.drag_acc >= 14.0 {
            d += 1;
            st.drag_acc -= 14.0;
        }
        while st.drag_acc <= -14.0 {
            d -= 1;
            st.drag_acc += 14.0;
        }
    }
    if resp.clicked() {
        d += 1;
    }
    if resp.secondary_clicked() {
        d -= 1;
    }
    d
}

/// A group box inside the panel: thin frame, title in the top-left corner.
fn group(p: &egui::Painter, r: Rect, icon: &str, title: &str, hot: bool) {
    frame_rect(p, r, BLACK);
    let g = label(p, Pos2::new(-1000.0, -1000.0), Align2::LEFT_TOP, icon, title, 20.0, BLUE);
    let tr = rect(r.left() + 8.0, r.top() - 9.0, g.width() + 12.0, 18.0);
    p.rect_filled(tr, 0.0, GREY);
    label(p, Pos2::new(tr.left() + 6.0, tr.center().y), Align2::LEFT_CENTER, icon, title, 20.0, if hot { RED } else { BLUE });
}

/// Covers controls that do not belong to what is being edited. Clicking it calls the
/// owner (e.g. back to the lane). Drawn after the controls, so it takes their clicks.
fn veil(ui: &mut egui::Ui, st: &mut UiState, id: impl std::hash::Hash, r: Rect, msg: &str, tip: &str) -> bool {
    let p = ui.painter();
    p.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(0xAA, 0xAA, 0xAA, 205));
    p.text(r.center(), Align2::CENTER_CENTER, msg, mono(19.0), DIM);
    let resp = ui.interact(r, ui.id().with(("veil", id)), Sense::click());
    if resp.hovered() {
        st.tip = Some(tip.to_string());
    }
    resp.clicked()
}

fn small_label(p: &egui::Painter, x: f32, y: f32, txt: &str) {
    p.text(Pos2::new(x, y + ROW / 2.0), Align2::LEFT_CENTER, txt, mono(20.0), BLACK);
}

// ------------------------------------------------------------------ lanes: when things happen

fn lanes(ui: &mut egui::Ui, st: &mut UiState, pat: &mut Pattern, vis: &Vis, top: f32) -> f32 {
    let painter = ui.painter().clone();
    let n = pat.count();
    let bottom = top + lanes_h(n);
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
        if lane(ui, st, pat, vis, li, top + 28.0 + li as f32 * LANE_H) {
            // the lane list changed (removed / moved): draw it fresh next frame
            return bottom;
        }
    }
    if n < MAX_LANES {
        let y = top + 28.0 + n as f32 * LANE_H;
        if btn(ui, st, "addlane", rect(SEQ_X, y, 130.0, ROW), "+", "lane", false, "Add a lane after the last one. Up to three devices in series: A → B → C.").clicked() {
            let used: Vec<Device> = pat.lanes[..n].iter().map(|l| l.device).collect();
            let d = [Device::Crush, Device::Error, Device::Scratch, Device::Spin, Device::Skip]
                .into_iter()
                .find(|d| !used.contains(d))
                .unwrap_or(Device::Crush);
            pat.lanes[n] = Lane::new(d);
            pat.n += 1;
            st.lane = n;
            st.step = None;
        }
        painter.text(
            Pos2::new(SEQ_X + 146.0, y + ROW / 2.0),
            Align2::LEFT_CENTER,
            "up to three devices in series, each one plays into the next",
            mono(19.0),
            DIM,
        );
    }
    bottom
}

/// Draws one lane. Returns true when the lane list changed under it.
fn lane(ui: &mut egui::Ui, st: &mut UiState, pat: &mut Pattern, vis: &Vis, li: usize, y: f32) -> bool {
    let painter = ui.painter().clone();
    let x0 = SEQ_X;
    let sel_lane = st.lane == li;
    let n = pat.count();

    // ---- row 1: lane head = device, play mode, length × rate, mix, tools
    {
        let l = &pat.lanes[li];
        let head = rect(x0, y, 210.0, ROW);
        let arrow = rect(head.right() - 30.0, y, 30.0, ROW);
        let body = Rect::from_min_max(head.min, Pos2::new(arrow.left(), head.bottom()));
        let resp = ui.interact(body, ui.id().with(("head", li)), Sense::click());
        let aresp = ui.interact(arrow, ui.id().with(("heada", li)), Sense::click());
        let fill = if sel_lane { RED } else if resp.hovered() { CTLH } else { CTL };
        painter.rect_filled(head, 0.0, fill);
        frame_rect(&painter, head, BLACK);
        let ink = if sel_lane { WHITE } else { BLACK };
        painter.text(Pos2::new(head.left() + 10.0, head.center().y), Align2::LEFT_CENTER, LANE_NAMES[li], mono(22.0), ink);
        label(&painter, Pos2::new(head.left() + 34.0, head.center().y), Align2::LEFT_CENTER, l.device.glyph(), l.device.name(), 20.0, ink);
        painter.rect_filled(rect(arrow.left(), y + 4.0, 1.0, ROW - 8.0), 0.0, ink);
        painter.text(arrow.center(), Align2::CENTER_CENTER, "▼", sym(11.0), if aresp.hovered() { if sel_lane { YELLOW } else { RED } } else { ink });
        if resp.hovered() {
            st.tip = Some(format!("Lane {}: {} Click to show it below.", LANE_NAMES[li], l.device.tip()));
        }
        if aresp.hovered() {
            st.tip = Some(format!("Lane {}: pick another device.", LANE_NAMES[li]));
        }
        if resp.clicked() {
            st.lane = li;
            st.step = None;
        }
        let key = ui.id().with(("devpop", li));
        if aresp.clicked() {
            pop_toggle(st, key);
        }
        let items: Vec<(String, String)> = Device::ALL
            .iter()
            .map(|d| (format!("{} {}", d.glyph(), d.name()), d.model().to_string()))
            .collect();
        if let Some(i) = popup(ui, st, key, head, 660.0, &items, Some(l.device.index()), false) {
            pat.lanes[li].set_device(Device::from_index(i));
            st.lane = li;
            st.step = None;
        }
    }
    let l = &mut pat.lanes[li];

    // play mode: one switch for every / set / fill
    let modes: [(&str, &str); 3] = [
        ("every", "every: every step fires the device. Set steps change variant, condition and values."),
        ("set", "set: only the steps you set fire, the rest stays dry."),
        ("fill", "fill: the lane stays dry and only plays a fill at the end of every x-th cycle (Fill box below)."),
    ];
    let cur_mode = if l.fill_on { 2 } else if l.mode == Mode::Whole { 0 } else { 1 };
    for (i, (name, tip)) in modes.iter().enumerate() {
        if btn(ui, st, ("mode", li, i), rect(x0 + 218.0 + i as f32 * 72.0, y, 70.0, ROW), "", name, cur_mode == i, tip).clicked() {
            match i {
                0 => {
                    l.mode = Mode::Whole;
                    l.fill_on = false;
                }
                1 => {
                    l.mode = Mode::Steps;
                    l.fill_on = false;
                }
                _ => l.fill_on = true,
            }
        }
    }

    // length × rate
    let d = dragnum(ui, st, ("len", li), rect(x0 + 444.0, y, 74.0, ROW), &format!("{:02}", l.len), "Steps in this lane (1 to 32). Different lengths make polyrhythms.");
    l.len = (i32::from(l.len) + d).clamp(1, MAX_STEPS as i32) as u8;
    painter.text(Pos2::new(x0 + 527.0, y + ROW / 2.0), Align2::CENTER_CENTER, "×", sym(13.0), BLACK);
    let d = dragnum(ui, st, ("rate", li), rect(x0 + 536.0, y, 80.0, ROW), l.rate.label(), "Step length. Up = longer. 1/20 and 1/28 are quintuplets and septuplets.");
    if d != 0 {
        l.rate = l.rate.step(-d);
    }

    // lane mix, like a channel fader
    small_label(&painter, x0 + 630.0, y, "mix");
    if let Some(nv) = track(ui, st, ("lmix", li), rect(x0 + 666.0, y, 160.0, ROW), l.mix, &format!("{:.0} %", l.mix * 100.0), false, "Mix of this lane: how much of its device plays into the next lane. The Master mix is for the whole plugin.") {
        l.mix = nv;
    }

    // tools: mute, generate, clear, lane menu
    let tw = 28.0;
    let tx = x0 + SEQ_W - 4.0 * tw - 12.0;
    if btn(ui, st, ("mute", li), rect(tx, y, tw, ROW), "⊘", "", !l.on, &format!("Mute lane {}.", LANE_NAMES[li])).clicked() {
        l.on = !l.on;
    }
    if btn(ui, st, ("rnd", li), rect(tx + tw + 4.0, y, tw, ROW), "⚄", "", false, "Generate: rolls steps and variants, within the device.").clicked() {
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
    if btn(ui, st, ("clr", li), rect(tx + 2.0 * (tw + 4.0), y, tw, ROW), "✕", "", false, &format!("Clears the steps of lane {}.", LANE_NAMES[li])).clicked() {
        l.steps = [Step::default(); MAX_STEPS];
        st.step = None;
    }
    let mr = rect(tx + 3.0 * (tw + 4.0), y, tw, ROW);
    let key = ui.id().with(("lanemenu", li));
    if btn(ui, st, ("menu", li), mr, "", "⋯", st.pop == Some(key), "Lane menu: move the lane up or down (the order changes the sound), remove it.").clicked() {
        pop_toggle(st, key);
    }
    let mut items: Vec<(String, String)> = Vec::new();
    let mut acts: Vec<u8> = Vec::new();
    if li > 0 {
        items.push(("move up".into(), "plays earlier in the chain".into()));
        acts.push(0);
    }
    if li + 1 < n {
        items.push(("move down".into(), "plays later in the chain".into()));
        acts.push(1);
    }
    if n > 1 {
        items.push(("remove lane".into(), String::new()));
        acts.push(2);
    }
    if items.is_empty() {
        items.push(("only lane".into(), "add one with + lane".into()));
        acts.push(9);
    }
    let anchor = rect(mr.right() - 300.0, mr.top(), 300.0, mr.height());
    if let Some(i) = popup(ui, st, key, anchor, 300.0, &items, None, false) {
        match acts[i] {
            0 => {
                pat.lanes.swap(li, li - 1);
                st.lane = li - 1;
                st.step = None;
                return true;
            }
            1 => {
                pat.lanes.swap(li, li + 1);
                st.lane = li + 1;
                st.step = None;
                return true;
            }
            2 => {
                for j in li..MAX_LANES - 1 {
                    pat.lanes[j] = pat.lanes[j + 1];
                }
                pat.lanes[MAX_LANES - 1] = Lane::new(Device::Error);
                pat.n -= 1;
                st.lane = st.lane.min(pat.count() - 1);
                st.step = None;
                return true;
            }
            _ => {}
        }
    }
    let l = &mut pat.lanes[li];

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
    false
}

// ------------------------------------------------------------------ the device panel: what happens

fn panel(
    ui: &mut egui::Ui,
    st: &mut UiState,
    pat: &mut Pattern,
    vis: &Vis,
    look: Look,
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
        Some(si) => format!("{}·{:02} · {} {} · Step", LANE_NAMES[li], si + 1, dev.glyph(), dev.name()),
        None => format!("{} · {} {} · {}", LANE_NAMES[li], dev.glyph(), dev.name(), dev.model()),
    };
    let pr = Rect::from_min_max(Pos2::new(16.0, top), Pos2::new(1024.0, bottom));
    card(&painter, pr, &title);
    if step_i.is_some() {
        // editing one step: the whole panel says so
        painter.rect_stroke(pr.expand(2.0), 0.0, Stroke::new(3.0_f32, RED), StrokeKind::Outside);
    }
    let x0 = SEQ_X;
    let mut y = top + 28.0;
    let lx = x0 + 132.0;

    // ---- variant
    let names = dev.variants();
    let cur = match step_i {
        Some(si) => l.steps[si].var,
        None => l.var,
    };
    let vtip = if step_i.is_some() {
        "Variant of this step."
    } else {
        "Lane variant: plays in every mode, in fills and on every newly set step."
    };
    label(&painter, Pos2::new(x0, y + ROW / 2.0), Align2::LEFT_CENTER, "◆", "Variant", 21.0, BLUE);
    if ui.interact(rect(x0, y, 120.0, ROW), ui.id().with("vlab"), Sense::hover()).hovered() {
        st.tip = Some(vtip.into());
    }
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
    // what is being edited: the lane or one step
    let sx = x0 + SEQ_W - 244.0;
    if btn(ui, st, "edlane", rect(sx, y, 104.0, ROW), "", "lane", step_i.is_none(), "Edit the whole lane. Esc also comes back here.").clicked() {
        st.step = None;
    }
    let stxt = match step_i {
        Some(si) => format!("step {}·{:02}", LANE_NAMES[li], si + 1),
        None => "step –".to_string(),
    };
    btn(ui, st, "edstep", rect(sx + 108.0, y, 136.0, ROW), "", &stxt, step_i.is_some(), "Click a set step in the lane to edit it: variant, condition and locks for that step only.");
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
        label(&painter, Pos2::new(tx, y + 10.0), Align2::LEFT_CENTER, "", k.name, 21.0, BLACK);
        painter.text(
            Pos2::new(tx + tw, y + 10.0),
            Align2::RIGHT_CENTER,
            knob_label(k, v),
            mono(19.0),
            if inherited { DIM } else { RED },
        );
        let dr = rect(tx, y + 22.0, tw, TILE_H - 22.0);
        let mut c = Canvas::new(look, CW, CH);
        display::knob(&mut c, dev, var_now, i, &kv, play, st.frame as u32);
        show_canvas(ui, st, ("tile", i), &c, dr);
        if inherited {
            dashed_rect(&painter, dr.expand(2.0), DIM);
        } else {
            frame_rect(&painter, dr.expand(1.0), BLACK);
            if step_i.is_some() {
                // a lock: red corner mark, like on the step cell
                painter.rect_filled(rect(dr.left() + 3.0, dr.top() + 3.0, 5.0, 5.0), 0.0, RED);
            }
        }
        let resp = ui.interact(dr, ui.id().with(("tilei", i)), Sense::click_and_drag());
        let tip = if step_i.is_some() {
            format!("{} Drag to lock it for this step only (dashed = lane value). Right click removes the lock.", k.tip)
        } else {
            format!("{} Drag or wheel to change, double click = default.", k.tip)
        };
        if resp.hovered()
            || ui.interact(rect(tx, y, tw, 22.0), ui.id().with(("tl", i)), Sense::hover()).hovered()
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
    y += TILE_H + 22.0;

    // ---- three boxes: trigger, motion, fill. They never move or disappear.
    let bw = (SEQ_W - 24.0) / 3.0;
    let bh = BOX_H;
    let row = |k: usize| y + 18.0 + k as f32 * 36.0;
    let lane_tip = "This belongs to the whole lane. Click to go back to the lane.";
    let mut back = false;

    // trigger
    let bx = x0;
    let cx = bx + 84.0;
    let cw = bw - 94.0;
    group(&painter, rect(bx, y, bw, bh), "◷", "Trigger", false);
    small_label(&painter, bx + 12.0, row(0), "Span");
    let sp = SPANS[l.span as usize];
    let d = dragnum(ui, st, "span", rect(cx, row(0), cw, ROW), &format!("{sp} step{}", if sp == 1 { "" } else { "s" }), "Span: how many steps one trigger lasts. Longer gestures, e.g. a stop over one bar.");
    l.span = (i32::from(l.span) + d).clamp(0, SPANS.len() as i32 - 1) as u8;
    small_label(&painter, bx + 12.0, row(1), "Vary");
    if let Some(nv) = track(ui, st, "vary", rect(cx, row(1), cw, ROW), l.vary, &format!("{:.0} %", l.vary * 100.0), false, "Vary: every trigger rolls the knobs a little and sometimes the variant. Never exactly the same twice.") {
        l.vary = nv;
    }
    small_label(&painter, bx + 12.0, row(2), "When");
    let cr = rect(cx, row(2), cw, ROW);
    let ckey = ui.id().with("condpop");
    if let Some(si) = step_i {
        let c = l.steps[si].cond;
        if btn(ui, st, "cond", cr, "", &format!("{}  ▾", c.label()), false, &format!("Condition of this step: {}", c.tip())).clicked() {
            pop_toggle(st, ckey);
        }
        let items: Vec<(String, String)> = Cond::ALL.iter().map(|c| (c.label().to_string(), String::new())).collect();
        let ci = Cond::ALL.iter().position(|x| *x == c);
        if let Some(i) = popup(ui, st, ckey, cr, cw, &items, ci, true) {
            l.steps[si].cond = Cond::ALL[i];
        }
        if veil(ui, st, "vtrig", rect(bx + 4.0, row(0) - 3.0, bw - 8.0, 36.0 + ROW + 6.0), "lane-wide", lane_tip) {
            back = true;
        }
    } else {
        btn(ui, st, "cond", cr, "", "", false, "");
        veil(ui, st, "vcond", cr.expand(2.0), "per step: click a set step", "When a step fires, like on a groovebox: always, only in the fill, never in the fill, every 2nd or 4th cycle, probability. Click a set step to set it.");
    }

    // motion
    let bx = x0 + bw + 12.0;
    let cx = bx + 84.0;
    let cw = bw - 94.0;
    group(&painter, rect(bx, y, bw, bh), "~", "Motion", l.motion != Motion::Off);
    let mw = (bw - 24.0 - 3.0 * 4.0) / 4.0;
    for (i, m) in Motion::ALL.iter().enumerate() {
        if btn(ui, st, ("mot", i), rect(bx + 12.0 + i as f32 * (mw + 4.0), row(0), mw, ROW), "", m.name(), l.motion == *m, m.tip()).clicked() {
            l.motion = *m;
        }
    }
    small_label(&painter, bx + 12.0, row(1), "Length");
    let d = dragnum(ui, st, "mrate", rect(cx, row(1), 92.0, ROW), MOTION_RATES[l.motion_rate as usize], "Length of the motion loops and grains. Up = longer. With Spread up, the length every trigger rolls around.");
    l.motion_rate = (i32::from(l.motion_rate) - d).clamp(0, MOTION_RATES.len() as i32 - 1) as u8;
    {
        label(&painter, Pos2::new(cx + 100.0, row(1) + ROW / 2.0), Align2::LEFT_CENTER, "⚄", "", 26.0, BLACK);
        let dr = rect(cx + 122.0, row(1), cw - 122.0, ROW);
        let mut c = Canvas::new(look, (dr.width() / 2.0) as usize, (ROW / 2.0) as usize);
        let playing = vis.active[li].load(Ordering::Relaxed) && l.motion != Motion::Off;
        let curr = if playing { vis.m_rate[li].load(Ordering::Relaxed) as i32 } else { -1 };
        display::dice(&mut c, l.motion_rate, l.motion_dice, curr, l.motion != Motion::Off);
        show_canvas(ui, st, "dice", &c, dr);
        if l.motion == Motion::Off {
            dashed_rect(&painter, dr.expand(2.0), DIM);
        } else {
            frame_rect(&painter, dr.expand(1.0), BLACK);
        }
        let resp = ui.interact(dr, ui.id().with("dicei"), Sense::click_and_drag());
        if resp.hovered() {
            st.tip = Some(format!(
                "Spread {:.0} %: 0 = the loop length stays fixed. Turn it up and every trigger rolls a new length around {}, like a glitch repeater. Bars = probability, red = the length playing now. Drag, wheel, double click = fixed.",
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
    small_label(&painter, bx + 12.0, row(2), "Amount");
    let mt = match l.motion {
        Motion::Repeat => "Amount: how fast the repeats fade.",
        Motion::Roll => "Amount: how much the roll swells or fades.",
        Motion::Stretch => "Amount: how fast the stretch crawls on.",
        Motion::Off => "Amount: works once a motion is on.",
    };
    if let Some(nv) = track(ui, st, "mamt", rect(cx, row(2), cw, ROW), l.motion_amt, &format!("{:.0} %", l.motion_amt * 100.0), l.motion == Motion::Off, mt) {
        l.motion_amt = nv;
    }
    if step_i.is_some() && veil(ui, st, "vmot", rect(bx + 4.0, y + 12.0, bw - 8.0, bh - 16.0), "lane-wide", lane_tip) {
        back = true;
    }

    // fill
    let bx = x0 + 2.0 * (bw + 12.0);
    let cx = bx + 84.0;
    let cw = bw - 94.0;
    let ftitle = if l.fill_on { "Fill · mode fill" } else { "Fill" };
    group(&painter, rect(bx, y, bw, bh), "▸", ftitle, l.fill_on);
    small_label(&painter, bx + 12.0, row(0), "Every");
    let bars = f64::from(l.len) * l.rate.beats() / 4.0;
    let ev = FILL_EVERY[l.fill_every as usize];
    let d = dragnum(ui, st, "fevery", rect(cx, row(0), 74.0, ROW), &format!("x{ev}"), &format!("A fill every x cycles. One cycle of this lane = {:.2} bars, x4 at 16 steps = every 4 bars.", bars));
    l.fill_every = (i32::from(l.fill_every) + d).clamp(0, FILL_EVERY.len() as i32 - 1) as u8;
    let fl = FILL_LEN[l.fill_len as usize];
    let d = dragnum(ui, st, "flen", rect(cx + 80.0, row(0), cw - 80.0, ROW), &format!("last {fl}"), "How many steps at the end are the fill.");
    l.fill_len = (i32::from(l.fill_len) + d).clamp(0, FILL_LEN.len() as i32 - 1) as u8;
    small_label(&painter, bx + 12.0, row(1), "Wild");
    if let Some(nv) = track(ui, st, "famt", rect(cx, row(1), cw, ROW), l.fill_amt, &format!("{:.0} %", l.fill_amt * 100.0), false, "Wild: how far the fill leaves the pattern. Rises towards the end: shorter loops, more damage, other variants.") {
        l.fill_amt = nv;
    }
    {
        let fr = rect(bx + 12.0, row(2), bw - 24.0, ROW);
        let mut c = Canvas::new(look, (fr.width() / 2.0) as usize, (ROW / 2.0) as usize);
        let cyc = if l.on { i64::from(vis.cycles[li].load(Ordering::Relaxed)) } else { -1 };
        display::fill(&mut c, l, cyc, vis.steps[li].load(Ordering::Relaxed));
        show_canvas(ui, st, "filltl", &c, fr);
        frame_rect(&painter, fr.expand(1.0), BLACK);
        if ui.interact(fr, ui.id().with("filltlh"), Sense::hover()).hovered() {
            st.tip = Some(if l.fill_on {
                "Fill timeline: every block is one lane cycle, red = the fill at its end. In mode fill the hollow blocks stay dry.".into()
            } else {
                "Fill timeline: every block is one lane cycle, red = the fill at its end. Plays in mode fill, and steps with the condition fill / !fill follow it in every mode.".into()
            });
        }
    }
    if step_i.is_some() && veil(ui, st, "vfill", rect(bx + 4.0, y + 12.0, bw - 8.0, bh - 16.0), "lane-wide", lane_tip) {
        back = true;
    }
    if back {
        st.step = None;
    }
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
        st.block_next = Some(mr.expand(8.0));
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
