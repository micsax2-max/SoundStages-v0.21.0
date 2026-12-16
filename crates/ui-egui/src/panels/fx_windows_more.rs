//! Logic-style custom UIs for `Echo`, `Tremolo`, and `Enveloper`.

use crate::SoundApp;
use crate::theme::{bold, mono};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_dsp::plugins::logic_fx::tremolo_wave;
use soundcraft_model::{Insert, TrackId};

pub const ECHO: &str = "echo";
pub const TREMOLO: &str = "tremolo";
pub const ENVELOPER: &str = "enveloper";

const METER_BG: Color32 = Color32::from_rgb(13, 23, 35);
const CTRL_BG: Color32 = Color32::from_rgb(31, 50, 72);
const STEEL_BG: Color32 = Color32::from_rgb(84, 100, 118);
const STEEL_WELL: Color32 = Color32::from_rgb(34, 42, 52);
const FOOTER_BG: Color32 = Color32::from_rgb(24, 26, 30);
const GRID_LINE: Color32 = Color32::from_rgb(28, 44, 62);
const MINT: Color32 = Color32::from_rgb(142, 240, 156);
const CYAN: Color32 = Color32::from_rgb(112, 198, 242);
const TEXT_MUTED: Color32 = Color32::from_rgb(148, 166, 186);
const DIAL_CAP: Color32 = Color32::from_rgb(44, 58, 74);
const DIAL_RING_BG: Color32 = Color32::from_rgb(14, 22, 32);
const PILL_BG: Color32 = Color32::from_rgb(44, 62, 82);

const ECHO_NOTES: &[&str] = &["1/16", "1/8T", "1/8", "1/8D", "1/4T", "1/4", "1/4D", "1/2", "1/1"];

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

struct RingDial<'a> {
    title: &'a str,
    val_text: String,
    val: f32,
    min: f32,
    max: f32,
    default: f32,
    log: bool,
    size: f32,
    accent: Color32,
}

fn ring_dial(ui: &mut Ui, d: RingDial<'_>) -> Option<f32> {
    let mut out = None;
    ui.vertical(|ui| {
        ui.set_width((d.size + 30.0).max(84.0));
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            if !d.title.is_empty() {
                ui.label(RichText::new(d.title).size(11.0).color(TEXT_MUTED));
            }
            if !d.val_text.is_empty() {
                ui.label(RichText::new(&d.val_text).size(13.0).color(d.accent));
            }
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
            p.add(Shape::line(bg, Stroke::new(3.8, DIAL_RING_BG)));

            let active = ((n * steps as f32).round() as usize).max(1);
            if n > 0.004 {
                let fg: Vec<Pos2> = (0..=active)
                    .map(|i| {
                        let a = start_a + sweep * (n * (i as f32 / active as f32));
                        pos2(c.x + a.cos() * r, c.y + a.sin() * r)
                    })
                    .collect();
                p.add(Shape::line(fg, Stroke::new(4.0, d.accent)));
            }
            p.circle_filled(c, r - 4.0, DIAL_CAP);
            let ang = start_a + sweep * n;
            p.line_segment([c, pos2(c.x + ang.cos() * (r - 5.5), c.y + ang.sin() * (r - 5.5))], Stroke::new(1.7, d.accent));
        });
    });
    out
}

fn h_bar_slider(ui: &mut Ui, w: f32, val: f32, range: std::ops::RangeInclusive<f32>, default: f32, bipolar: bool, col: Color32) -> Option<f32> {
    let (min, max) = (*range.start(), *range.end());
    let (r, resp) = ui.allocate_exact_size(vec2(w, 16.0), Sense::click_and_drag());
    let mut out = None;
    if resp.double_clicked() {
        out = Some(default);
    } else if (resp.dragged() || resp.clicked())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let t = ((pos.x - r.min.x) / r.width().max(1.0)).clamp(0.0, 1.0);
        out = Some(min + t * (max - min));
    }
    let v = out.unwrap_or(val).clamp(min, max);
    let n = ((v - min) / (max - min).max(1e-6)).clamp(0.0, 1.0);
    let p = ui.painter_at(r);
    let cy = r.center().y;
    p.line_segment([pos2(r.min.x, cy), pos2(r.max.x, cy)], Stroke::new(2.2, DIAL_RING_BG));
    let x_val = r.min.x + n * r.width();
    let x_start = if bipolar { r.center().x } else { r.min.x };
    p.line_segment([pos2(x_start, cy), pos2(x_val, cy)], Stroke::new(3.5, col));
    let thumb = Rect::from_center_size(pos2(x_val, cy), vec2(6.0, 12.0));
    p.rect_filled(thumb, 1.5, Color32::from_rgb(180, 196, 212));
    out
}

fn v_bar_slider(ui: &mut Ui, h: f32, val: f32, min: f32, max: f32, default: f32, fill_col: Color32) -> Option<f32> {
    let (r, resp) = ui.allocate_exact_size(vec2(26.0, h), Sense::click_and_drag());
    let mut out = None;
    if resp.double_clicked() {
        out = Some(default);
    } else if (resp.dragged() || resp.clicked())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let t = ((r.max.y - pos.y) / r.height().max(1.0)).clamp(0.0, 1.0);
        out = Some(min + t * (max - min));
    }
    let v = out.unwrap_or(val).clamp(min, max);
    let n = ((v - min) / (max - min).max(1e-6)).clamp(0.0, 1.0);
    let p = ui.painter_at(r);
    let cx = r.center().x;
    p.line_segment([pos2(cx, r.min.y), pos2(cx, r.max.y)], Stroke::new(3.0, DIAL_RING_BG));
    let y_val = r.max.y - n * r.height();
    p.line_segment([pos2(cx, r.max.y), pos2(cx, y_val)], Stroke::new(3.5, fill_col));
    let thumb = Rect::from_center_size(pos2(cx, y_val), vec2(18.0, 6.0));
    p.rect_filled(thumb, 1.5, Color32::from_rgb(160, 178, 196));
    out
}

// =================================================================================================
// 1. ECHO
// =================================================================================================

/// Renders the Logic-style Echo window (`echo`).
pub fn show_echo(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    const W: f32 = 428.0;
    const BODY_H: f32 = 246.0;
    let note_i = (pv(ins, "note", 2.0).round() as usize).min(ECHO_NOTES.len() - 1);
    let fb = pv(ins, "feedback", 50.0);
    let color = pv(ins, "color", 0.0);
    let dry = pv(ins, "dry", 100.0);
    let wet = pv(ins, "wet", 25.0);

    egui::Frame::new().fill(FOOTER_BG).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(0)).show(ui, |ui| {
        ui.set_max_width(W);
        egui::Frame::new().fill(CTRL_BG).inner_margin(egui::Margin::symmetric(16, 14)).show(ui, |ui| {
            ui.set_min_size(vec2(W - 32.0, BODY_H - 28.0));
            ui.set_max_size(vec2(W - 32.0, BODY_H - 28.0));
            ui.horizontal_top(|ui| {
                // Left section: Note dial (:2 / x2), Feedback dial, Color slider
                ui.vertical(|ui| {
                    ui.set_width(240.0);
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            if let Some(v) = ring_dial(
                                ui,
                                RingDial {
                                    title: "Note",
                                    val_text: ECHO_NOTES[note_i].to_string(),
                                    val: note_i as f32,
                                    min: 0.0,
                                    max: (ECHO_NOTES.len() - 1) as f32,
                                    default: 2.0,
                                    log: false,
                                    size: 62.0,
                                    accent: MINT,
                                },
                            ) {
                                set_p(app, tid, slot, "note", v.round());
                            }
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.add_space(10.0);
                                if ui.add(egui::Button::new(RichText::new(": 2").size(10.5).color(TEXT_MUTED)).fill(PILL_BG)).clicked() {
                                    set_p(app, tid, slot, "note", note_i.saturating_sub(2) as f32);
                                }
                                if ui.add(egui::Button::new(RichText::new("x 2").size(10.5).color(TEXT_MUTED)).fill(PILL_BG)).clicked() {
                                    set_p(app, tid, slot, "note", (note_i + 2).min(ECHO_NOTES.len() - 1) as f32);
                                }
                            });
                        });
                        ui.add_space(16.0);
                        ui.vertical(|ui| {
                            ui.add_space(12.0);
                            if let Some(v) = ring_dial(
                                ui,
                                RingDial {
                                    title: "Feedback",
                                    val_text: format!("{fb:.0} %"),
                                    val: fb,
                                    min: 0.0,
                                    max: 98.0,
                                    default: 50.0,
                                    log: false,
                                    size: 56.0,
                                    accent: MINT,
                                },
                            ) {
                                set_p(app, tid, slot, "feedback", v);
                            }
                        });
                    });
                    ui.add_space(18.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Color").size(11.0).color(TEXT_MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("{color:.0}")).size(12.5).color(MINT));
                        });
                    });
                    if let Some(v) = h_bar_slider(ui, 224.0, color, -100.0..=100.0, 0.0, true, MINT) {
                        set_p(app, tid, slot, "color", v);
                    }
                });

                v_divider(ui, 210.0);
                ui.add_space(10.0);

                // Right section: Vertical Dry & Wet sliders
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 18.0;
                    ui.vertical(|ui| {
                        ui.set_width(54.0);
                        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                            ui.label(RichText::new("Dry").size(11.0).color(TEXT_MUTED));
                            ui.label(RichText::new(format!("{dry:.0} %")).size(12.5).color(MINT));
                            ui.add_space(6.0);
                            if let Some(v) = v_bar_slider(ui, 150.0, dry, 0.0, 100.0, 100.0, MINT) {
                                set_p(app, tid, slot, "dry", v);
                            }
                        });
                    });
                    ui.vertical(|ui| {
                        ui.set_width(54.0);
                        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                            ui.label(RichText::new("Wet").size(11.0).color(TEXT_MUTED));
                            ui.label(RichText::new(format!("{wet:.0} %")).size(12.5).color(MINT));
                            ui.add_space(6.0);
                            if let Some(v) = v_bar_slider(ui, 150.0, wet, 0.0, 100.0, 25.0, MINT) {
                                set_p(app, tid, slot, "wet", v);
                            }
                        });
                    });
                });
            });
        });
        footer_bar(ui, W, "Echo");
    });
}

// =================================================================================================
// 2. TREMOLO
// =================================================================================================

/// Renders the Logic-style Tremolo window (`tremolo`).
pub fn show_tremolo(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    const LEFT_W: f32 = 224.0;
    const GRAPH_W: f32 = 358.0;
    const BODY_H: f32 = 232.0;
    let total_w = LEFT_W + GRAPH_W;

    let rate = pv(ins, "rate", 2.0);
    let depth = pv(ins, "depth", 100.0);
    let smooth = pv(ins, "smoothing", 100.0);
    let sync = pv(ins, "sync", 1.0) >= 0.5;
    let rate_lbl = if sync {
        if rate < 0.75 {
            "1/2".to_string()
        } else if rate < 1.5 {
            "1/4".to_string()
        } else if rate < 3.5 {
            "1/8".to_string()
        } else {
            "1/16".to_string()
        }
    } else {
        format!("{rate:.2} Hz")
    };

    egui::Frame::new().fill(FOOTER_BG).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(0)).show(ui, |ui| {
        ui.set_max_width(total_w);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // Left Slate-Blue Panel
            egui::Frame::new().fill(CTRL_BG).inner_margin(egui::Margin::symmetric(12, 16)).show(ui, |ui| {
                ui.set_min_size(vec2(LEFT_W - 24.0, BODY_H - 32.0));
                ui.set_max_size(vec2(LEFT_W - 24.0, BODY_H - 32.0));
                ui.horizontal_top(|ui| {
                    let s_lbl = if sync { "Sync" } else { "Hz" };
                    let s_col = if sync { MINT } else { TEXT_MUTED };
                    if ui.add(egui::Button::new(RichText::new(s_lbl).size(10.0).color(s_col)).fill(PILL_BG)).clicked() {
                        set_p(app, tid, slot, "sync", if sync { 0.0 } else { 1.0 });
                    }
                    if let Some(v) = ring_dial(
                        ui,
                        RingDial {
                            title: "Rate",
                            val_text: rate_lbl,
                            val: rate,
                            min: 0.1,
                            max: 20.0,
                            default: 2.0,
                            log: true,
                            size: 50.0,
                            accent: MINT,
                        },
                    ) {
                        set_p(app, tid, slot, "rate", v);
                    }
                    if let Some(v) = ring_dial(
                        ui,
                        RingDial {
                            title: "Depth",
                            val_text: format!("{depth:.0} %"),
                            val: depth,
                            min: 0.0,
                            max: 100.0,
                            default: 100.0,
                            log: false,
                            size: 50.0,
                            accent: MINT,
                        },
                    ) {
                        set_p(app, tid, slot, "depth", v);
                    }
                });
                ui.add_space(26.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Smoothing").size(11.0).color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("{smooth:.0} %")).size(12.5).color(MINT));
                    });
                });
                if let Some(v) = h_bar_slider(ui, LEFT_W - 28.0, smooth, 0.0..=100.0, 100.0, false, MINT) {
                    set_p(app, tid, slot, "smoothing", v);
                }
            });

            // Right Deep-Navy Dual L/R Waveform Display
            tremolo_graph(app, ui, tid, slot, ins, GRAPH_W, BODY_H);
        });
        footer_bar(ui, total_w, "Tremolo");
    });
}

fn tremolo_graph(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert, w: f32, h: f32) {
    let smooth = (pv(ins, "smoothing", 100.0) / 100.0).clamp(0.0, 1.0);
    let sym = pv(ins, "symmetry", 50.0);
    let phase = pv(ins, "phase", 180.0);
    let offset = pv(ins, "offset", 0.0);
    let depth = (pv(ins, "depth", 100.0) / 100.0).clamp(0.0, 1.0);

    let (outer, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
    let p = ui.painter_at(outer);
    p.rect_filled(outer, 0.0, METER_BG);

    p.text(pos2(outer.min.x + 10.0, outer.min.y + 12.0), Align2::LEFT_CENTER, format!("Offset: {offset:.0} deg"), mono(10.0), MINT);
    p.text(pos2(outer.max.x - 10.0, outer.min.y + 12.0), Align2::RIGHT_CENTER, format!("Symmetry: {sym:.0} %"), mono(10.0), MINT);
    p.text(pos2(outer.max.x - 10.0, outer.max.y - 10.0), Align2::RIGHT_CENTER, format!("Phase: {phase:.0} deg"), mono(10.0), CYAN);

    let r = Rect::from_min_max(pos2(outer.min.x + 12.0, outer.min.y + 28.0), pos2(outer.max.x - 12.0, outer.max.y - 22.0));
    for i in 0..=8 {
        let x = r.min.x + r.width() * (i as f32 / 8.0);
        p.line_segment([pos2(x, r.min.y), pos2(x, r.max.y)], Stroke::new(0.7, GRID_LINE));
    }
    let top_lane = Rect::from_min_max(r.min, pos2(r.max.x, r.center().y - 6.0));
    let bot_lane = Rect::from_min_max(pos2(r.min.x, r.center().y + 6.0), r.max);

    let draw_lane = |lane: Rect, ph_deg: f32, col: Color32| {
        let pts: Vec<Pos2> = (0..=120)
            .map(|i| {
                let x_norm = i as f32 / 120.0;
                let t = x_norm * 2.0 + (offset + ph_deg) / 360.0;
                let wv = 1.0 - depth * (1.0 - tremolo_wave(t, sym / 100.0, smooth));
                pos2(lane.min.x + x_norm * lane.width(), lane.max.y - wv * lane.height())
            })
            .collect();
        let fill = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 36);
        for win in pts.windows(2) {
            p.add(Shape::convex_polygon(vec![pos2(win[0].x, lane.max.y), win[0], win[1], pos2(win[1].x, lane.max.y)], fill, Stroke::NONE));
        }
        p.add(Shape::line(pts, Stroke::new(1.6, col)));
    };
    draw_lane(top_lane, 0.0, MINT);
    draw_lane(bot_lane, phase, CYAN);

    // Draggable handles: top lane = Symmetry, bottom lane = Phase
    let sym_x = top_lane.min.x + (sym / 100.0) * (top_lane.width() * 0.5);
    let ph_x = bot_lane.min.x + (((phase + 180.0) / 360.0).clamp(0.0, 1.0)) * bot_lane.width();
    p.circle_filled(pos2(sym_x, top_lane.min.y + 4.0), 4.0, MINT);
    p.circle_filled(pos2(ph_x, bot_lane.max.y - 4.0), 4.0, CYAN);

    if resp.dragged()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        if pos.y < r.center().y {
            let s = (((pos.x - top_lane.min.x) / (top_lane.width() * 0.5)).clamp(0.05, 0.95)) * 100.0;
            set_p(app, tid, slot, "symmetry", s);
        } else {
            let ph = (((pos.x - bot_lane.min.x) / bot_lane.width()).clamp(0.0, 1.0)) * 360.0 - 180.0;
            set_p(app, tid, slot, "phase", ph);
        }
    }
}

// =================================================================================================
// 3. ENVELOPER
// =================================================================================================

/// Renders the classic steel-blue Logic-style Enveloper window (`enveloper`).
pub fn show_enveloper(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    const W: f32 = 476.0;
    const BODY_H: f32 = 248.0;

    let thresh = pv(ins, "threshold", -40.0);
    let atk_g = pv(ins, "attack_gain", 0.0);
    let atk_t = pv(ins, "attack_time", 20.0);
    let rel_t = pv(ins, "release_time", 200.0);
    let rel_g = pv(ins, "release_gain", 0.0);
    let la = pv(ins, "lookahead", 1.0);
    let out_db = pv(ins, "output_gain", 0.0);

    egui::Frame::new().fill(FOOTER_BG).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(0)).show(ui, |ui| {
        ui.set_max_width(W);
        egui::Frame::new().fill(STEEL_BG).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            ui.set_min_size(vec2(W - 16.0, BODY_H - 16.0));
            ui.set_max_size(vec2(W - 16.0, BODY_H - 16.0));
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                // Left bay: Threshold + Attack Gain vertical sliders & Lookahead horizontal slider
                ui.vertical(|ui| {
                    ui.set_width(136.0);
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(64.0);
                            ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                                ui.label(RichText::new("Threshold").size(10.5).color(Color32::from_rgb(220, 228, 236)));
                                if let Some(v) = v_bar_slider(ui, 126.0, thresh, -100.0, 0.0, -40.0, CYAN) {
                                    set_p(app, tid, slot, "threshold", v);
                                }
                                lcd_box(ui, 56.0, &format!("{thresh:.0}dB"));
                            });
                        });
                        ui.vertical(|ui| {
                            ui.set_width(64.0);
                            ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                                ui.label(RichText::new("Gain").size(10.5).color(Color32::from_rgb(220, 228, 236)));
                                if let Some(v) = v_bar_slider(ui, 126.0, atk_g, -100.0, 100.0, 0.0, CYAN) {
                                    set_p(app, tid, slot, "attack_gain", v);
                                }
                                lcd_box(ui, 56.0, &format!("{atk_g:+.0}%"));
                            });
                        });
                    });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Lookahead").size(10.0).color(Color32::from_rgb(220, 228, 236)));
                        lcd_box(ui, 48.0, &format!("{la:.0}ms"));
                    });
                    if let Some(v) = h_bar_slider(ui, 126.0, la, 0.0..=20.0, 1.0, false, CYAN) {
                        set_p(app, tid, slot, "lookahead", v);
                    }
                });

                // Center bay: Attack / Release Contour Display + Twin Cyan Time Knobs
                ui.vertical(|ui| {
                    ui.set_width(184.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Attack").size(10.5).color(Color32::from_rgb(220, 228, 236)));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new("Release").size(10.5).color(Color32::from_rgb(220, 228, 236)));
                        });
                    });
                    draw_enveloper_contour(ui, 180.0, 82.0, atk_g, atk_t, rel_t, rel_g);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            if let Some(v) = ring_dial(
                                ui,
                                RingDial {
                                    title: "Time",
                                    val_text: String::new(),
                                    val: atk_t,
                                    min: 1.0,
                                    max: 200.0,
                                    default: 20.0,
                                    log: true,
                                    size: 52.0,
                                    accent: CYAN,
                                },
                            ) {
                                set_p(app, tid, slot, "attack_time", v);
                            }
                            lcd_box(ui, 72.0, &format!("{atk_t:.1}ms"));
                        });
                        ui.vertical(|ui| {
                            if let Some(v) = ring_dial(
                                ui,
                                RingDial {
                                    title: "Time",
                                    val_text: String::new(),
                                    val: rel_t,
                                    min: 5.0,
                                    max: 2000.0,
                                    default: 200.0,
                                    log: true,
                                    size: 52.0,
                                    accent: CYAN,
                                },
                            ) {
                                set_p(app, tid, slot, "release_time", v);
                            }
                            lcd_box(ui, 72.0, &format!("{rel_t:.1}ms"));
                        });
                    });
                });

                // Right bay: Release Gain & Out Level vertical sliders
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(62.0);
                        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                            ui.label(RichText::new("Gain").size(10.5).color(Color32::from_rgb(220, 228, 236)));
                            if let Some(v) = v_bar_slider(ui, 126.0, rel_g, -100.0, 100.0, 0.0, CYAN) {
                                set_p(app, tid, slot, "release_gain", v);
                            }
                            lcd_box(ui, 56.0, &format!("{rel_g:+.0}%"));
                        });
                    });
                    ui.vertical(|ui| {
                        ui.set_width(62.0);
                        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                            ui.label(RichText::new("Out Level").size(10.5).color(Color32::from_rgb(220, 228, 236)));
                            if let Some(v) = v_bar_slider(ui, 126.0, out_db, -24.0, 24.0, 0.0, CYAN) {
                                set_p(app, tid, slot, "output_gain", v);
                            }
                            lcd_box(ui, 56.0, &format!("{out_db:+.0}dB"));
                        });
                    });
                });
            });
        });
        footer_bar(ui, W, "Enveloper");
    });
}

fn lcd_box(ui: &mut Ui, w: f32, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(w, 16.0), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 2.0, STEEL_WELL);
    p.rect_stroke(r, 2.0, Stroke::new(1.0, Color32::from_rgb(24, 30, 38)), StrokeKind::Inside);
    p.text(r.center(), Align2::CENTER_CENTER, text, mono(9.5), CYAN);
}

fn draw_enveloper_contour(ui: &mut Ui, w: f32, h: f32, atk_g: f32, atk_t: f32, rel_t: f32, rel_g: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 3.0, STEEL_WELL);
    p.rect_stroke(r, 3.0, Stroke::new(1.0, Color32::from_rgb(22, 28, 36)), StrokeKind::Inside);

    let mid_y = r.center().y + 4.0;
    let atk_y = (mid_y - (atk_g / 100.0) * (h * 0.34) - 10.0).clamp(r.min.y + 6.0, r.max.y - 6.0);
    let rel_y = (mid_y - (rel_g / 100.0) * (h * 0.28)).clamp(r.min.y + 6.0, r.max.y - 6.0);
    let x0 = r.min.x + 4.0;
    let x1 = x0 + 14.0;
    let x2 = x1 + 36.0 + (atk_t / 200.0).clamp(0.0, 1.0) * 44.0;
    let x3 = (x2 + 18.0 + (rel_t / 2000.0).clamp(0.0, 1.0) * 44.0).min(r.max.x - 16.0);
    let x4 = r.max.x - 4.0;
    let pts = vec![pos2(x0, mid_y), pos2(x1, mid_y), pos2(x1, atk_y), pos2(x2, atk_y), pos2(x3, rel_y), pos2(x4, rel_y)];
    let fill = Color32::from_rgba_unmultiplied(100, 175, 215, 72);
    for win in pts.windows(2) {
        p.add(Shape::convex_polygon(vec![pos2(win[0].x, r.max.y - 2.0), win[0], win[1], pos2(win[1].x, r.max.y - 2.0)], fill, Stroke::NONE));
    }
    p.add(Shape::line(pts, Stroke::new(2.0, CYAN)));
}

fn v_divider(ui: &mut Ui, height: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(6.0, height), Sense::hover());
    ui.painter_at(r).line_segment([pos2(r.center().x, r.min.y), pos2(r.center().x, r.max.y)], Stroke::new(1.0, Color32::from_rgb(50, 68, 88)));
}
