//! Logic-style custom UIs for `Chorus`, `De-Esser`, and `Clip Distortion`.

use crate::SoundApp;
use crate::theme::{bold, mono, regular};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_dsp::biquad::{Coeffs, FilterType};
use soundcraft_dsp::plugins::clip_distortion::clip_shape;
use soundcraft_model::{Insert, TrackId};

pub const CHORUS: &str = "chorus";
pub const DE_ESSER: &str = "de_esser";
pub const CLIP_DISTORTION: &str = "clip_distortion";

const METER_BG: Color32 = Color32::from_rgb(13, 23, 35);
const CTRL_BG: Color32 = Color32::from_rgb(31, 50, 72);
const FOOTER_BG: Color32 = Color32::from_rgb(24, 26, 30);
const GRID_LINE: Color32 = Color32::from_rgb(28, 44, 62);
const GRID_ZERO: Color32 = Color32::from_rgb(76, 98, 122);
const MINT: Color32 = Color32::from_rgb(142, 240, 156);
const CYAN: Color32 = Color32::from_rgb(92, 182, 242);
const AMBER: Color32 = Color32::from_rgb(242, 166, 58);
const TEXT_MUTED: Color32 = Color32::from_rgb(148, 166, 186);
const DIAL_CAP: Color32 = Color32::from_rgb(44, 58, 74);
const DIAL_RING_BG: Color32 = Color32::from_rgb(14, 22, 32);
const PILL_BG: Color32 = Color32::from_rgb(22, 34, 48);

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

struct DialCfg<'a> {
    title: &'a str,
    val: f32,
    min: f32,
    max: f32,
    default: f32,
    log: bool,
    bipolar: bool,
    size: f32,
    min_lbl: &'a str,
    max_lbl: &'a str,
    val_text: String,
}

fn mint_dial(ui: &mut Ui, d: DialCfg<'_>) -> Option<f32> {
    let mut out = None;
    let col_w = (d.size + 34.0).max(86.0);
    ui.vertical(|ui| {
        ui.set_width(col_w);
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.label(RichText::new(d.title).size(11.0).color(TEXT_MUTED));
            ui.label(RichText::new(&d.val_text).size(13.0).color(MINT));
            ui.add_space(3.0);
            let (rect, resp) = ui.allocate_exact_size(vec2(d.size, d.size), Sense::click_and_drag());
            let mut val = d.val.clamp(d.min, d.max);
            let to_norm = |v: f32| -> f32 {
                if d.log && d.min > 0.0 {
                    ((v.max(d.min).ln() - d.min.ln()) / (d.max.ln() - d.min.ln())).clamp(0.0, 1.0)
                } else {
                    ((v - d.min) / (d.max - d.min).max(1e-6)).clamp(0.0, 1.0)
                }
            };
            let from_norm = |n: f32| -> f32 {
                let n = n.clamp(0.0, 1.0);
                if d.log && d.min > 0.0 { (d.min.ln() + n * (d.max.ln() - d.min.ln())).exp() } else { d.min + n * (d.max - d.min) }
            };
            if resp.double_clicked() {
                val = d.default;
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
            let r = d.size * 0.42;
            let start_a = std::f32::consts::FRAC_PI_4 * 3.0;
            let sweep = std::f32::consts::PI * 1.5;
            let n = to_norm(val);

            let steps = 32;
            let bg: Vec<Pos2> = (0..=steps)
                .map(|i| {
                    let a = start_a + sweep * (i as f32 / steps as f32);
                    pos2(c.x + a.cos() * r, c.y + a.sin() * r)
                })
                .collect();
            p.add(Shape::line(bg, Stroke::new(3.6, DIAL_RING_BG)));

            let (a0, a1) = if d.bipolar {
                let mid = 0.5f32;
                (mid.min(n), mid.max(n))
            } else {
                (0.0, n)
            };
            if (a1 - a0) > 0.005 {
                let segs = (((a1 - a0) * steps as f32).round() as usize).max(2);
                let fg: Vec<Pos2> = (0..=segs)
                    .map(|i| {
                        let t = a0 + (a1 - a0) * (i as f32 / segs as f32);
                        let a = start_a + sweep * t;
                        pos2(c.x + a.cos() * r, c.y + a.sin() * r)
                    })
                    .collect();
                p.add(Shape::line(fg, Stroke::new(3.8, MINT)));
            }

            p.circle_filled(c, r - 4.0, DIAL_CAP);
            let ang = start_a + sweep * n;
            p.line_segment([c, pos2(c.x + ang.cos() * (r - 5.5), c.y + ang.sin() * (r - 5.5))], Stroke::new(1.7, MINT));

            if !d.min_lbl.is_empty() || !d.max_lbl.is_empty() {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.label(RichText::new(d.min_lbl).font(mono(9.0)).color(TEXT_MUTED));
                    ui.add_space((d.size - 34.0).max(8.0));
                    ui.label(RichText::new(d.max_lbl).font(mono(9.0)).color(TEXT_MUTED));
                });
            }
        });
    });
    out
}

fn footer_bar(ui: &mut Ui, width: f32, title: &str) {
    let (fr, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    let fp = ui.painter_at(fr);
    fp.rect_filled(fr, 0.0, FOOTER_BG);
    fp.text(fr.center(), Align2::CENTER_CENTER, title, bold(13.5), Color32::from_rgb(232, 236, 242));
}

// =================================================================================================
// 1. CHORUS
// =================================================================================================

/// Renders the Logic-style Chorus window (`chorus`).
pub fn show_chorus(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    const W: f32 = 428.0;
    let rate = pv(ins, "rate", 0.8);
    let depth = pv(ins, "depth", 50.0);
    let mix = pv(ins, "mix", 50.0);
    let d_mode = pv(ins, "feedback", 0.0) >= 15.0;

    egui::Frame::new().fill(FOOTER_BG).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(0)).show(ui, |ui| {
        ui.set_max_width(W);
        egui::Frame::new().fill(CTRL_BG).inner_margin(egui::Margin::symmetric(14, 18)).show(ui, |ui| {
            ui.set_min_size(vec2(W - 28.0, 152.0));
            ui.set_max_size(vec2(W - 28.0, 152.0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if let Some(v) = mint_dial(
                    ui,
                    DialCfg {
                        title: "Rate",
                        val: rate,
                        min: 0.05,
                        max: 5.0,
                        default: 0.8,
                        log: true,
                        bipolar: false,
                        size: 58.0,
                        min_lbl: "0.05",
                        max_lbl: "5",
                        val_text: format!("{rate:.3} Hz"),
                    },
                ) {
                    set_p(app, tid, slot, "rate", v);
                }
                if let Some(v) = mint_dial(
                    ui,
                    DialCfg {
                        title: "Intensity",
                        val: depth,
                        min: 0.0,
                        max: 100.0,
                        default: 50.0,
                        log: false,
                        bipolar: false,
                        size: 58.0,
                        min_lbl: "",
                        max_lbl: "",
                        val_text: format!("{depth:.1} %"),
                    },
                ) {
                    set_p(app, tid, slot, "depth", v);
                }
                ui.vertical(|ui| {
                    ui.set_width(72.0);
                    ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                        ui.add_space(4.0);
                        ui.label(RichText::new("D-Mode").size(11.0).color(TEXT_MUTED));
                        ui.add_space(6.0);
                        let lbl = if d_mode { "ON" } else { "OFF" };
                        let col = if d_mode { MINT } else { TEXT_MUTED };
                        if ui.add(egui::Button::new(RichText::new(lbl).size(11.5).color(col)).fill(PILL_BG).min_size(vec2(46.0, 24.0))).clicked() {
                            set_p(app, tid, slot, "feedback", if d_mode { 0.0 } else { 30.0 });
                            set_p(app, tid, slot, "spread", if d_mode { 40.0 } else { 100.0 });
                        }
                    });
                });
                if let Some(v) = mint_dial(
                    ui,
                    DialCfg {
                        title: "Mix",
                        val: mix,
                        min: 0.0,
                        max: 100.0,
                        default: 50.0,
                        log: false,
                        bipolar: false,
                        size: 58.0,
                        min_lbl: "",
                        max_lbl: "",
                        val_text: format!("{mix:.0} %"),
                    },
                ) {
                    set_p(app, tid, slot, "mix", v);
                }
            });
        });
        footer_bar(ui, W, "Chorus");
    });
}

// =================================================================================================
// 2. DE-ESSER
// =================================================================================================

/// Renders the Logic-style DeEsser window (`de_esser`).
pub fn show_de_esser(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    const METER_W: f32 = 186.0;
    const PANEL_W: f32 = 388.0;
    const BODY_H: f32 = 248.0;
    let total_w = METER_W + PANEL_W;

    let thresh = pv(ins, "threshold", -30.0);
    let max_red = pv(ins, "range", 10.0);
    let freq = pv(ins, "freq", 6000.0);
    let solo = pv(ins, "listen", 0.0) >= 0.5;

    egui::Frame::new().fill(FOOTER_BG).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(0)).show(ui, |ui| {
        ui.set_max_width(total_w);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            de_esser_meters(app, ui, tid, ins, METER_W, BODY_H);
            egui::Frame::new().fill(CTRL_BG).inner_margin(egui::Margin::symmetric(14, 16)).show(ui, |ui| {
                ui.set_min_size(vec2(PANEL_W - 28.0, BODY_H - 32.0));
                ui.set_max_size(vec2(PANEL_W - 28.0, BODY_H - 32.0));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    if let Some(v) = mint_dial(
                        ui,
                        DialCfg {
                            title: "Threshold",
                            val: thresh,
                            min: -60.0,
                            max: 0.0,
                            default: -30.0,
                            log: false,
                            bipolar: false,
                            size: 60.0,
                            min_lbl: "-60",
                            max_lbl: "0",
                            val_text: format!("{thresh:.1} dB"),
                        },
                    ) {
                        set_p(app, tid, slot, "threshold", v);
                    }
                    if let Some(v) = mint_dial(
                        ui,
                        DialCfg {
                            title: "Max Reduction",
                            val: max_red,
                            min: 0.0,
                            max: 40.0,
                            default: 10.0,
                            log: false,
                            bipolar: false,
                            size: 60.0,
                            min_lbl: "0",
                            max_lbl: "40",
                            val_text: format!("{max_red:.1} dB"),
                        },
                    ) {
                        set_p(app, tid, slot, "range", v);
                    }
                    if let Some(v) = mint_dial(
                        ui,
                        DialCfg {
                            title: "Frequency",
                            val: freq,
                            min: 2000.0,
                            max: 16000.0,
                            default: 6000.0,
                            log: true,
                            bipolar: false,
                            size: 60.0,
                            min_lbl: "2k",
                            max_lbl: "16k",
                            val_text: format!("{freq:.0} Hz"),
                        },
                    ) {
                        set_p(app, tid, slot, "freq", v);
                    }
                });

                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        ui.set_width(140.0);
                        ui.label(RichText::new("Sidechain Filter").size(10.5).color(TEXT_MUTED));
                        ui.add_space(4.0);
                        ui.label(RichText::new(format!("High-Shelf @ {freq:.0} Hz")).font(mono(11.0)).color(MINT));
                    });
                    ui.add_space(44.0);
                    ui.vertical(|ui| {
                        ui.set_width(110.0);
                        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                            ui.label(RichText::new("Filter Solo").size(10.5).color(TEXT_MUTED));
                            ui.add_space(4.0);
                            let lbl = if solo { "ON" } else { "OFF" };
                            let col = if solo { MINT } else { TEXT_MUTED };
                            if ui.add(egui::Button::new(RichText::new(lbl).size(11.0).color(col)).fill(PILL_BG).min_size(vec2(52.0, 24.0))).clicked()
                            {
                                set_p(app, tid, slot, "listen", if solo { 0.0 } else { 1.0 });
                            }
                        });
                    });
                });
            });
        });
        footer_bar(ui, total_w, "De-Esser");
    });
}

fn de_esser_meters(app: &SoundApp, ui: &mut Ui, tid: TrackId, ins: &Insert, w: f32, h: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, METER_BG);

    let md = app.meters.get(&tid).copied().unwrap_or_default();
    let lvl = md.level.first().copied().unwrap_or(-60.0).max(-60.0);
    let gr = md.gr.clamp(0.0, 40.0);
    let thresh = pv(ins, "threshold", -30.0);
    let max_red = pv(ins, "range", 10.0);

    let top_y = r.min.y + 44.0;
    let bot_y = r.max.y - 12.0;
    let mh = bot_y - top_y;
    let col_w = w * 0.5;

    // Headers
    p.text(pos2(r.min.x + col_w * 0.5, r.min.y + 14.0), Align2::CENTER_CENTER, "DETECTION", regular(10.5), TEXT_MUTED);
    p.text(pos2(r.min.x + col_w * 1.5, r.min.y + 14.0), Align2::CENTER_CENTER, "REDUCTION", regular(10.5), TEXT_MUTED);
    p.text(pos2(r.min.x + col_w * 0.62, r.min.y + 30.0), Align2::CENTER_CENTER, format!("{thresh:.1}"), mono(9.5), CYAN);
    p.text(pos2(r.min.x + col_w * 1.62, r.min.y + 30.0), Align2::CENTER_CENTER, format!("{gr:.1}"), mono(9.5), CYAN);

    // Detection scale (+6 .. -60)
    let det_y = |db: f32| bot_y - (((db + 60.0) / 66.0).clamp(0.0, 1.0)) * mh;
    let dx0 = r.min.x + 28.0;
    let dx1 = r.min.x + col_w - 14.0;
    p.rect_filled(Rect::from_min_max(pos2(dx0, top_y), pos2(dx1, bot_y)), 1.0, Color32::from_rgb(10, 18, 28));
    for &db in &[6.0f32, 0.0, -6.0, -12.0, -24.0, -40.0, -60.0] {
        let y = det_y(db);
        p.line_segment([pos2(dx0, y), pos2(dx1, y)], Stroke::new(0.8, if db == 0.0 { GRID_ZERO } else { GRID_LINE }));
        p.text(pos2(dx0 - 4.0, y), Align2::RIGHT_CENTER, format!("{db:.0}"), mono(8.0), TEXT_MUTED.gamma_multiply(0.8));
    }
    let ly = det_y(lvl);
    if ly < bot_y - 0.5 {
        p.rect_filled(Rect::from_min_max(pos2(dx0 + 2.0, ly), pos2(dx1 - 2.0, bot_y)), 1.0, MINT);
    }
    let ty = det_y(thresh);
    p.line_segment([pos2(dx0 - 2.0, ty), pos2(dx1 + 4.0, ty)], Stroke::new(1.8, CYAN));

    // Reduction scale (0 .. 40 downward)
    let red_y = |db: f32| top_y + ((db / 40.0).clamp(0.0, 1.0)) * mh;
    let rx0 = r.min.x + col_w + 26.0;
    let rx1 = r.max.x - 14.0;
    p.rect_filled(Rect::from_min_max(pos2(rx0, top_y), pos2(rx1, bot_y)), 1.0, Color32::from_rgb(10, 18, 28));
    for &db in &[0.0f32, 5.0, 10.0, 15.0, 20.0, 30.0, 40.0] {
        let y = red_y(db);
        p.line_segment([pos2(rx0, y), pos2(rx1, y)], Stroke::new(0.8, if db == 0.0 { GRID_ZERO } else { GRID_LINE }));
        p.text(pos2(rx0 - 4.0, y), Align2::RIGHT_CENTER, format!("{db:.0}"), mono(8.0), TEXT_MUTED.gamma_multiply(0.8));
    }
    if gr > 0.05 {
        p.rect_filled(Rect::from_min_max(pos2(rx0 + 2.0, top_y), pos2(rx1 - 2.0, red_y(gr))), 1.0, AMBER);
    }
    let my = red_y(max_red);
    p.line_segment([pos2(rx0 - 2.0, my), pos2(rx1 + 4.0, my)], Stroke::new(1.8, CYAN));
}

// =================================================================================================
// 3. CLIP DISTORTION
// =================================================================================================

/// Renders the Logic-style Clip Distortion window (`clip_distortion`).
pub fn show_clip_distortion(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    const LEFT_W: f32 = 104.0;
    const GRAPH_W: f32 = 256.0;
    const RIGHT_W: f32 = 316.0;
    const BODY_H: f32 = 256.0;
    let total_w = LEFT_W + GRAPH_W + RIGHT_W;

    let in_gain = pv(ins, "input_gain", 0.0);
    let drive = pv(ins, "drive", 15.0);
    let mix = pv(ins, "mix", 50.0);
    let lp_f = pv(ins, "lp_filter", 5300.0);
    let hs_f = pv(ins, "high_shelf_freq", 980.0);
    let hs_g = pv(ins, "high_shelf_gain", 0.0);
    let out_gain = pv(ins, "output_gain", 0.0);

    egui::Frame::new().fill(FOOTER_BG).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(0)).show(ui, |ui| {
        ui.set_max_width(total_w);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // Left Column: Input Gain + Drive
            egui::Frame::new().fill(CTRL_BG).inner_margin(egui::Margin::symmetric(8, 12)).show(ui, |ui| {
                ui.set_min_size(vec2(LEFT_W - 16.0, BODY_H - 24.0));
                ui.set_max_size(vec2(LEFT_W - 16.0, BODY_H - 24.0));
                ui.vertical(|ui| {
                    if let Some(v) = mint_dial(
                        ui,
                        DialCfg {
                            title: "Input Gain",
                            val: in_gain,
                            min: -30.0,
                            max: 30.0,
                            default: 0.0,
                            log: false,
                            bipolar: true,
                            size: 48.0,
                            min_lbl: "-30",
                            max_lbl: "30",
                            val_text: format!("{in_gain:+.1} dB"),
                        },
                    ) {
                        set_p(app, tid, slot, "input_gain", v);
                    }
                    ui.add_space(10.0);
                    if let Some(v) = mint_dial(
                        ui,
                        DialCfg {
                            title: "Drive",
                            val: drive,
                            min: 0.0,
                            max: 50.0,
                            default: 15.0,
                            log: false,
                            bipolar: false,
                            size: 48.0,
                            min_lbl: "0",
                            max_lbl: "50",
                            val_text: format!("{drive:.1} dB"),
                        },
                    ) {
                        set_p(app, tid, slot, "drive", v);
                    }
                });
            });

            // Center Interactive Transfer Curve + Tone/Clip Filter Graph
            clip_dist_graph(app, ui, tid, slot, ins, GRAPH_W, BODY_H);

            // Right Panel: Mix/LP Filter, High Shelving/Gain, Output Gain
            egui::Frame::new().fill(CTRL_BG).inner_margin(egui::Margin::symmetric(10, 12)).show(ui, |ui| {
                ui.set_min_size(vec2(RIGHT_W - 20.0, BODY_H - 24.0));
                ui.set_max_size(vec2(RIGHT_W - 20.0, BODY_H - 24.0));
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.vertical(|ui| {
                        if let Some(v) = mint_dial(
                            ui,
                            DialCfg {
                                title: "Mix",
                                val: mix,
                                min: 0.0,
                                max: 100.0,
                                default: 50.0,
                                log: false,
                                bipolar: false,
                                size: 48.0,
                                min_lbl: "",
                                max_lbl: "",
                                val_text: format!("{mix:.0} %"),
                            },
                        ) {
                            set_p(app, tid, slot, "mix", v);
                        }
                        ui.add_space(10.0);
                        if let Some(v) = mint_dial(
                            ui,
                            DialCfg {
                                title: "LP Filter",
                                val: lp_f,
                                min: 20.0,
                                max: 20000.0,
                                default: 5300.0,
                                log: true,
                                bipolar: false,
                                size: 48.0,
                                min_lbl: "20",
                                max_lbl: "20k",
                                val_text: format!("{lp_f:.0} Hz"),
                            },
                        ) {
                            set_p(app, tid, slot, "lp_filter", v);
                        }
                    });
                    ui.vertical(|ui| {
                        if let Some(v) = mint_dial(
                            ui,
                            DialCfg {
                                title: "High Shelving",
                                val: hs_f,
                                min: 20.0,
                                max: 20000.0,
                                default: 980.0,
                                log: true,
                                bipolar: false,
                                size: 48.0,
                                min_lbl: "20",
                                max_lbl: "20k",
                                val_text: format!("{hs_f:.0} Hz"),
                            },
                        ) {
                            set_p(app, tid, slot, "high_shelf_freq", v);
                        }
                        ui.add_space(10.0);
                        if let Some(v) = mint_dial(
                            ui,
                            DialCfg {
                                title: "Gain",
                                val: hs_g,
                                min: -30.0,
                                max: 30.0,
                                default: 0.0,
                                log: false,
                                bipolar: true,
                                size: 48.0,
                                min_lbl: "-30",
                                max_lbl: "30",
                                val_text: format!("{hs_g:+.1} dB"),
                            },
                        ) {
                            set_p(app, tid, slot, "high_shelf_gain", v);
                        }
                    });
                    ui.vertical(|ui| {
                        ui.add_space(46.0);
                        if let Some(v) = mint_dial(
                            ui,
                            DialCfg {
                                title: "Output Gain",
                                val: out_gain,
                                min: -30.0,
                                max: 30.0,
                                default: 0.0,
                                log: false,
                                bipolar: true,
                                size: 52.0,
                                min_lbl: "-30",
                                max_lbl: "30",
                                val_text: format!("{out_gain:+.1} dB"),
                            },
                        ) {
                            set_p(app, tid, slot, "output_gain", v);
                        }
                    });
                });
            });
        });
        footer_bar(ui, total_w, "Clip Distortion");
    });
}

fn clip_dist_graph(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert, w: f32, h: f32) {
    let sr = app.engine.session().sample_rate.hz() as f32;
    let tone = pv(ins, "tone", 170.0);
    let cfilt = pv(ins, "clip_filter", 4400.0);
    let drive_db = pv(ins, "drive", 15.0);
    let sym = pv(ins, "symmetry", 0.0);

    let (outer, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
    let p = ui.painter_at(outer);
    p.rect_filled(outer, 0.0, METER_BG);

    // Header labels
    p.text(pos2(outer.min.x + 8.0, outer.min.y + 12.0), Align2::LEFT_CENTER, format!("Tone: {tone:.0} Hz"), mono(10.0), CYAN);
    p.text(pos2(outer.max.x - 8.0, outer.min.y + 12.0), Align2::RIGHT_CENTER, format!("Clip Filter: {cfilt:.0} Hz"), mono(10.0), CYAN);
    p.text(pos2(outer.max.x - 8.0, outer.max.y - 10.0), Align2::RIGHT_CENTER, format!("Symmetry: {sym:.0} %"), mono(10.0), TEXT_MUTED);

    let r = Rect::from_min_max(pos2(outer.min.x + 8.0, outer.min.y + 26.0), pos2(outer.max.x - 8.0, outer.max.y - 22.0));
    for i in 0..=8 {
        let x = r.min.x + r.width() * (i as f32 / 8.0);
        let y = r.min.y + r.height() * (i as f32 / 8.0);
        p.line_segment([pos2(x, r.min.y), pos2(x, r.max.y)], Stroke::new(0.7, GRID_LINE));
        p.line_segment([pos2(r.min.x, y), pos2(r.max.x, y)], Stroke::new(0.7, if i == 4 { GRID_ZERO } else { GRID_LINE }));
    }

    let x_of_f = |f: f32| {
        let t = ((f.clamp(20.0, 20000.0).ln() - 20.0f32.ln()) / (20000.0f32.ln() - 20.0f32.ln())).clamp(0.0, 1.0);
        r.min.x + t * r.width()
    };
    let f_of_x = |x: f32| {
        let t = ((x - r.min.x) / r.width().max(1.0)).clamp(0.0, 1.0);
        (20.0f32.ln() + t * (20000.0f32.ln() - 20.0f32.ln())).exp()
    };

    // Blue Tone HPF + Clip Filter LPF response curve
    let hp = Coeffs::design(FilterType::HighPass, tone, std::f32::consts::FRAC_1_SQRT_2, 0.0, sr);
    let lp = Coeffs::design(FilterType::LowPass, cfilt, std::f32::consts::FRAC_1_SQRT_2, 0.0, sr);
    let filt_pts: Vec<Pos2> = (0..=80)
        .map(|i| {
            let x = r.min.x + r.width() * (i as f32 / 80.0);
            let f = f_of_x(x);
            let db = (hp.magnitude_db(f, sr) + lp.magnitude_db(f, sr)).clamp(-24.0, 3.0);
            let y = r.min.y + ((3.0 - db) / 27.0) * r.height();
            pos2(x, y)
        })
        .collect();
    p.add(Shape::line(filt_pts, Stroke::new(1.4, CYAN)));

    // Tone & Clip Filter vertical guides + cyan dots
    let tx = x_of_f(tone);
    let cx = x_of_f(cfilt);
    p.line_segment([pos2(tx, r.min.y), pos2(tx, r.max.y)], Stroke::new(1.0, CYAN.gamma_multiply(0.55)));
    p.line_segment([pos2(cx, r.min.y), pos2(cx, r.max.y)], Stroke::new(1.0, CYAN.gamma_multiply(0.55)));
    let tone_dot = pos2(tx, r.min.y + 4.0);
    let clip_dot = pos2(cx, r.min.y + 4.0);
    p.circle_filled(tone_dot, 3.5, CYAN);
    p.circle_filled(clip_dot, 3.5, CYAN);

    // Green asymmetric waveshaper transfer curve
    let drv_lin = soundcraft_dsp::db_to_gain(drive_db);
    let sym_n = (sym / 100.0).clamp(-1.0, 1.0);
    let shape_pts: Vec<Pos2> = (0..=96)
        .map(|i| {
            let t = i as f32 / 96.0;
            let x_in = t * 2.0 - 1.0;
            let y_out = clip_shape(x_in, drv_lin, sym_n);
            pos2(r.min.x + t * r.width(), r.center().y - y_out * (r.height() * 0.44))
        })
        .collect();
    p.add(Shape::line(shape_pts, Stroke::new(1.7, MINT)));

    let sym_dot = pos2(r.center().x + sym_n * r.width() * 0.35, r.center().y);
    p.circle_filled(sym_dot, 4.0, MINT);

    // Interactive drag: nearest of Tone dot, Clip Filter dot, or Symmetry center dot
    if resp.dragged()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let dt = pos.distance(tone_dot);
        let dc = pos.distance(clip_dot);
        let ds = pos.distance(sym_dot);
        if dt <= dc && dt <= ds {
            set_p(app, tid, slot, "tone", f_of_x(pos.x).clamp(20.0, 20000.0));
        } else if dc <= ds {
            set_p(app, tid, slot, "clip_filter", f_of_x(pos.x).clamp(20.0, 20000.0));
        } else {
            let next_sym = (((pos.x - r.center().x) / (r.width() * 0.35)).clamp(-1.0, 1.0)) * 100.0;
            set_p(app, tid, slot, "symmetry", next_sym);
        }
    }
}
