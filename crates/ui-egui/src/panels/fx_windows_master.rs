//! Logic-style custom UIs for `Compressor`, `Multipressor`, and `Pitch Correction`.

use crate::SoundApp;
use crate::theme::{bold, mono};
use egui::{Align2, Color32, CornerRadius, Id, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_dsp::plugins::logic_fx_master::{PC_ROOTS, PC_SCALES, scale_bitmask};
use soundcraft_model::{Insert, TrackId};

pub const COMPRESSOR: &str = "compressor";
pub const MULTIPRESSOR: &str = "multipressor";
pub const PITCH_CORRECTION: &str = "pitch_correction";

const FOOTER_BG: Color32 = Color32::from_rgb(24, 26, 30);
const COMP_BG: Color32 = Color32::from_rgb(28, 44, 64);
const VU_FACE: Color32 = Color32::from_rgb(162, 166, 170);
const SILVER_CAP: Color32 = Color32::from_rgb(176, 180, 186);
const SILVER_RIM: Color32 = Color32::from_rgb(92, 98, 108);
const STEEL_BG: Color32 = Color32::from_rgb(56, 70, 86);
const STEEL_WELL: Color32 = Color32::from_rgb(32, 42, 54);
const PC_BG: Color32 = Color32::from_rgb(22, 30, 40);
const PC_CYAN: Color32 = Color32::from_rgb(42, 186, 228);
const PC_OFF: Color32 = Color32::from_rgb(40, 50, 62);
const TEXT_MUTED: Color32 = Color32::from_rgb(154, 172, 190);
const MINT: Color32 = Color32::from_rgb(142, 240, 156);
const RED_LED: Color32 = Color32::from_rgb(228, 66, 56);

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

fn footer_bar(ui: &mut Ui, width: f32, title: &str) {
    let (fr, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    let fp = ui.painter_at(fr);
    fp.rect_filled(fr, 0.0, FOOTER_BG);
    fp.text(fr.center(), Align2::CENTER_CENTER, title, bold(13.5), Color32::from_rgb(232, 236, 242));
}

struct KnobSpec<'a> {
    title: &'a str,
    val_text: String,
    val: f32,
    range: std::ops::RangeInclusive<f32>,
    default: f32,
    log: bool,
    size: f32,
    metallic: bool,
    accent: Color32,
}

fn ui_knob(ui: &mut Ui, k: KnobSpec<'_>) -> Option<f32> {
    let (min, max) = (*k.range.start(), *k.range.end());
    let mut out = None;
    ui.vertical(|ui| {
        ui.set_width((k.size + 26.0).max(74.0));
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.label(RichText::new(k.title).size(9.5).color(TEXT_MUTED));
            let (rect, resp) = ui.allocate_exact_size(vec2(k.size, k.size), Sense::click_and_drag());
            let mut val = k.val.clamp(min, max);
            let to_norm = |v: f32| -> f32 {
                if k.log && min > 0.0 {
                    ((v.max(min).ln() - min.ln()) / (max.ln() - min.ln())).clamp(0.0, 1.0)
                } else {
                    ((v - min) / (max - min).max(1e-6)).clamp(0.0, 1.0)
                }
            };
            let from_norm = |n: f32| -> f32 {
                let n = n.clamp(0.0, 1.0);
                if k.log && min > 0.0 { (min.ln() + n * (max.ln() - min.ln())).exp() } else { min + n * (max - min) }
            };
            if resp.double_clicked() {
                val = k.default;
                out = Some(val);
            } else if resp.dragged() {
                let speed = if ui.input(|i| i.modifiers.shift) { 0.0015 } else { 0.0055 };
                let delta = -resp.drag_delta().y * speed;
                if delta.abs() > 1e-6 {
                    val = from_norm(to_norm(val) + delta);
                    out = Some(val);
                }
            }
            let p = ui.painter_at(rect);
            let c = rect.center();
            let r = k.size * 0.43;
            let start_a = std::f32::consts::FRAC_PI_4 * 3.0;
            let sweep = std::f32::consts::PI * 1.5;
            let n = to_norm(val);
            let ang = start_a + sweep * n;

            if k.metallic {
                p.circle_filled(c, r, Color32::from_rgb(20, 26, 34));
                p.circle_filled(c, r - 2.5, SILVER_CAP);
                p.circle_stroke(c, r - 2.5, Stroke::new(1.2, SILVER_RIM));
                p.line_segment(
                    [pos2(c.x + ang.cos() * 4.0, c.y + ang.sin() * 4.0), pos2(c.x + ang.cos() * (r - 4.0), c.y + ang.sin() * (r - 4.0))],
                    Stroke::new(2.0, Color32::from_rgb(28, 32, 38)),
                );
            } else {
                let steps = 32;
                let bg: Vec<Pos2> = (0..=steps)
                    .map(|i| {
                        let a = start_a + sweep * (i as f32 / steps as f32);
                        pos2(c.x + a.cos() * r, c.y + a.sin() * r)
                    })
                    .collect();
                p.add(Shape::line(bg, Stroke::new(3.6, Color32::from_rgb(14, 22, 32))));
                if n > 0.004 {
                    let active = ((n * steps as f32).round() as usize).max(2);
                    let fg: Vec<Pos2> = (0..=active)
                        .map(|i| {
                            let a = start_a + sweep * (n * (i as f32 / active as f32));
                            pos2(c.x + a.cos() * r, c.y + a.sin() * r)
                        })
                        .collect();
                    p.add(Shape::line(fg, Stroke::new(3.8, k.accent)));
                }
                p.circle_filled(c, r - 4.0, Color32::from_rgb(44, 58, 72));
                p.line_segment([c, pos2(c.x + ang.cos() * (r - 5.5), c.y + ang.sin() * (r - 5.5))], Stroke::new(1.7, k.accent));
            }
            ui.label(RichText::new(&k.val_text).font(mono(9.5)).color(if k.metallic { Color32::from_rgb(206, 218, 232) } else { k.accent }));
        });
    });
    out
}

// =================================================================================================
// 1. COMPRESSOR (Classic VU Meter + Brushed Silver Knobs)
// =================================================================================================

/// Renders the Logic-style Compressor window (`compressor`).
pub fn show_compressor(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    const W: f32 = 688.0;
    let id = Id::unique(("comp_ui", tid.0, slot));
    let (mut show_graph, mut model_idx) = ui.ctx().data(|d| d.get_temp::<(bool, usize)>(id)).unwrap_or((false, 0));

    let thresh = pv(ins, "threshold", -20.0);
    let ratio = pv(ins, "ratio", 4.0);
    let makeup = pv(ins, "makeup", 0.0);
    let knee = pv(ins, "knee", 6.0);
    let atk = pv(ins, "attack", 10.0);
    let rel = pv(ins, "release", 100.0);
    let lim = pv(ins, "limiter", 0.0) >= 0.5;
    let mix = pv(ins, "mix", 100.0);
    let sc_on = pv(ins, "sc_hpf_on", 0.0) >= 0.5;
    let sc_f = pv(ins, "sc_hpf_freq", 100.0);
    let md = app.meters.get(&tid).copied().unwrap_or_default();

    egui::Frame::new().fill(FOOTER_BG).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(0)).show(ui, |ui| {
        ui.set_max_width(W);
        egui::Frame::new().fill(COMP_BG).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
            ui.set_max_width(W - 24.0);
            // Top Circuit Model Bar
            ui.horizontal(|ui| {
                ui.add_space(44.0);
                for (mi, name) in ["Clean Digital", "Studio VCA", "Studio FET", "Classic VCA", "Vintage Opto"].iter().enumerate() {
                    let active = model_idx == mi;
                    let fill = if active { Color32::from_rgb(56, 86, 118) } else { SILVER_CAP };
                    let txt = if active { PC_CYAN } else { Color32::from_rgb(28, 32, 38) };
                    if ui.add(egui::Button::new(RichText::new(*name).size(10.0).color(txt)).fill(fill).min_size(vec2(84.0, 24.0))).clicked() {
                        model_idx = mi;
                        let (a, r, k, rat) = match mi {
                            1 => (4.0, 80.0, 4.0, 4.0),
                            2 => (1.5, 45.0, 2.0, 6.0),
                            3 => (8.0, 120.0, 6.0, 3.0),
                            4 => (18.0, 260.0, 10.0, 2.5),
                            _ => (10.0, 100.0, 6.0, 4.0),
                        };
                        set_p(app, tid, slot, "attack", a);
                        set_p(app, tid, slot, "release", r);
                        set_p(app, tid, slot, "knee", k);
                        set_p(app, tid, slot, "ratio", rat);
                    }
                }
            });
            ui.add_space(8.0);

            ui.horizontal_top(|ui| {
                // Left Input Meter
                comp_v_meter(ui, "IN", md.level.first().copied().unwrap_or(-60.0));
                ui.add_space(8.0);

                // Center: VU Meter / Graph + 6 Silver Knobs
                ui.vertical(|ui| {
                    ui.set_width(420.0);
                    comp_vu_or_graph(ui, vec2(412.0, 128.0), md.gr, thresh, ratio, knee, &mut show_graph);
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        if let Some(v) = ui_knob(
                            ui,
                            KnobSpec {
                                title: "THRESHOLD",
                                val_text: format!("{thresh:.1} dB"),
                                val: thresh,
                                range: -60.0..=0.0,
                                default: -20.0,
                                log: false,
                                size: 54.0,
                                metallic: true,
                                accent: PC_CYAN,
                            },
                        ) {
                            set_p(app, tid, slot, "threshold", v);
                        }
                        if let Some(v) = ui_knob(
                            ui,
                            KnobSpec {
                                title: "RATIO",
                                val_text: format!("{ratio:.1}:1"),
                                val: ratio,
                                range: 1.0..=30.0,
                                default: 4.0,
                                log: true,
                                size: 54.0,
                                metallic: true,
                                accent: PC_CYAN,
                            },
                        ) {
                            set_p(app, tid, slot, "ratio", v);
                        }
                        if let Some(v) = ui_knob(
                            ui,
                            KnobSpec {
                                title: "MAKE UP",
                                val_text: format!("{makeup:+.1} dB"),
                                val: makeup,
                                range: 0.0..=40.0,
                                default: 0.0,
                                log: false,
                                size: 54.0,
                                metallic: true,
                                accent: PC_CYAN,
                            },
                        ) {
                            set_p(app, tid, slot, "makeup", v);
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        if let Some(v) = ui_knob(
                            ui,
                            KnobSpec {
                                title: "KNEE",
                                val_text: format!("{knee:.1} dB"),
                                val: knee,
                                range: 0.0..=24.0,
                                default: 6.0,
                                log: false,
                                size: 46.0,
                                metallic: true,
                                accent: PC_CYAN,
                            },
                        ) {
                            set_p(app, tid, slot, "knee", v);
                        }
                        if let Some(v) = ui_knob(
                            ui,
                            KnobSpec {
                                title: "ATTACK",
                                val_text: format!("{atk:.1} ms"),
                                val: atk,
                                range: 0.1..=300.0,
                                default: 10.0,
                                log: true,
                                size: 46.0,
                                metallic: true,
                                accent: PC_CYAN,
                            },
                        ) {
                            set_p(app, tid, slot, "attack", v);
                        }
                        if let Some(v) = ui_knob(
                            ui,
                            KnobSpec {
                                title: "RELEASE",
                                val_text: format!("{rel:.0} ms"),
                                val: rel,
                                range: 5.0..=3000.0,
                                default: 100.0,
                                log: true,
                                size: 46.0,
                                metallic: true,
                                accent: PC_CYAN,
                            },
                        ) {
                            set_p(app, tid, slot, "release", v);
                        }
                    });
                });

                v_divider(ui, 290.0);

                // Right Output Section: Limiter, SC HPF, Mix
                ui.vertical(|ui| {
                    ui.set_width(126.0);
                    ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                        ui.horizontal(|ui| {
                            ui.add_space(26.0);
                            ui.label(RichText::new("LIMITER").size(10.0).color(TEXT_MUTED));
                            let (lr, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                            ui.painter().circle_filled(lr.center(), 4.0, if lim { RED_LED } else { Color32::from_rgb(66, 26, 26) });
                        });
                        if ui
                            .add(
                                egui::Button::new(RichText::new(if lim { "ON" } else { "OFF" }).size(10.5).color(Color32::from_rgb(24, 28, 34)))
                                    .fill(SILVER_CAP)
                                    .min_size(vec2(48.0, 22.0)),
                            )
                            .clicked()
                        {
                            set_p(app, tid, slot, "limiter", if lim { 0.0 } else { 1.0 });
                        }
                        ui.add_space(12.0);
                        ui.label(RichText::new("SC HPF").size(10.0).color(TEXT_MUTED));
                        if ui
                            .add(
                                egui::Button::new(RichText::new(if sc_on { "ON" } else { "OFF" }).size(10.0).color(if sc_on {
                                    PC_CYAN
                                } else {
                                    TEXT_MUTED
                                }))
                                .fill(Color32::from_rgb(22, 34, 48))
                                .min_size(vec2(48.0, 20.0)),
                            )
                            .clicked()
                        {
                            set_p(app, tid, slot, "sc_hpf_on", if sc_on { 0.0 } else { 1.0 });
                        }
                        if let Some(v) = ui_knob(
                            ui,
                            KnobSpec {
                                title: "SC FREQ",
                                val_text: format!("{sc_f:.0} Hz"),
                                val: sc_f,
                                range: 20.0..=500.0,
                                default: 100.0,
                                log: true,
                                size: 42.0,
                                metallic: true,
                                accent: PC_CYAN,
                            },
                        ) {
                            set_p(app, tid, slot, "sc_hpf_freq", v);
                        }
                        ui.add_space(8.0);
                        if let Some(v) = ui_knob(
                            ui,
                            KnobSpec {
                                title: "MIX",
                                val_text: format!("{mix:.0} %"),
                                val: mix,
                                range: 0.0..=100.0,
                                default: 100.0,
                                log: false,
                                size: 46.0,
                                metallic: true,
                                accent: PC_CYAN,
                            },
                        ) {
                            set_p(app, tid, slot, "mix", v);
                        }
                    });
                });

                ui.add_space(6.0);
                // Right Output Meter
                comp_v_meter(ui, "OUT", md.level.get(1).copied().unwrap_or(md.level.first().copied().unwrap_or(-60.0)));
            });
        });
        footer_bar(ui, W, "Compressor");
    });

    ui.ctx().data_mut(|d| d.insert_temp(id, (show_graph, model_idx)));
}

fn comp_v_meter(ui: &mut Ui, label: &str, db: f32) {
    ui.vertical(|ui| {
        ui.set_width(34.0);
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.label(RichText::new(label).font(mono(9.0)).color(TEXT_MUTED));
            let (r, _) = ui.allocate_exact_size(vec2(14.0, 270.0), Sense::hover());
            let p = ui.painter_at(r);
            p.rect_filled(r, 2.0, Color32::from_rgb(14, 22, 32));
            let norm = ((db + 60.0) / 63.0).clamp(0.0, 1.0);
            if norm > 0.01 {
                let y = r.max.y - norm * r.height();
                p.rect_filled(Rect::from_min_max(pos2(r.min.x + 2.0, y), pos2(r.max.x - 2.0, r.max.y)), 1.0, MINT);
            }
        });
    });
}

fn comp_vu_or_graph(ui: &mut Ui, size: egui::Vec2, gr_db: f32, thresh: f32, ratio: f32, knee: f32, show_graph: &mut bool) {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter_at(r);
    p.rect_filled(r, 4.0, Color32::from_rgb(20, 22, 26));
    let inner = r.shrink(6.0);
    p.rect_filled(inner, 2.0, if *show_graph { Color32::from_rgb(14, 24, 36) } else { VU_FACE });

    let m_pill = Rect::from_min_size(pos2(inner.center().x - 66.0, inner.min.y + 4.0), vec2(64.0, 16.0));
    let g_pill = Rect::from_min_size(pos2(inner.center().x + 2.0, inner.min.y + 4.0), vec2(64.0, 16.0));
    p.rect_filled(m_pill, 2.0, if !*show_graph { Color32::from_rgb(66, 70, 76) } else { Color32::from_rgb(184, 188, 192) });
    p.rect_filled(g_pill, 2.0, if *show_graph { Color32::from_rgb(66, 70, 76) } else { Color32::from_rgb(184, 188, 192) });
    p.text(m_pill.center(), Align2::CENTER_CENTER, "Meter", mono(9.5), if !*show_graph { Color32::WHITE } else { Color32::from_rgb(36, 40, 44) });
    p.text(g_pill.center(), Align2::CENTER_CENTER, "Graph", mono(9.5), if *show_graph { Color32::WHITE } else { Color32::from_rgb(36, 40, 44) });

    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        if m_pill.contains(pos) {
            *show_graph = false;
        } else if g_pill.contains(pos) {
            *show_graph = true;
        }
    }

    if !*show_graph {
        // Classic Analog VU Needle Arc (-50 .. 0 dB)
        let pivot = pos2(inner.center().x, inner.max.y + 84.0);
        let rad = 148.0;
        let a_left = -std::f32::consts::FRAC_PI_2 - 0.62;
        let a_right = -std::f32::consts::FRAC_PI_2 + 0.62;
        let arc_pts: Vec<Pos2> = (0..=40)
            .map(|i| {
                let a = a_left + (a_right - a_left) * (i as f32 / 40.0);
                pos2(pivot.x + a.cos() * rad, pivot.y + a.sin() * rad)
            })
            .collect();
        p.add(Shape::line(arc_pts, Stroke::new(1.5, Color32::from_rgb(42, 46, 50))));
        for &(val, lbl) in &[(50.0f32, "-50"), (30.0, "-30"), (20.0, "-20"), (10.0, "-10"), (5.0, "-5"), (0.0, "0")] {
            let t = 1.0 - (val / 50.0).sqrt().clamp(0.0, 1.0);
            let a = a_left + (a_right - a_left) * t;
            let p0 = pos2(pivot.x + a.cos() * (rad - 6.0), pivot.y + a.sin() * (rad - 6.0));
            let p1 = pos2(pivot.x + a.cos() * (rad + 4.0), pivot.y + a.sin() * (rad + 4.0));
            let pt = pos2(pivot.x + a.cos() * (rad + 14.0), pivot.y + a.sin() * (rad + 14.0));
            p.line_segment([p0, p1], Stroke::new(1.3, Color32::from_rgb(42, 46, 50)));
            p.text(pt, Align2::CENTER_CENTER, lbl, mono(9.5), Color32::from_rgb(36, 40, 44));
        }
        let gr_norm = 1.0 - (gr_db.clamp(0.0, 50.0) / 50.0).sqrt();
        let na = a_left + (a_right - a_left) * gr_norm;
        let tip = pos2(pivot.x + na.cos() * (rad + 2.0), pivot.y + na.sin() * (rad + 2.0));
        p.line_segment(
            [pos2(pivot.x + na.cos() * (rad - 58.0), pivot.y + na.sin() * (rad - 58.0)), tip],
            Stroke::new(2.0, Color32::from_rgb(20, 22, 26)),
        );
    } else {
        // Compression transfer curve
        let gr_rect = Rect::from_min_max(pos2(inner.min.x + 20.0, inner.min.y + 24.0), pos2(inner.max.x - 20.0, inner.max.y - 8.0));
        p.line_segment([pos2(gr_rect.min.x, gr_rect.max.y), pos2(gr_rect.max.x, gr_rect.min.y)], Stroke::new(0.8, Color32::from_rgb(44, 62, 82)));
        let pts: Vec<Pos2> = (0..=60)
            .map(|i| {
                let x_db = -60.0 + (i as f32 / 60.0) * 60.0;
                let over = x_db - thresh;
                let half_k = knee * 0.5;
                let out_db = if over <= -half_k {
                    x_db
                } else if over >= half_k {
                    thresh + over / ratio.max(1.0)
                } else {
                    let s = over + half_k;
                    x_db + (1.0 / ratio.max(1.0) - 1.0) * s * s / (2.0 * knee.max(0.1))
                };
                let x = gr_rect.min.x + ((x_db + 60.0) / 60.0) * gr_rect.width();
                let y = gr_rect.max.y - ((out_db.clamp(-60.0, 0.0) + 60.0) / 60.0) * gr_rect.height();
                pos2(x, y)
            })
            .collect();
        p.add(Shape::line(pts, Stroke::new(2.0, PC_CYAN)));
    }
}

// =================================================================================================
// 2. MULTIPRESSOR (4-Band Multiband Compressor)
// =================================================================================================

const MP_T_IDS: [&str; 4] = ["b1_thresh", "b2_thresh", "b3_thresh", "b4_thresh"];
const MP_R_IDS: [&str; 4] = ["b1_ratio", "b2_ratio", "b3_ratio", "b4_ratio"];
const MP_A_IDS: [&str; 4] = ["b1_attack", "b2_attack", "b3_attack", "b4_attack"];
const MP_L_IDS: [&str; 4] = ["b1_release", "b2_release", "b3_release", "b4_release"];
const MP_M_IDS: [&str; 4] = ["b1_makeup", "b2_makeup", "b3_makeup", "b4_makeup"];
const MP_B_IDS: [&str; 4] = ["b1_bypass", "b2_bypass", "b3_bypass", "b4_bypass"];
const MP_S_IDS: [&str; 4] = ["b1_solo", "b2_solo", "b3_solo", "b4_solo"];

/// Renders the Logic-style 4-band Multipressor window (`multipressor`).
pub fn show_multipressor(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    const W: f32 = 684.0;
    let x1 = pv(ins, "xover1", 160.0);
    let x2 = pv(ins, "xover2", 1100.0);
    let x3 = pv(ins, "xover3", 7500.0);
    let autogain = pv(ins, "autogain", 0.0) >= 0.5;
    let out_db = pv(ins, "output_gain", 0.0);

    egui::Frame::new().fill(FOOTER_BG).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(0)).show(ui, |ui| {
        ui.set_max_width(W);
        egui::Frame::new().fill(STEEL_BG).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.set_max_width(W - 20.0);
            // Top: 4-Band Gain Change Graph + Right Autogain control
            ui.horizontal_top(|ui| {
                mp_graph(app, ui, tid, slot, ins, 558.0, 126.0);
                ui.add_space(8.0);
                ui.vertical_centered(|ui| {
                    ui.set_width(92.0);
                    ui.add_space(20.0);
                    ui.label(RichText::new("Autogain").size(10.5).color(Color32::from_rgb(218, 226, 236)));
                    if ui
                        .add(
                            egui::Button::new(RichText::new(if autogain { "On" } else { "Off" }).font(mono(10.0)).color(if autogain {
                                PC_CYAN
                            } else {
                                TEXT_MUTED
                            }))
                            .fill(STEEL_WELL)
                            .min_size(vec2(72.0, 20.0)),
                        )
                        .clicked()
                    {
                        set_p(app, tid, slot, "autogain", if autogain { 0.0 } else { 1.0 });
                    }
                    ui.add_space(12.0);
                    ui.label(RichText::new("Crossovers").size(9.5).color(TEXT_MUTED));
                    ui.label(RichText::new(format!("{x1:.0}/{x2:.0}/{x3:.0}")).font(mono(8.5)).color(PC_CYAN));
                });
            });

            ui.add_space(8.0);
            // Bottom: 4 Band Strips + Out Fader
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for b in 0..4 {
                    egui::Frame::new().fill(STEEL_WELL).corner_radius(CornerRadius::same(3)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                        ui.set_min_size(vec2(124.0, 174.0));
                        ui.set_max_size(vec2(124.0, 174.0));
                        let mut th = pv(ins, MP_T_IDS[b], -15.0);
                        let mut rat = pv(ins, MP_R_IDS[b], 2.0);
                        let mut atk = pv(ins, MP_A_IDS[b], 2.0);
                        let mut rel = pv(ins, MP_L_IDS[b], 50.0);
                        let mut mk = pv(ins, MP_M_IDS[b], 0.0);
                        let byp = pv(ins, MP_B_IDS[b], 0.0) >= 0.5;
                        let solo = pv(ins, MP_S_IDS[b], 0.0) >= 0.5;

                        ui.horizontal(|ui| {
                            let (br, _) = ui.allocate_exact_size(vec2(20.0, 18.0), Sense::hover());
                            ui.painter().rect_filled(br, 2.0, PC_CYAN);
                            ui.painter().text(br.center(), Align2::CENTER_CENTER, format!("{}", b + 1), bold(11.0), Color32::from_rgb(20, 28, 36));
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Byp").size(9.5).color(if byp {
                                        Color32::from_rgb(240, 130, 72)
                                    } else {
                                        TEXT_MUTED
                                    }))
                                    .fill(Color32::from_rgb(44, 54, 66)),
                                )
                                .clicked()
                            {
                                set_p(app, tid, slot, MP_B_IDS[b], if byp { 0.0 } else { 1.0 });
                            }
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Solo").size(9.5).color(if solo {
                                        Color32::from_rgb(242, 206, 68)
                                    } else {
                                        TEXT_MUTED
                                    }))
                                    .fill(Color32::from_rgb(44, 54, 66)),
                                )
                                .clicked()
                            {
                                set_p(app, tid, slot, MP_S_IDS[b], if solo { 0.0 } else { 1.0 });
                            }
                        });
                        ui.add_space(4.0);
                        egui::Grid::new(("mp_b", tid.0, slot, b)).num_columns(2).spacing([4.0, 3.0]).show(ui, |ui| {
                            ui.label(RichText::new("Thrsh").size(9.5).color(TEXT_MUTED));
                            if ui.add(egui::DragValue::new(&mut th).range(-60.0..=0.0).speed(0.3).suffix("dB")).changed() {
                                set_p(app, tid, slot, MP_T_IDS[b], th);
                            }
                            ui.end_row();
                            ui.label(RichText::new("Ratio").size(9.5).color(TEXT_MUTED));
                            if ui.add(egui::DragValue::new(&mut rat).range(1.0..=20.0).speed(0.1).fixed_decimals(1)).changed() {
                                set_p(app, tid, slot, MP_R_IDS[b], rat);
                            }
                            ui.end_row();
                            ui.label(RichText::new("Attack").size(9.5).color(TEXT_MUTED));
                            if ui.add(egui::DragValue::new(&mut atk).range(0.5..=100.0).speed(0.3).suffix("ms")).changed() {
                                set_p(app, tid, slot, MP_A_IDS[b], atk);
                            }
                            ui.end_row();
                            ui.label(RichText::new("Release").size(9.5).color(TEXT_MUTED));
                            if ui.add(egui::DragValue::new(&mut rel).range(10.0..=2000.0).speed(2.0).suffix("ms")).changed() {
                                set_p(app, tid, slot, MP_L_IDS[b], rel);
                            }
                            ui.end_row();
                            ui.label(RichText::new("Makeup").size(9.5).color(TEXT_MUTED));
                            if ui.add(egui::DragValue::new(&mut mk).range(-18.0..=18.0).speed(0.2).suffix("dB")).changed() {
                                set_p(app, tid, slot, MP_M_IDS[b], mk);
                            }
                            ui.end_row();
                        });
                    });
                }

                // Right Out Fader
                ui.vertical_centered(|ui| {
                    ui.set_width(88.0);
                    ui.label(RichText::new("Out").size(10.5).color(Color32::from_rgb(218, 226, 236)));
                    let (fr, fresp) = ui.allocate_exact_size(vec2(26.0, 128.0), Sense::click_and_drag());
                    let fp = ui.painter_at(fr);
                    let cx = fr.center().x;
                    fp.line_segment([pos2(cx, fr.min.y), pos2(cx, fr.max.y)], Stroke::new(4.0, STEEL_WELL));
                    let n = ((out_db + 24.0) / 48.0).clamp(0.0, 1.0);
                    let y = fr.max.y - n * fr.height();
                    fp.line_segment([pos2(cx, fr.max.y), pos2(cx, y)], Stroke::new(4.0, PC_CYAN));
                    fp.rect_filled(Rect::from_center_size(pos2(cx, y), vec2(14.0, 8.0)), 1.5, Color32::WHITE);
                    if fresp.double_clicked() {
                        set_p(app, tid, slot, "output_gain", 0.0);
                    } else if (fresp.dragged() || fresp.clicked())
                        && let Some(pos) = fresp.interact_pointer_pos()
                    {
                        let t = ((fr.max.y - pos.y) / fr.height().max(1.0)).clamp(0.0, 1.0);
                        set_p(app, tid, slot, "output_gain", t * 48.0 - 24.0);
                    }
                    ui.label(RichText::new(format!("{out_db:+.1} dB")).font(mono(9.5)).color(PC_CYAN));
                });
            });
        });
        footer_bar(ui, W, "Multipressor");
    });
}

fn mp_graph(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert, w: f32, h: f32) {
    let x1 = pv(ins, "xover1", 160.0);
    let x2 = pv(ins, "xover2", 1100.0);
    let x3 = pv(ins, "xover3", 7500.0);
    let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
    let p = ui.painter_at(r);
    p.rect_filled(r, 3.0, STEEL_WELL);
    p.rect_stroke(r, 3.0, Stroke::new(1.0, Color32::from_rgb(24, 30, 38)), StrokeKind::Inside);

    let x_of_f = |f: f32| {
        let t = ((f.clamp(20.0, 20000.0).ln() - 20.0f32.ln()) / (20000.0f32.ln() - 20.0f32.ln())).clamp(0.0, 1.0);
        r.min.x + 8.0 + t * (r.width() - 16.0)
    };
    let f_of_x = |x: f32| {
        let t = ((x - (r.min.x + 8.0)) / (r.width() - 16.0).max(1.0)).clamp(0.0, 1.0);
        (20.0f32.ln() + t * (20000.0f32.ln() - 20.0f32.ln())).exp()
    };

    let mid_y = r.center().y;
    p.line_segment([pos2(r.min.x, mid_y), pos2(r.max.x, mid_y)], Stroke::new(1.0, Color32::from_rgb(76, 102, 128)));
    let edges = [r.min.x + 8.0, x_of_f(x1), x_of_f(x2), x_of_f(x3), r.max.x - 8.0];
    for b in 0..4 {
        let mk = pv(ins, MP_M_IDS[b], 0.0);
        let y = (mid_y - (mk / 20.0) * (r.height() * 0.44)).clamp(r.min.y + 4.0, r.max.y - 4.0);
        let br = Rect::from_min_max(pos2(edges[b] + 1.0, y.min(mid_y)), pos2(edges[b + 1] - 1.0, y.max(mid_y)));
        p.rect_filled(br, 1.0, Color32::from_rgba_unmultiplied(84, 178, 224, 72));
        p.line_segment([pos2(edges[b] + 1.0, y), pos2(edges[b + 1] - 1.0, y)], Stroke::new(2.0, PC_CYAN));
        p.text(
            pos2(0.5 * (edges[b] + edges[b + 1]), mid_y),
            Align2::CENTER_CENTER,
            format!("{}", b + 1),
            bold(14.0),
            Color32::from_rgba_unmultiplied(170, 190, 210, 85),
        );
    }
    for &ex in &edges[1..4] {
        p.line_segment([pos2(ex, r.min.y + 4.0), pos2(ex, r.max.y - 4.0)], Stroke::new(1.5, Color32::from_rgb(138, 158, 178)));
    }
    if resp.dragged()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let xs = [
            (0, edges[1], "xover1", 40.0f32, x2 - 40.0),
            (1, edges[2], "xover2", x1 + 40.0, x3 - 100.0),
            (2, edges[3], "xover3", x2 + 100.0, 16000.0),
        ];
        if let Some(&(_, _, pid, lo, hi)) = xs.iter().min_by(|a, b| (a.1 - pos.x).abs().total_cmp(&(b.1 - pos.x).abs())) {
            set_p(app, tid, slot, pid, f_of_x(pos.x).clamp(lo, hi));
        }
    }
}

// =================================================================================================
// 3. PITCH CORRECTION (Dark Charcoal + Bright Electric-Cyan 1-Octave Keyboard)
// =================================================================================================

/// Renders the Logic-style Pitch Correction window (`pitch_correction`).
pub fn show_pitch_correction(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    const W: f32 = 620.0;
    let root = (pv(ins, "root", 0.0).round() as usize).min(PC_ROOTS.len() - 1);
    let scale = (pv(ins, "scale", 0.0).round() as usize).min(PC_SCALES.len() - 1);
    let response = pv(ins, "response", 80.0);
    let tolerance = pv(ins, "tolerance", 10.0);
    let detune = pv(ins, "detune", 0.0);
    let mask = (pv(ins, "scale_mask", 4095.0).round().clamp(0.0, 4095.0)) as u16;
    let corr = pv(ins, "correction", 0.0).clamp(-100.0, 100.0);
    let live_gr = app.meters.get(&tid).map_or(0.0, |m| m.gr * 10.0).clamp(0.0, 100.0);

    egui::Frame::new().fill(FOOTER_BG).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(0)).show(ui, |ui| {
        ui.set_max_width(W);
        egui::Frame::new().fill(PC_BG).inner_margin(egui::Margin::same(14)).show(ui, |ui| {
            ui.set_max_width(W - 28.0);
            ui.horizontal_top(|ui| {
                // Left: Root Note & Scale selectors
                ui.vertical(|ui| {
                    ui.set_width(126.0);
                    ui.label(RichText::new("Root Note").size(10.5).color(TEXT_MUTED));
                    let mut r_idx = root;
                    egui::ComboBox::from_id_salt(("pc_root", tid.0, slot)).width(114.0).selected_text(PC_ROOTS[r_idx]).show_ui(ui, |ui| {
                        for (i, &n) in PC_ROOTS.iter().enumerate() {
                            if ui.selectable_value(&mut r_idx, i, n).changed() {
                                set_p(app, tid, slot, "root", i as f32);
                                set_p(app, tid, slot, "scale_mask", f32::from(scale_bitmask(i, scale)));
                            }
                        }
                    });
                    ui.add_space(12.0);
                    ui.label(RichText::new("Scale / Chord").size(10.5).color(TEXT_MUTED));
                    let mut s_idx = scale;
                    egui::ComboBox::from_id_salt(("pc_scale", tid.0, slot)).width(114.0).selected_text(PC_SCALES[s_idx]).show_ui(ui, |ui| {
                        for (i, &n) in PC_SCALES.iter().enumerate() {
                            if ui.selectable_value(&mut s_idx, i, n).changed() {
                                set_p(app, tid, slot, "scale", i as f32);
                                set_p(app, tid, slot, "scale_mask", f32::from(scale_bitmask(root, i)));
                            }
                        }
                    });
                });

                // Center: Large Bright-Cyan 1-Octave Interactive Scale Keyboard
                ui.vertical(|ui| {
                    ui.set_width(344.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(egui::Button::new(RichText::new("Enable All").size(10.5).color(Color32::from_rgb(16, 22, 28))).fill(PC_CYAN))
                            .clicked()
                        {
                            set_p(app, tid, slot, "scale_mask", 4095.0);
                        }
                        if ui.add(egui::Button::new(RichText::new("Bypass All").size(10.5).color(TEXT_MUTED)).fill(PC_OFF)).clicked() {
                            set_p(app, tid, slot, "scale_mask", 0.0);
                        }
                    });
                    ui.add_space(8.0);
                    pc_keyboard(app, ui, tid, slot, mask);
                });

                // Right: Interactive Correction Cent Slider (-100 .. +100 Cent)
                ui.vertical_centered(|ui| {
                    ui.set_width(96.0);
                    ui.label(RichText::new("Correction").size(10.5).color(TEXT_MUTED));
                    let mut corr_val = corr;
                    if ui.add(egui::DragValue::new(&mut corr_val).range(-100.0..=100.0).speed(0.5).suffix(" Cent").fixed_decimals(0)).changed() {
                        set_p(app, tid, slot, "correction", corr_val);
                    }
                    ui.add_space(6.0);
                    let (mr, mresp) = ui.allocate_exact_size(vec2(20.0, 122.0), Sense::click_and_drag());
                    if mresp.double_clicked() || (mresp.clicked() && ui.input(|i| i.modifiers.alt)) {
                        set_p(app, tid, slot, "correction", 0.0);
                    } else if (mresp.dragged() || mresp.clicked())
                        && let Some(pos) = mresp.interact_pointer_pos()
                    {
                        let norm = ((mr.max.y - pos.y) / mr.height().max(1.0)).clamp(0.0, 1.0);
                        let next = (norm * 200.0 - 100.0).round();
                        set_p(app, tid, slot, "correction", next);
                    }
                    let mp = ui.painter_at(mr);
                    let track = Rect::from_center_size(mr.center(), vec2(12.0, mr.height()));
                    mp.rect_filled(track, 2.0, PC_OFF);
                    let mid = mr.center().y;
                    // Faint live tracking activity glow
                    if live_gr > 0.5 {
                        let gdy = (live_gr / 100.0) * (mr.height() * 0.45);
                        mp.rect_filled(
                            Rect::from_min_max(pos2(track.min.x + 2.0, mid - gdy), pos2(track.max.x - 2.0, mid)),
                            1.0,
                            Color32::from_rgba_unmultiplied(46, 200, 232, 70),
                        );
                    }
                    // Active user Correction bar & thumb
                    let dy = (corr / 100.0) * (mr.height() * 0.48);
                    let ty = mid - dy;
                    mp.rect_filled(Rect::from_min_max(pos2(track.min.x + 2.0, ty.min(mid)), pos2(track.max.x - 2.0, ty.max(mid))), 1.0, PC_CYAN);
                    mp.line_segment([pos2(track.min.x - 3.0, mid), pos2(track.max.x + 3.0, mid)], Stroke::new(1.0, Color32::from_rgb(130, 142, 156)));
                    mp.rect_filled(Rect::from_center_size(pos2(mr.center().x, ty), vec2(18.0, 6.0)), 2.0, Color32::WHITE);
                });
            });

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(6.0);

            // Bottom Settings & Tuning Row: Response, Tolerance, Detune cyan dials
            ui.horizontal(|ui| {
                ui.add_space(36.0);
                if let Some(v) = ui_knob(
                    ui,
                    KnobSpec {
                        title: "Response",
                        val_text: format!("{response:.0} ms"),
                        val: response,
                        range: 0.0..=700.0,
                        default: 80.0,
                        log: false,
                        size: 52.0,
                        metallic: false,
                        accent: PC_CYAN,
                    },
                ) {
                    set_p(app, tid, slot, "response", v);
                }
                ui.add_space(44.0);
                if let Some(v) = ui_knob(
                    ui,
                    KnobSpec {
                        title: "Tolerance",
                        val_text: format!("{tolerance:.0} Cent"),
                        val: tolerance,
                        range: 0.0..=100.0,
                        default: 10.0,
                        log: false,
                        size: 52.0,
                        metallic: false,
                        accent: PC_CYAN,
                    },
                ) {
                    set_p(app, tid, slot, "tolerance", v);
                }
                ui.add_space(76.0);
                if let Some(v) = ui_knob(
                    ui,
                    KnobSpec {
                        title: "Detune",
                        val_text: format!("{detune:+.0} ct"),
                        val: detune,
                        range: -100.0..=100.0,
                        default: 0.0,
                        log: false,
                        size: 52.0,
                        metallic: false,
                        accent: PC_CYAN,
                    },
                ) {
                    set_p(app, tid, slot, "detune", v);
                }
            });
        });
        footer_bar(ui, W, "Pitch Correction");
    });
}

fn pc_keyboard(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, mask: u16) {
    let (r, resp) = ui.allocate_exact_size(vec2(328.0, 126.0), Sense::click());
    let p = ui.painter_at(r);
    let ww = r.width() / 7.0;
    let whites: [(usize, &str); 7] = [(0, "C"), (2, "D"), (4, "E"), (5, "F"), (7, "G"), (9, "A"), (11, "B")];
    let blacks: [(usize, f32, &str); 5] = [(1, 0.65, "C#"), (3, 1.65, "D#"), (6, 3.65, "F#"), (8, 4.65, "G#"), (10, 5.65, "A#")];

    let mut white_rects = Vec::with_capacity(7);
    for (wi, &(pc, lbl)) in whites.iter().enumerate() {
        let kr = Rect::from_min_size(pos2(r.min.x + wi as f32 * ww, r.min.y), vec2(ww - 2.0, r.height()));
        let on = (mask & (1u16 << pc)) != 0;
        p.rect_filled(kr, 4.0, if on { PC_CYAN } else { PC_OFF });
        p.rect_stroke(kr, 4.0, Stroke::new(1.0, PC_BG), StrokeKind::Inside);
        p.text(pos2(kr.center().x, kr.max.y - 12.0), Align2::CENTER_CENTER, lbl, bold(11.0), if on { PC_BG } else { TEXT_MUTED });
        white_rects.push((pc, kr));
    }

    let mut black_rects = Vec::with_capacity(5);
    let bw = ww * 0.68;
    let bh = r.height() * 0.58;
    for &(pc, x_off, lbl) in &blacks {
        let kr = Rect::from_min_size(pos2(r.min.x + x_off * ww, r.min.y), vec2(bw, bh));
        let on = (mask & (1u16 << pc)) != 0;
        p.rect_filled(kr, 4.0, if on { PC_CYAN } else { PC_OFF });
        p.rect_stroke(kr, 4.0, Stroke::new(1.6, PC_BG), StrokeKind::Inside);
        p.text(pos2(kr.center().x, kr.max.y - 11.0), Align2::CENTER_CENTER, lbl, bold(9.5), if on { PC_BG } else { TEXT_MUTED });
        black_rects.push((pc, kr));
    }

    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let hit = black_rects.iter().find(|(_, kr)| kr.contains(pos)).or_else(|| white_rects.iter().find(|(_, kr)| kr.contains(pos)));
        if let Some(&(pc, _)) = hit {
            let next = mask ^ (1u16 << pc);
            set_p(app, tid, slot, "scale_mask", f32::from(next));
        }
    }
}

fn v_divider(ui: &mut Ui, height: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(6.0, height), Sense::hover());
    ui.painter_at(r).line_segment([pos2(r.center().x, r.min.y), pos2(r.center().x, r.max.y)], Stroke::new(1.0, Color32::from_rgb(50, 68, 88)));
}
