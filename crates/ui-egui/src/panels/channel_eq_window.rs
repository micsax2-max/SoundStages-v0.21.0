//! Logic-style 7-band Channel EQ window (`eq_7band`).
//!
//! Each frequency band lights up in its own color while hovered or edited, then settles back
//! to a unified steel-blue curve once the edit is complete.

use crate::SoundApp;
use crate::theme::{bold, mono};
use egui::{Align2, Color32, CornerRadius, Id, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_dsp::biquad::{Coeffs, FilterType};
use soundcraft_model::{Insert, TrackId};

pub const EQ7: &str = "eq_7band";

const BG_OUTER: Color32 = Color32::from_rgb(28, 30, 34);
const GRAPH_BG: Color32 = Color32::from_rgb(13, 22, 33);
const GRID_LINE: Color32 = Color32::from_rgb(27, 42, 60);
const GRID_ZERO: Color32 = Color32::from_rgb(70, 96, 126);
const EQ_BLUE_FILL: Color32 = Color32::from_rgba_premultiplied(54, 84, 120, 155);
const EQ_BLUE_STROKE: Color32 = Color32::from_rgb(132, 178, 232);
const TEXT_DIM: Color32 = Color32::from_rgb(122, 138, 156);
const TEXT_VAL: Color32 = Color32::from_rgb(194, 206, 220);

const BAND_COLORS: [Color32; 7] = [
    Color32::from_rgb(232, 84, 84),   // 0: HPF (Coral Red)
    Color32::from_rgb(240, 148, 56),  // 1: Low Shelf (Orange)
    Color32::from_rgb(236, 204, 66),  // 2: Low-Mid Peak (Gold)
    Color32::from_rgb(78, 208, 120),  // 3: Mid Peak (Green)
    Color32::from_rgb(66, 202, 218),  // 4: High-Mid Peak (Cyan)
    Color32::from_rgb(86, 154, 242),  // 5: High Shelf (Sky Blue)
    Color32::from_rgb(168, 118, 238), // 6: LPF (Violet)
];

const SLOPES: &[&str] = &["6 dB/Oct", "12 dB/Oct", "18 dB/Oct", "24 dB/Oct"];

#[derive(Debug, Clone, Copy)]
struct BandMeta {
    freq_id: &'static str,
    freq_min: f32,
    freq_max: f32,
    freq_def: f32,
    gain_or_slope_id: &'static str,
    q_or_on_id: &'static str,
    q_min: f32,
    q_max: f32,
    q_def: f32,
    kind: BandKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BandKind {
    Hpf,
    LowShelf,
    Peak,
    HighShelf,
    Lpf,
}

const BANDS: [BandMeta; 7] = [
    BandMeta {
        freq_id: "hpf_freq",
        freq_min: 10.0,
        freq_max: 2000.0,
        freq_def: 80.0,
        gain_or_slope_id: "hpf_slope",
        q_or_on_id: "hpf_on",
        q_min: 0.71,
        q_max: 0.71,
        q_def: 0.71,
        kind: BandKind::Hpf,
    },
    BandMeta {
        freq_id: "low_shelf_freq",
        freq_min: 20.0,
        freq_max: 1000.0,
        freq_def: 100.0,
        gain_or_slope_id: "low_shelf_gain",
        q_or_on_id: "low_shelf_q",
        q_min: 0.3,
        q_max: 2.0,
        q_def: 0.707,
        kind: BandKind::LowShelf,
    },
    BandMeta {
        freq_id: "low_mid_freq",
        freq_min: 20.0,
        freq_max: 2000.0,
        freq_def: 250.0,
        gain_or_slope_id: "low_mid_gain",
        q_or_on_id: "low_mid_q",
        q_min: 0.1,
        q_max: 10.0,
        q_def: 1.0,
        kind: BandKind::Peak,
    },
    BandMeta {
        freq_id: "mid_freq",
        freq_min: 100.0,
        freq_max: 8000.0,
        freq_def: 1000.0,
        gain_or_slope_id: "mid_gain",
        q_or_on_id: "mid_q",
        q_min: 0.1,
        q_max: 10.0,
        q_def: 1.0,
        kind: BandKind::Peak,
    },
    BandMeta {
        freq_id: "high_mid_freq",
        freq_min: 500.0,
        freq_max: 20000.0,
        freq_def: 4000.0,
        gain_or_slope_id: "high_mid_gain",
        q_or_on_id: "high_mid_q",
        q_min: 0.1,
        q_max: 10.0,
        q_def: 1.0,
        kind: BandKind::Peak,
    },
    BandMeta {
        freq_id: "high_shelf_freq",
        freq_min: 1000.0,
        freq_max: 20000.0,
        freq_def: 8000.0,
        gain_or_slope_id: "high_shelf_gain",
        q_or_on_id: "high_shelf_q",
        q_min: 0.3,
        q_max: 2.0,
        q_def: 0.707,
        kind: BandKind::HighShelf,
    },
    BandMeta {
        freq_id: "lpf_freq",
        freq_min: 1000.0,
        freq_max: 20000.0,
        freq_def: 18000.0,
        gain_or_slope_id: "lpf_slope",
        q_or_on_id: "lpf_on",
        q_min: 0.71,
        q_max: 0.71,
        q_def: 0.71,
        kind: BandKind::Lpf,
    },
];

#[derive(Debug, Clone, Default)]
struct EqUiState {
    dragging_band: Option<usize>,
    hovered_band: Option<usize>,
    q_couple: bool,
}

fn load_state(ctx: &egui::Context, tid: TrackId, slot: usize) -> EqUiState {
    ctx.data(|d| d.get_temp::<EqUiState>(Id::unique(("eq7_ui", tid.0, slot)))).unwrap_or_default()
}

fn save_state(ctx: &egui::Context, tid: TrackId, slot: usize, st: EqUiState) {
    ctx.data_mut(|d| d.insert_temp(Id::unique(("eq7_ui", tid.0, slot)), st));
}

fn pv(ins: &Insert, id: &str, def: f32) -> f32 {
    ins.params.get(id).copied().unwrap_or(def)
}

fn set_p(app: &mut SoundApp, tid: TrackId, slot: usize, id: &str, value: f32) {
    let _ = app.engine.execute_merged(
        "mix.insert_param",
        &json!({"track": tid.0, "slot": slot, "param": id, "value": value}),
        &format!("param:{}:{slot}:{id}", tid.0),
    );
}

fn pass_coeffs(slope: usize, high: bool, freq: f32, sr: f32) -> [Coeffs; 2] {
    let (k1, k2) = if high { (FilterType::HighPass1, FilterType::HighPass) } else { (FilterType::LowPass1, FilterType::LowPass) };
    match slope {
        0 => [Coeffs::design(k1, freq, 0.707, 0.0, sr), Coeffs::IDENTITY],
        2 => [Coeffs::design(k1, freq, 0.707, 0.0, sr), Coeffs::design(k2, freq, 1.0, 0.0, sr)],
        3 => [Coeffs::design(k2, freq, 0.5411961, 0.0, sr), Coeffs::design(k2, freq, 1.306563, 0.0, sr)],
        _ => [Coeffs::design(k2, freq, std::f32::consts::FRAC_1_SQRT_2, 0.0, sr), Coeffs::IDENTITY],
    }
}

fn band_db_at(ins: &Insert, bi: usize, freq: f32, sr: f32) -> f32 {
    let m = BANDS[bi];
    let f = pv(ins, m.freq_id, m.freq_def);
    match m.kind {
        BandKind::Hpf => {
            if pv(ins, m.q_or_on_id, 0.0) < 0.5 {
                return 0.0;
            }
            let [a, b] = pass_coeffs(pv(ins, m.gain_or_slope_id, 1.0).round() as usize, true, f, sr);
            a.magnitude_db(freq, sr) + b.magnitude_db(freq, sr)
        }
        BandKind::Lpf => {
            if pv(ins, m.q_or_on_id, 0.0) < 0.5 {
                return 0.0;
            }
            let [a, b] = pass_coeffs(pv(ins, m.gain_or_slope_id, 1.0).round() as usize, false, f, sr);
            a.magnitude_db(freq, sr) + b.magnitude_db(freq, sr)
        }
        BandKind::LowShelf => {
            let g = pv(ins, m.gain_or_slope_id, 0.0);
            if g.abs() < 1e-4 {
                return 0.0;
            }
            Coeffs::design(FilterType::LowShelf, f, pv(ins, m.q_or_on_id, m.q_def), g, sr).magnitude_db(freq, sr)
        }
        BandKind::Peak => {
            let g = pv(ins, m.gain_or_slope_id, 0.0);
            if g.abs() < 1e-4 {
                return 0.0;
            }
            Coeffs::design(FilterType::Peak, f, pv(ins, m.q_or_on_id, m.q_def), g, sr).magnitude_db(freq, sr)
        }
        BandKind::HighShelf => {
            let g = pv(ins, m.gain_or_slope_id, 0.0);
            if g.abs() < 1e-4 {
                return 0.0;
            }
            Coeffs::design(FilterType::HighShelf, f, pv(ins, m.q_or_on_id, m.q_def), g, sr).magnitude_db(freq, sr)
        }
    }
}

fn total_db_at(ins: &Insert, freq: f32, sr: f32) -> f32 {
    (0..7).map(|i| band_db_at(ins, i, freq, sr)).sum()
}

fn x_of_freq(r: Rect, f: f32) -> f32 {
    let lo = 20.0f32.ln();
    let hi = 20_000.0f32.ln();
    let t = ((f.clamp(20.0, 20_000.0).ln() - lo) / (hi - lo)).clamp(0.0, 1.0);
    r.min.x + t * r.width()
}

fn freq_of_x(r: Rect, x: f32) -> f32 {
    let lo = 20.0f32.ln();
    let hi = 20_000.0f32.ln();
    let t = ((x - r.min.x) / r.width().max(1.0)).clamp(0.0, 1.0);
    (lo + t * (hi - lo)).exp()
}

fn y_of_db(r: Rect, db: f32) -> f32 {
    let t = (1.0 - (db.clamp(-18.0, 18.0) + 18.0) / 36.0).clamp(0.0, 1.0);
    r.min.y + t * r.height()
}

fn db_of_y(r: Rect, y: f32) -> f32 {
    let t = ((y - r.min.y) / r.height().max(1.0)).clamp(0.0, 1.0);
    (1.0 - t) * 36.0 - 18.0
}

fn fmt_freq(f: f32) -> String {
    if f >= 100.0 { format!("{f:.0} Hz") } else { format!("{f:.1} Hz") }
}

const GRAPH_W: f32 = 644.0;
const GAIN_W: f32 = 46.0;

/// Renders the Logic-style Channel EQ interface for `eq_7band`.
pub fn show(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    let mut st = load_state(ui.ctx(), tid, slot);
    let mut next_hover: Option<usize> = None;

    egui::Frame::new().fill(BG_OUTER).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
        ui.set_max_width(GRAPH_W + GAIN_W + 12.0);
        // 1. Top Filter-Shape Icon Row
        top_band_icons(app, ui, tid, slot, ins, &st, &mut next_hover);
        ui.add_space(4.0);

        // 2. Main Navy EQ Graph + Right-Side Master Output Gain Slider
        ui.horizontal_top(|ui| {
            eq_graph(app, ui, GraphCtx { tid, slot, w: GRAPH_W, h: 224.0 }, ins, &mut st, &mut next_hover);
            ui.add_space(6.0);
            master_gain_slider(app, ui, tid, slot, ins, 224.0);
        });
        ui.add_space(6.0);

        // 3. Bottom 7-Column Numeric Parameter Strip (matching Logic Channel EQ)
        band_columns(app, ui, tid, slot, ins, &st, &mut next_hover);
        ui.add_space(6.0);

        // 4. Bottom Utility Bar (Q-Couple, Flat, Presets)
        bottom_bar(app, ui, tid, slot, &mut st);
    });

    st.hovered_band = next_hover;
    save_state(ui.ctx(), tid, slot, st);
}

fn top_band_icons(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert, st: &EqUiState, next_hover: &mut Option<usize>) {
    let active_band = st.dragging_band.or(st.hovered_band);
    let cell_w = GRAPH_W / 7.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (bi, m) in BANDS.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(vec2(cell_w, 24.0), Sense::click());
            if resp.hovered() {
                *next_hover = Some(bi);
            }
            let enabled = match m.kind {
                BandKind::Hpf | BandKind::Lpf => pv(ins, m.q_or_on_id, 0.0) >= 0.5,
                _ => pv(ins, m.gain_or_slope_id, 0.0).abs() > 0.05,
            };
            let is_active = active_band == Some(bi);
            let col = if is_active {
                BAND_COLORS[bi]
            } else if enabled {
                EQ_BLUE_STROKE
            } else {
                TEXT_DIM
            };
            let p = ui.painter_at(r);
            draw_filter_icon(&p, r.center(), m.kind, col);

            if resp.clicked() {
                match m.kind {
                    BandKind::Hpf | BandKind::Lpf => {
                        let cur = pv(ins, m.q_or_on_id, 0.0) >= 0.5;
                        set_p(app, tid, slot, m.q_or_on_id, if cur { 0.0 } else { 1.0 });
                    }
                    _ => {
                        if resp.double_clicked() {
                            set_p(app, tid, slot, m.gain_or_slope_id, 0.0);
                        }
                    }
                }
            }
        }
    });
}

fn draw_filter_icon(p: &egui::Painter, c: Pos2, kind: BandKind, col: Color32) {
    let s = Stroke::new(1.4, col);
    let pts: Vec<Pos2> = match kind {
        BandKind::Hpf => vec![pos2(c.x - 10.0, c.y + 6.0), pos2(c.x - 2.0, c.y - 5.0), pos2(c.x + 10.0, c.y - 5.0)],
        BandKind::LowShelf => {
            vec![pos2(c.x - 10.0, c.y + 5.0), pos2(c.x - 2.0, c.y + 5.0), pos2(c.x + 3.0, c.y - 4.0), pos2(c.x + 10.0, c.y - 4.0)]
        }
        BandKind::Peak => vec![
            pos2(c.x - 11.0, c.y + 1.0),
            pos2(c.x - 5.0, c.y + 1.0),
            pos2(c.x, c.y - 6.0),
            pos2(c.x + 5.0, c.y + 1.0),
            pos2(c.x + 11.0, c.y + 1.0),
        ],
        BandKind::HighShelf => {
            vec![pos2(c.x - 10.0, c.y - 4.0), pos2(c.x - 3.0, c.y - 4.0), pos2(c.x + 2.0, c.y + 5.0), pos2(c.x + 10.0, c.y + 5.0)]
        }
        BandKind::Lpf => vec![pos2(c.x - 10.0, c.y - 5.0), pos2(c.x + 2.0, c.y - 5.0), pos2(c.x + 10.0, c.y + 6.0)],
    };
    p.add(Shape::line(pts, s));
}

struct GraphCtx {
    tid: TrackId,
    slot: usize,
    w: f32,
    h: f32,
}

fn eq_graph(app: &mut SoundApp, ui: &mut Ui, g: GraphCtx, ins: &Insert, st: &mut EqUiState, next_hover: &mut Option<usize>) {
    let GraphCtx { tid, slot, w, h } = g;
    let sr = app.engine.session().sample_rate.hz() as f32;
    let (outer, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
    let r = Rect::from_min_max(pos2(outer.min.x + 26.0, outer.min.y + 8.0), pos2(outer.max.x - 26.0, outer.max.y - 8.0));
    let p = ui.painter_at(outer);
    p.rect_filled(outer, 3.0, GRAPH_BG);

    // Gridlines: dB horizontal + log frequency vertical
    for &db in &[-15.0f32, -10.0, -5.0, 0.0, 5.0, 10.0, 15.0] {
        let y = y_of_db(r, db);
        let stroke = if db == 0.0 { Stroke::new(1.0, GRID_ZERO) } else { Stroke::new(0.8, GRID_LINE) };
        p.line_segment([pos2(r.min.x, y), pos2(r.max.x, y)], stroke);
        p.text(pos2(outer.max.x - 4.0, y), Align2::RIGHT_CENTER, format!("{:.0}", db.abs()), mono(8.5), TEXT_DIM);
    }
    let zero_y = y_of_db(r, 0.0);
    for &(f, lbl) in &[
        (20.0f32, "20"),
        (30.0, "30"),
        (40.0, "40"),
        (50.0, "50"),
        (60.0, "60"),
        (80.0, "80"),
        (100.0, "100"),
        (200.0, "200"),
        (300.0, "300"),
        (400.0, "400"),
        (500.0, "500"),
        (800.0, "800"),
        (1000.0, "1k"),
        (2000.0, "2k"),
        (3000.0, "3k"),
        (4000.0, "4k"),
        (6000.0, "6k"),
        (8000.0, "8k"),
        (10000.0, "10k"),
        (20000.0, "20k"),
    ] {
        let x = x_of_freq(r, f);
        p.line_segment([pos2(x, r.min.y), pos2(x, r.max.y)], Stroke::new(0.8, GRID_LINE));
        p.text(pos2(x, zero_y + 9.0), Align2::CENTER_CENTER, lbl, mono(8.5), TEXT_DIM);
    }

    // 1. Composite All-Blue Channel EQ curve (always visible; settles to pure blue after edits!)
    let cols = (r.width() as usize).clamp(120, 420);
    let mut curve_pts = Vec::with_capacity(cols + 1);
    for i in 0..=cols {
        let x = r.min.x + r.width() * (i as f32 / cols as f32);
        let f = freq_of_x(r, x);
        let db = total_db_at(ins, f, sr);
        curve_pts.push(pos2(x, y_of_db(r, db)));
    }
    draw_filled_curve(&p, &curve_pts, zero_y, EQ_BLUE_FILL, EQ_BLUE_STROKE, 1.8);

    // Band node screen positions
    let mut nodes = [Pos2::ZERO; 7];
    for (bi, m) in BANDS.iter().enumerate() {
        let f = pv(ins, m.freq_id, m.freq_def);
        let db = match m.kind {
            BandKind::Hpf | BandKind::Lpf => 0.0,
            _ => pv(ins, m.gain_or_slope_id, 0.0),
        };
        nodes[bi] = pos2(x_of_freq(r, f), y_of_db(r, db));
    }

    // Detect hover near any band node or frequency column
    if let Some(hpos) = resp.hover_pos() {
        let nearest = nodes.iter().enumerate().map(|(i, n)| (i, n.distance(hpos))).min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((bi, dist)) = nearest
            && dist <= 28.0
        {
            *next_hover = Some(bi);
        }
    }

    // 2. Color-coded active band highlight ONLY while hovering or dragging a band!
    let active = st.dragging_band.or(*next_hover).or(st.hovered_band);
    if let Some(bi) = active {
        let c = BAND_COLORS[bi];
        let mut band_pts = Vec::with_capacity(cols + 1);
        for i in 0..=cols {
            let x = r.min.x + r.width() * (i as f32 / cols as f32);
            let f = freq_of_x(r, x);
            let db = band_db_at(ins, bi, f, sr);
            band_pts.push(pos2(x, y_of_db(r, db)));
        }
        let fill = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 88);
        draw_filled_curve(&p, &band_pts, zero_y, fill, c, 2.0);
        // Vertical dashed-feel guide & glowing colored handle
        let np = nodes[bi];
        p.line_segment([pos2(np.x, r.min.y), pos2(np.x, r.max.y)], Stroke::new(1.0, c.gamma_multiply(0.45)));
        p.circle_filled(np, 6.0, c);
        p.circle_stroke(np, 6.0, Stroke::new(1.5, Color32::WHITE));
    }

    // Subtle tiny dots for edited bands (only when hovering graph)
    if resp.hovered() || st.dragging_band.is_some() {
        for (bi, &np) in nodes.iter().enumerate() {
            if active == Some(bi) {
                continue;
            }
            p.circle_filled(np, 3.2, BAND_COLORS[bi].gamma_multiply(0.75));
        }
    }

    p.rect_stroke(outer, 3.0, Stroke::new(1.0, Color32::from_rgb(44, 52, 64)), StrokeKind::Inside);

    // Interactive dragging on the EQ graph
    if resp.drag_started()
        && let Some(pos) = ui.input(|i| i.pointer.press_origin()).or_else(|| resp.interact_pointer_pos())
        && let Some((bi, _)) = nodes.iter().enumerate().min_by(|a, b| a.1.distance(pos).total_cmp(&b.1.distance(pos)))
    {
        st.dragging_band = Some(bi);
        if matches!(BANDS[bi].kind, BandKind::Hpf | BandKind::Lpf) {
            set_p(app, tid, slot, BANDS[bi].q_or_on_id, 1.0);
        }
    }
    if resp.dragged()
        && let Some(pos) = resp.interact_pointer_pos()
        && let Some(bi) = st.dragging_band
    {
        let m = BANDS[bi];
        let freq = freq_of_x(r, pos.x).clamp(m.freq_min, m.freq_max);
        set_p(app, tid, slot, m.freq_id, freq);
        if !matches!(m.kind, BandKind::Hpf | BandKind::Lpf) {
            let db = db_of_y(r, pos.y).clamp(-18.0, 18.0);
            set_p(app, tid, slot, m.gain_or_slope_id, db);
            if st.q_couple && m.kind == BandKind::Peak {
                let coupled_q = (0.7 + db.abs() * 0.14).clamp(m.q_min, m.q_max);
                set_p(app, tid, slot, m.q_or_on_id, coupled_q);
            }
        }
    }
    if resp.drag_stopped() {
        st.dragging_band = None;
    }
    if resp.double_clicked()
        && let Some(bi) = *next_hover
    {
        let m = BANDS[bi];
        match m.kind {
            BandKind::Hpf | BandKind::Lpf => set_p(app, tid, slot, m.q_or_on_id, 0.0),
            _ => set_p(app, tid, slot, m.gain_or_slope_id, 0.0),
        }
    }
    // Mouse wheel over a band adjusts Q
    if let Some(bi) = active
        && resp.hovered()
    {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.5 && !matches!(BANDS[bi].kind, BandKind::Hpf | BandKind::Lpf) {
            let m = BANDS[bi];
            let cur = pv(ins, m.q_or_on_id, m.q_def);
            let next = (cur * if scroll > 0.0 { 1.08 } else { 0.92 }).clamp(m.q_min, m.q_max);
            set_p(app, tid, slot, m.q_or_on_id, next);
        }
    }
}

fn draw_filled_curve(p: &egui::Painter, pts: &[Pos2], zero_y: f32, fill: Color32, stroke_col: Color32, width: f32) {
    for win in pts.windows(2) {
        let (a, b) = (win[0], win[1]);
        let quad = vec![pos2(a.x, zero_y), a, b, pos2(b.x, zero_y)];
        p.add(Shape::convex_polygon(quad, fill, Stroke::NONE));
    }
    p.add(Shape::line(pts.to_vec(), Stroke::new(width, stroke_col)));
}

fn master_gain_slider(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert, h: f32) {
    let gain = pv(ins, "output_gain", 0.0);
    ui.vertical(|ui| {
        ui.set_width(GAIN_W);
        let (r, resp) = ui.allocate_exact_size(vec2(38.0, h), Sense::click_and_drag());
        let track_top = r.min.y + 14.0;
        let track_bot = r.max.y - 14.0;
        let cx = r.center().x;
        let p = ui.painter_at(r);
        p.rect_filled(r, 3.0, Color32::from_rgb(18, 25, 34));
        p.line_segment([pos2(cx, track_top), pos2(cx, track_bot)], Stroke::new(2.0, Color32::from_rgb(48, 62, 80)));

        let norm = ((gain + 18.0) / 36.0).clamp(0.0, 1.0);
        let ty = track_bot - norm * (track_bot - track_top);
        let mid_y = 0.5 * (track_top + track_bot);
        p.line_segment([pos2(cx, mid_y), pos2(cx, ty)], Stroke::new(2.5, EQ_BLUE_STROKE));
        p.circle_filled(pos2(cx, ty), 7.0, Color32::from_rgb(24, 34, 48));
        p.circle_stroke(pos2(cx, ty), 7.0, Stroke::new(1.8, EQ_BLUE_STROKE));

        if resp.double_clicked() {
            set_p(app, tid, slot, "output_gain", 0.0);
        } else if (resp.dragged() || resp.clicked())
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let t = ((track_bot - pos.y) / (track_bot - track_top).max(1.0)).clamp(0.0, 1.0);
            set_p(app, tid, slot, "output_gain", t * 36.0 - 18.0);
        }
    });
}

fn band_columns(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert, st: &EqUiState, next_hover: &mut Option<usize>) {
    let active_band = st.dragging_band.or(st.hovered_band);
    let col_w = GRAPH_W / 7.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (bi, m) in BANDS.iter().enumerate() {
            let is_active = active_band == Some(bi);
            let accent = if is_active { BAND_COLORS[bi] } else { TEXT_VAL };
            let col_resp = ui
                .vertical(|ui| {
                    ui.set_width(col_w);
                    ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                        let mut f = pv(ins, m.freq_id, m.freq_def);
                        let spd = (f * 0.015).max(0.5);
                        let rf = ui
                            .add(egui::DragValue::new(&mut f).range(m.freq_min..=m.freq_max).speed(spd).custom_formatter(|x, _| fmt_freq(x as f32)));
                        if rf.hovered() || rf.dragged() {
                            *next_hover = Some(bi);
                        }
                        if rf.changed() {
                            set_p(app, tid, slot, m.freq_id, f);
                        }

                        match m.kind {
                            BandKind::Hpf | BandKind::Lpf => {
                                let slope = (pv(ins, m.gain_or_slope_id, 1.0).round() as usize).min(3);
                                let rb = ui.add(egui::Button::new(RichText::new(SLOPES[slope]).font(mono(10.0)).color(accent)).frame(false));
                                if rb.hovered() {
                                    *next_hover = Some(bi);
                                }
                                if rb.clicked() {
                                    set_p(app, tid, slot, m.gain_or_slope_id, ((slope + 1) % 4) as f32);
                                }
                                ui.label(RichText::new("0.71").font(mono(10.0)).color(TEXT_DIM));
                            }
                            _ => {
                                let mut g = pv(ins, m.gain_or_slope_id, 0.0);
                                let rg = ui
                                    .add(egui::DragValue::new(&mut g).range(-24.0..=24.0).speed(0.1).custom_formatter(|x, _| format!("{x:+.1} dB")));
                                if rg.hovered() || rg.dragged() {
                                    *next_hover = Some(bi);
                                }
                                if rg.changed() {
                                    set_p(app, tid, slot, m.gain_or_slope_id, g);
                                }

                                let mut q = pv(ins, m.q_or_on_id, m.q_def);
                                let rq = ui.add(egui::DragValue::new(&mut q).range(m.q_min..=m.q_max).speed(0.02).fixed_decimals(2));
                                if rq.hovered() || rq.dragged() {
                                    *next_hover = Some(bi);
                                }
                                if rq.changed() {
                                    set_p(app, tid, slot, m.q_or_on_id, q);
                                }
                            }
                        }
                    });
                })
                .response;
            if col_resp.hovered() {
                *next_hover = Some(bi);
            }
        }
        // Rightmost Master Gain readout
        ui.vertical(|ui| {
            ui.set_width(GAIN_W);
            ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                ui.label(RichText::new("Gain").size(10.5).color(TEXT_DIM));
                let g = pv(ins, "output_gain", 0.0);
                ui.label(RichText::new(format!("{g:+.1} dB")).font(mono(10.0)).color(TEXT_VAL));
            });
        });
    });
}

fn bottom_bar(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, st: &mut EqUiState) {
    ui.horizontal(|ui| {
        let qc_fill = if st.q_couple { Color32::from_rgb(56, 108, 174) } else { Color32::from_rgb(42, 48, 56) };
        if ui.add(egui::Button::new(RichText::new("Q-Couple").size(11.0).color(Color32::WHITE)).fill(qc_fill)).clicked() {
            st.q_couple = !st.q_couple;
        }
        if ui.button("Flat").clicked() {
            apply_eq_preset(app, tid, slot, "Flat");
        }
        ui.menu_button("Presets", |ui| {
            for name in ["Flat", "Vocal Presence", "Warm Acoustic", "Punchy Kick", "Air & Sheen", "Telephone"] {
                if ui.button(name).clicked() {
                    apply_eq_preset(app, tid, slot, name);
                    ui.close();
                }
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new("Channel EQ").font(bold(12.0)).color(Color32::from_rgb(214, 222, 232)));
        });
    });
}

fn apply_eq_preset(app: &mut SoundApp, tid: TrackId, slot: usize, name: &str) {
    let pairs: &[(&str, f32)] = match name {
        "Vocal Presence" => &[
            ("hpf_on", 1.0),
            ("hpf_freq", 90.0),
            ("low_shelf_gain", -1.5),
            ("low_mid_freq", 280.0),
            ("low_mid_gain", -2.5),
            ("mid_freq", 2800.0),
            ("mid_gain", 3.5),
            ("high_mid_freq", 6500.0),
            ("high_mid_gain", 2.0),
            ("high_shelf_freq", 10000.0),
            ("high_shelf_gain", 2.5),
            ("lpf_on", 0.0),
        ],
        "Warm Acoustic" => &[
            ("hpf_on", 1.0),
            ("hpf_freq", 65.0),
            ("low_shelf_freq", 110.0),
            ("low_shelf_gain", 2.5),
            ("low_mid_freq", 320.0),
            ("low_mid_gain", -2.0),
            ("mid_freq", 1800.0),
            ("mid_gain", 1.5),
            ("high_mid_freq", 4500.0),
            ("high_mid_gain", 2.5),
            ("high_shelf_gain", 1.5),
            ("lpf_on", 0.0),
        ],
        "Punchy Kick" => &[
            ("hpf_on", 1.0),
            ("hpf_freq", 32.0),
            ("low_shelf_freq", 70.0),
            ("low_shelf_gain", 4.5),
            ("low_mid_freq", 240.0),
            ("low_mid_gain", -5.0),
            ("mid_freq", 1000.0),
            ("mid_gain", 0.0),
            ("high_mid_freq", 3400.0),
            ("high_mid_gain", 4.0),
            ("high_shelf_gain", 0.0),
            ("lpf_on", 0.0),
        ],
        "Air & Sheen" => &[
            ("hpf_on", 0.0),
            ("low_shelf_gain", 0.0),
            ("low_mid_gain", 0.0),
            ("mid_gain", 0.0),
            ("high_mid_freq", 5500.0),
            ("high_mid_gain", 2.0),
            ("high_shelf_freq", 11000.0),
            ("high_shelf_gain", 5.0),
            ("lpf_on", 0.0),
        ],
        "Telephone" => &[
            ("hpf_on", 1.0),
            ("hpf_freq", 450.0),
            ("hpf_slope", 3.0),
            ("low_shelf_gain", 0.0),
            ("low_mid_gain", 0.0),
            ("mid_freq", 1500.0),
            ("mid_gain", 5.0),
            ("high_mid_gain", 0.0),
            ("high_shelf_gain", 0.0),
            ("lpf_on", 1.0),
            ("lpf_freq", 3200.0),
            ("lpf_slope", 3.0),
        ],
        _ => &[
            ("hpf_on", 0.0),
            ("hpf_freq", 80.0),
            ("low_shelf_freq", 100.0),
            ("low_shelf_gain", 0.0),
            ("low_shelf_q", 0.707),
            ("low_mid_freq", 250.0),
            ("low_mid_gain", 0.0),
            ("low_mid_q", 1.0),
            ("mid_freq", 1000.0),
            ("mid_gain", 0.0),
            ("mid_q", 1.0),
            ("high_mid_freq", 4000.0),
            ("high_mid_gain", 0.0),
            ("high_mid_q", 1.0),
            ("high_shelf_freq", 8000.0),
            ("high_shelf_gain", 0.0),
            ("high_shelf_q", 0.707),
            ("lpf_on", 0.0),
            ("lpf_freq", 18000.0),
            ("output_gain", 0.0),
        ],
    };
    for &(id, val) in pairs {
        set_p(app, tid, slot, id, val);
    }
}
