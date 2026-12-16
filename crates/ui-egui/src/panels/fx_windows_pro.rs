//! Logic-style custom UIs for `Noise Gate`, `Room Simulator`, and `Delay Designer`.

use crate::SoundApp;
use crate::theme::{bold, mono};
use egui::{Align2, Color32, CornerRadius, Id, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_model::{Insert, TrackId};

pub const NOISE_GATE: &str = "noise_gate";
pub const ROOM_SIMULATOR: &str = "room_simulator";
pub const DELAY_DESIGNER: &str = "delay_designer";

const CTRL_BG: Color32 = Color32::from_rgb(31, 50, 72);
const FOOTER_BG: Color32 = Color32::from_rgb(24, 26, 30);
const MINT: Color32 = Color32::from_rgb(142, 240, 156);
const TEXT_MUTED: Color32 = Color32::from_rgb(148, 166, 186);
const DIAL_CAP: Color32 = Color32::from_rgb(44, 58, 74);
const DIAL_RING_BG: Color32 = Color32::from_rgb(14, 22, 32);
const PILL_BG: Color32 = Color32::from_rgb(22, 34, 48);

// Room Simulator plum & magenta palette
const PLUM_BG: Color32 = Color32::from_rgb(26, 24, 38);
const PLUM_WELL: Color32 = Color32::from_rgb(16, 15, 24);
const PLUM_CARD: Color32 = Color32::from_rgb(22, 21, 34);
const PLUM_BTN: Color32 = Color32::from_rgb(46, 44, 66);
const MAGENTA: Color32 = Color32::from_rgb(236, 46, 118);
const SILVER_KNOB: Color32 = Color32::from_rgb(162, 166, 174);

// Delay Designer silver & deep-navy palette
const METAL_BG: Color32 = Color32::from_rgb(198, 202, 208);
const METAL_DARK: Color32 = Color32::from_rgb(154, 160, 168);
const DD_SCREEN: Color32 = Color32::from_rgb(18, 42, 74);
const DD_CYAN: Color32 = Color32::from_rgb(106, 226, 246);
const DD_RED: Color32 = Color32::from_rgb(218, 66, 58);
const LCD_BG: Color32 = Color32::from_rgb(214, 228, 242);
const INK_DARK: Color32 = Color32::from_rgb(26, 34, 46);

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

struct DialSpec<'a> {
    title: &'a str,
    val_text: String,
    val: f32,
    range: std::ops::RangeInclusive<f32>,
    default: f32,
    log: bool,
    size: f32,
    accent: Color32,
    cap: Color32,
}

fn dial(ui: &mut Ui, d: DialSpec<'_>) -> Option<f32> {
    let (min, max) = (*d.range.start(), *d.range.end());
    let mut out = None;
    ui.vertical(|ui| {
        ui.set_width((d.size + 28.0).max(80.0));
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            if !d.title.is_empty() {
                ui.label(RichText::new(d.title).size(10.5).color(TEXT_MUTED));
            }
            if !d.val_text.is_empty() {
                ui.label(RichText::new(&d.val_text).size(12.5).color(d.accent));
            }
            ui.add_space(3.0);
            let (rect, resp) = ui.allocate_exact_size(vec2(d.size, d.size), Sense::click_and_drag());
            let mut val = d.val.clamp(min, max);
            let to_norm = |v: f32| -> f32 {
                if d.log && min > 0.0 {
                    ((v.max(min).ln() - min.ln()) / (max.ln() - min.ln())).clamp(0.0, 1.0)
                } else {
                    ((v - min) / (max - min).max(1e-6)).clamp(0.0, 1.0)
                }
            };
            let from_norm = |n: f32| -> f32 {
                let n = n.clamp(0.0, 1.0);
                if d.log && min > 0.0 { (min.ln() + n * (max.ln() - min.ln())).exp() } else { min + n * (max - min) }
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
            let r = d.size * 0.43;
            let start_a = std::f32::consts::FRAC_PI_4 * 3.0;
            let sweep = std::f32::consts::PI * 1.5;
            let n = to_norm(val);

            let steps = 36;
            let bg: Vec<Pos2> = (0..=steps)
                .map(|i| {
                    let a = start_a + sweep * (i as f32 / steps as f32);
                    pos2(c.x + a.cos() * r, c.y + a.sin() * r)
                })
                .collect();
            p.add(Shape::line(bg, Stroke::new(3.8, DIAL_RING_BG)));
            if n > 0.004 {
                let active = ((n * steps as f32).round() as usize).max(2);
                let fg: Vec<Pos2> = (0..=active)
                    .map(|i| {
                        let a = start_a + sweep * (n * (i as f32 / active as f32));
                        pos2(c.x + a.cos() * r, c.y + a.sin() * r)
                    })
                    .collect();
                p.add(Shape::line(fg, Stroke::new(4.0, d.accent)));
            }
            p.circle_filled(c, r - 4.0, d.cap);
            let ang = start_a + sweep * n;
            p.line_segment([c, pos2(c.x + ang.cos() * (r - 5.5), c.y + ang.sin() * (r - 5.5))], Stroke::new(1.8, d.accent));
        });
    });
    out
}

fn h_slider(ui: &mut Ui, w: f32, val: f32, range: std::ops::RangeInclusive<f32>, default: f32, log: bool, col: Color32) -> Option<f32> {
    let (min, max) = (*range.start(), *range.end());
    let (r, resp) = ui.allocate_exact_size(vec2(w, 16.0), Sense::click_and_drag());
    let to_norm = |v: f32| -> f32 {
        if log && min > 0.0 {
            ((v.max(min).ln() - min.ln()) / (max.ln() - min.ln())).clamp(0.0, 1.0)
        } else {
            ((v - min) / (max - min).max(1e-6)).clamp(0.0, 1.0)
        }
    };
    let from_norm = |n: f32| -> f32 {
        let n = n.clamp(0.0, 1.0);
        if log && min > 0.0 { (min.ln() + n * (max.ln() - min.ln())).exp() } else { min + n * (max - min) }
    };
    let mut out = None;
    if resp.double_clicked() {
        out = Some(default);
    } else if (resp.dragged() || resp.clicked())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        out = Some(from_norm((pos.x - r.min.x) / r.width().max(1.0)));
    }
    let v = out.unwrap_or(val).clamp(min, max);
    let n = to_norm(v);
    let p = ui.painter_at(r);
    let cy = r.center().y;
    p.line_segment([pos2(r.min.x, cy), pos2(r.max.x, cy)], Stroke::new(2.4, DIAL_RING_BG));
    let xv = r.min.x + n * r.width();
    p.line_segment([pos2(r.min.x, cy), pos2(xv, cy)], Stroke::new(3.4, col));
    p.rect_filled(Rect::from_center_size(pos2(xv, cy), vec2(7.0, 13.0)), 2.0, Color32::from_rgb(138, 146, 158));
    out
}

// =================================================================================================
// 1. NOISE GATE
// =================================================================================================

/// Renders the Logic-style Noise Gate window (`noise_gate`).
pub fn show_noise_gate(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    const W: f32 = 668.0;
    const BODY_H: f32 = 224.0;
    let ducker = pv(ins, "mode", 0.0) >= 0.5;
    let thresh = pv(ins, "threshold", -50.0);
    let red = pv(ins, "reduction", -100.0);
    let hyst = pv(ins, "hysteresis", -3.0);
    let atk = pv(ins, "attack", 3.0);
    let hold = pv(ins, "hold", 40.0);
    let rel = pv(ins, "release", 10.0);
    let la = pv(ins, "lookahead", 0.0);
    let lc = pv(ins, "low_cut", 20.0);
    let hc = pv(ins, "high_cut", 20000.0);
    let mon = pv(ins, "monitor", 0.0) >= 0.5;
    let gr = app.meters.get(&tid).map_or(0.0, |m| m.gr);
    let is_open = gr < 1.5;

    egui::Frame::new().fill(FOOTER_BG).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(0)).show(ui, |ui| {
        ui.set_max_width(W);
        egui::Frame::new().fill(CTRL_BG).inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| {
            ui.set_min_size(vec2(W - 28.0, BODY_H - 24.0));
            ui.set_max_size(vec2(W - 28.0, BODY_H - 24.0));
            ui.horizontal_top(|ui| {
                // Left section: Gate/Ducker + Threshold & Reduction + Hysteresis
                ui.vertical(|ui| {
                    ui.set_width(184.0);
                    ui.horizontal(|ui| {
                        ui.add_space(28.0);
                        let g_col = if !ducker { MINT } else { TEXT_MUTED };
                        let d_col = if ducker { MINT } else { TEXT_MUTED };
                        if ui
                            .add(egui::Button::new(RichText::new("Gate").size(10.5).color(g_col)).fill(if !ducker { PILL_BG } else { CTRL_BG }))
                            .clicked()
                        {
                            set_p(app, tid, slot, "mode", 0.0);
                        }
                        if ui
                            .add(egui::Button::new(RichText::new("Ducker").size(10.5).color(d_col)).fill(if ducker { PILL_BG } else { CTRL_BG }))
                            .clicked()
                        {
                            set_p(app, tid, slot, "mode", 1.0);
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if let Some(v) = dial(
                            ui,
                            DialSpec {
                                title: "Threshold",
                                val_text: format!("{thresh:.0} dB"),
                                val: thresh,
                                range: -100.0..=0.0,
                                default: -50.0,
                                log: false,
                                size: 52.0,
                                accent: MINT,
                                cap: DIAL_CAP,
                            },
                        ) {
                            set_p(app, tid, slot, "threshold", v);
                        }
                        if let Some(v) = dial(
                            ui,
                            DialSpec {
                                title: "Reduction",
                                val_text: format!("{red:.0} dB"),
                                val: red,
                                range: -100.0..=0.0,
                                default: -100.0,
                                log: false,
                                size: 52.0,
                                accent: MINT,
                                cap: DIAL_CAP,
                            },
                        ) {
                            set_p(app, tid, slot, "reduction", v);
                        }
                    });
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Hysteresis").size(10.5).color(TEXT_MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("{hyst:.1} dB")).size(11.5).color(MINT));
                        });
                    });
                    if let Some(v) = h_slider(ui, 174.0, hyst, -20.0..=0.0, -3.0, false, MINT) {
                        set_p(app, tid, slot, "hysteresis", v);
                    }
                });

                v_divider(ui, 196.0);

                // Center section: Open/Close LEDs + Attack, Hold, Release + Lookahead
                ui.vertical(|ui| {
                    ui.set_width(258.0);
                    ui.horizontal(|ui| {
                        ui.add_space(68.0);
                        ui.label(RichText::new("Open").size(10.5).color(TEXT_MUTED));
                        let (r1, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                        ui.painter().circle_filled(r1.center(), 3.8, if is_open { MINT } else { DIAL_RING_BG });
                        ui.add_space(12.0);
                        ui.label(RichText::new("Close").size(10.5).color(TEXT_MUTED));
                        let (r2, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                        ui.painter().circle_filled(r2.center(), 3.8, if !is_open { MINT } else { DIAL_RING_BG });
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if let Some(v) = dial(
                            ui,
                            DialSpec {
                                title: "Attack",
                                val_text: format!("{atk:.0} ms"),
                                val: atk,
                                range: 0.1..=100.0,
                                default: 3.0,
                                log: false,
                                size: 48.0,
                                accent: MINT,
                                cap: DIAL_CAP,
                            },
                        ) {
                            set_p(app, tid, slot, "attack", v);
                        }
                        if let Some(v) = dial(
                            ui,
                            DialSpec {
                                title: "Hold",
                                val_text: format!("{hold:.0} ms"),
                                val: hold,
                                range: 0.0..=1000.0,
                                default: 40.0,
                                log: false,
                                size: 48.0,
                                accent: MINT,
                                cap: DIAL_CAP,
                            },
                        ) {
                            set_p(app, tid, slot, "hold", v);
                        }
                        if let Some(v) = dial(
                            ui,
                            DialSpec {
                                title: "Release",
                                val_text: format!("{rel:.1} ms"),
                                val: rel,
                                range: 1.0..=10000.0,
                                default: 10.0,
                                log: true,
                                size: 48.0,
                                accent: MINT,
                                cap: DIAL_CAP,
                            },
                        ) {
                            set_p(app, tid, slot, "release", v);
                        }
                    });
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Lookahead").size(10.5).color(TEXT_MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("{la:.1} ms")).size(11.5).color(MINT));
                        });
                    });
                    if let Some(v) = h_slider(ui, 248.0, la, 0.0..=20.0, 0.0, false, MINT) {
                        set_p(app, tid, slot, "lookahead", v);
                    }
                });

                v_divider(ui, 196.0);

                // Right section: Sidechain Monitor + High/Low Cutoff
                ui.vertical(|ui| {
                    ui.set_width(172.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Sidechain").size(10.5).color(TEXT_MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let lbl = if mon { "ON" } else { "OFF" };
                            let col = if mon { MINT } else { TEXT_MUTED };
                            if ui.add(egui::Button::new(RichText::new(lbl).size(10.5).color(col)).fill(PILL_BG)).clicked() {
                                set_p(app, tid, slot, "monitor", if mon { 0.0 } else { 1.0 });
                            }
                            ui.label(RichText::new("Monitor").size(10.5).color(TEXT_MUTED));
                        });
                    });
                    ui.add_space(28.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("High Cutoff").size(10.5).color(TEXT_MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("{hc:.0} Hz")).size(11.0).color(MINT));
                        });
                    });
                    if let Some(v) = h_slider(ui, 166.0, hc, 20.0..=20000.0, 20000.0, true, MINT) {
                        set_p(app, tid, slot, "high_cut", v);
                    }
                    ui.add_space(18.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Low Cutoff").size(10.5).color(TEXT_MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("{lc:.0} Hz")).size(11.0).color(MINT));
                        });
                    });
                    if let Some(v) = h_slider(ui, 166.0, lc, 20.0..=20000.0, 20.0, true, MINT) {
                        set_p(app, tid, slot, "low_cut", v);
                    }
                });
            });
        });
        footer_bar(ui, W, "Noise Gate");
    });
}

// =================================================================================================
// 2. ROOM SIMULATOR (Midnight Plum & Magenta-Pink)
// =================================================================================================

/// Renders the midnight-plum & magenta Room Simulator window (`room_simulator`).
pub fn show_room_simulator(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    const W: f32 = 720.0;
    const BODY_H: f32 = 248.0;

    let rt = pv(ins, "reverb_time", 2.0);
    let size = pv(ins, "room_size", 65.0);
    let lo_m = pv(ins, "low_mult", 1.0);
    let hi_m = pv(ins, "high_mult", 0.63);
    let er_d = pv(ins, "er_delay", 12.0);
    let er_l = pv(ins, "er_level", -18.0);
    let rv_d = pv(ins, "rev_delay", 15.0);
    let rv_l = pv(ins, "rev_level", -6.0);
    let dry_l = pv(ins, "dry_level", 0.0);
    let freeze = pv(ins, "freeze", 0.0) >= 0.5;
    let enhance = pv(ins, "enhance", 0.0) >= 0.5;

    egui::Frame::new().fill(FOOTER_BG).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(0)).show(ui, |ui| {
        ui.set_max_width(W);
        egui::Frame::new().fill(PLUM_BG).inner_margin(egui::Margin::symmetric(14, 14)).show(ui, |ui| {
            ui.set_min_size(vec2(W - 28.0, BODY_H - 28.0));
            ui.set_max_size(vec2(W - 28.0, BODY_H - 28.0));
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                // Left: Big Silver Reverb Time Knob
                ui.vertical(|ui| {
                    ui.set_width(126.0);
                    if let Some(v) = dial(
                        ui,
                        DialSpec {
                            title: "Reverb Time",
                            val_text: format!("{rt:.1} s"),
                            val: rt,
                            range: 0.2..=20.0,
                            default: 2.0,
                            log: true,
                            size: 102.0,
                            accent: MAGENTA,
                            cap: SILVER_KNOB,
                        },
                    ) {
                        set_p(app, tid, slot, "reverb_time", v);
                    }
                });

                // Freeze / Clear / Enhance buttons
                ui.vertical(|ui| {
                    ui.set_width(64.0);
                    ui.add_space(12.0);
                    let f_fill = if freeze { MAGENTA } else { PLUM_BTN };
                    if ui
                        .add(egui::Button::new(RichText::new("Freeze").size(10.5).color(Color32::WHITE)).fill(f_fill).min_size(vec2(60.0, 26.0)))
                        .clicked()
                    {
                        set_p(app, tid, slot, "freeze", if freeze { 0.0 } else { 1.0 });
                    }
                    ui.add_space(6.0);
                    if ui
                        .add(egui::Button::new(RichText::new("Clear").size(10.5).color(Color32::WHITE)).fill(PLUM_BTN).min_size(vec2(60.0, 26.0)))
                        .clicked()
                    {
                        set_p(app, tid, slot, "freeze", 0.0);
                        set_p(app, tid, slot, "reverb_time", 2.0);
                    }
                    ui.add_space(34.0);
                    let e_fill = if enhance { MAGENTA } else { PLUM_BTN };
                    if ui
                        .add(egui::Button::new(RichText::new("Enhance").size(10.5).color(Color32::WHITE)).fill(e_fill).min_size(vec2(60.0, 26.0)))
                        .clicked()
                    {
                        set_p(app, tid, slot, "enhance", if enhance { 0.0 } else { 1.0 });
                    }
                });

                // Center-left: Reverb Time Multiplier interactive magenta curve
                room_mult_graph(app, ui, tid, slot, lo_m, hi_m, rt);

                // Center-right: 6 Magenta Sliders (2 columns x 3 rows)
                egui::Frame::new().fill(PLUM_CARD).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                    ui.set_min_size(vec2(236.0, 188.0));
                    ui.set_max_size(vec2(236.0, 188.0));
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        ui.vertical(|ui| {
                            ui.set_width(108.0);
                            room_slider_row(ui, "Room Size", &format!("{size:.0}%"));
                            if let Some(v) = h_slider(ui, 106.0, size, 10.0..=100.0, 65.0, false, MAGENTA) {
                                set_p(app, tid, slot, "room_size", v);
                            }
                            ui.add_space(16.0);
                            room_slider_row(ui, "1st Refl Delay", &format!("{er_d:.0} ms"));
                            if let Some(v) = h_slider(ui, 106.0, er_d, 1.0..=100.0, 12.0, false, MAGENTA) {
                                set_p(app, tid, slot, "er_delay", v);
                            }
                            ui.add_space(16.0);
                            room_slider_row(ui, "Reverb Delay", &format!("{rv_d:.0} ms"));
                            if let Some(v) = h_slider(ui, 106.0, rv_d, 1.0..=200.0, 15.0, false, MAGENTA) {
                                set_p(app, tid, slot, "rev_delay", v);
                            }
                        });
                        ui.vertical(|ui| {
                            ui.set_width(108.0);
                            room_slider_row(ui, "Dry Level", &if dry_l <= -47.5 { "Mute".into() } else { format!("{dry_l:.0} dB") });
                            if let Some(v) = h_slider(ui, 106.0, dry_l, -48.0..=0.0, 0.0, false, MAGENTA) {
                                set_p(app, tid, slot, "dry_level", v);
                            }
                            ui.add_space(16.0);
                            room_slider_row(ui, "1st Refl Lvl", &if er_l <= -47.5 { "Mute".into() } else { format!("{er_l:.0} dB") });
                            if let Some(v) = h_slider(ui, 106.0, er_l, -48.0..=0.0, -18.0, false, MAGENTA) {
                                set_p(app, tid, slot, "er_level", v);
                            }
                            ui.add_space(16.0);
                            room_slider_row(ui, "Reverb Level", &if rv_l <= -47.5 { "Mute".into() } else { format!("{rv_l:.0} dB") });
                            if let Some(v) = h_slider(ui, 106.0, rv_l, -48.0..=0.0, -6.0, false, MAGENTA) {
                                set_p(app, tid, slot, "rev_level", v);
                            }
                        });
                    });
                });

                // Right edge: In / Out segmented meters
                room_meters(app, ui, tid);
            });
        });
        footer_bar(ui, W, "Room Simulator");
    });
}

fn room_slider_row(ui: &mut Ui, label: &str, val: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(9.5).color(TEXT_MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(val).size(9.5).color(MAGENTA));
        });
    });
}

fn room_mult_graph(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, lo_m: f32, hi_m: f32, rt: f32) {
    let (r, resp) = ui.allocate_exact_size(vec2(174.0, 206.0), Sense::click_and_drag());
    let p = ui.painter_at(r);
    p.rect_filled(r, 6.0, PLUM_WELL);
    p.text(pos2(r.center().x, r.min.y + 14.0), Align2::CENTER_CENTER, "Reverb Time Multiplier", mono(9.5), TEXT_MUTED);
    let inner = Rect::from_min_max(pos2(r.min.x + 12.0, r.min.y + 34.0), pos2(r.max.x - 12.0, r.max.y - 34.0));
    let mid_y = inner.center().y;
    p.line_segment([pos2(inner.min.x, mid_y), pos2(inner.max.x, mid_y)], Stroke::new(0.8, Color32::from_rgb(42, 40, 58)));

    let y_of_m = |m: f32| inner.max.y - (((m.clamp(0.1, 2.0) - 0.1) / 1.9) * inner.height());
    let m_of_y = |y: f32| (0.1 + ((inner.max.y - y) / inner.height().max(1.0)).clamp(0.0, 1.0) * 1.9).clamp(0.1, 2.0);
    let lo_pt = pos2(inner.min.x + inner.width() * 0.30, y_of_m(lo_m));
    let hi_pt = pos2(inner.min.x + inner.width() * 0.72, y_of_m(hi_m));
    let pts = vec![pos2(inner.min.x, lo_pt.y), lo_pt, pos2(inner.center().x, 0.5 * (lo_pt.y + hi_pt.y)), hi_pt, pos2(inner.max.x, hi_pt.y)];
    p.add(Shape::line(pts, Stroke::new(1.8, MAGENTA)));
    p.circle_filled(lo_pt, 5.0, MAGENTA);
    p.circle_filled(hi_pt, 5.0, MAGENTA);

    p.text(pos2(r.min.x + 10.0, r.max.y - 16.0), Align2::LEFT_CENTER, format!("Low: {lo_m:.2}x"), mono(9.0), MAGENTA);
    p.text(pos2(r.max.x - 10.0, r.max.y - 16.0), Align2::RIGHT_CENTER, format!("High: {hi_m:.2}x"), mono(9.0), MAGENTA);
    p.text(pos2(r.max.x - 10.0, mid_y - 10.0), Align2::RIGHT_CENTER, format!("{rt:.1}s"), mono(8.5), TEXT_MUTED);

    if resp.dragged()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let m = m_of_y(pos.y);
        if pos.x < inner.center().x {
            set_p(app, tid, slot, "low_mult", m.clamp(0.2, 2.0));
        } else {
            set_p(app, tid, slot, "high_mult", m.clamp(0.1, 1.5));
        }
    }
}

fn room_meters(app: &SoundApp, ui: &mut Ui, tid: TrackId) {
    let (r, _) = ui.allocate_exact_size(vec2(52.0, 206.0), Sense::hover());
    let p = ui.painter_at(r);
    let md = app.meters.get(&tid).copied().unwrap_or_default();
    let lvl = md.level.first().copied().unwrap_or(-60.0);
    let norm = ((lvl + 60.0) / 66.0).clamp(0.0, 1.0);
    p.text(pos2(r.min.x + 10.0, r.min.y + 8.0), Align2::CENTER_CENTER, "In", mono(8.5), TEXT_MUTED);
    p.text(pos2(r.max.x - 10.0, r.min.y + 8.0), Align2::CENTER_CENTER, "Out", mono(8.5), TEXT_MUTED);
    let segs = 22;
    let top = r.min.y + 22.0;
    let h = r.height() - 28.0;
    for s in 0..segs {
        let frac = 1.0 - s as f32 / segs as f32;
        let y = top + (s as f32 / segs as f32) * h;
        let lit = norm >= frac;
        let col = if lit { MAGENTA } else { Color32::from_rgb(42, 40, 56) };
        p.rect_filled(Rect::from_min_size(pos2(r.min.x + 4.0, y), vec2(12.0, 4.5)), 1.0, col);
        p.rect_filled(Rect::from_min_size(pos2(r.max.x - 16.0, y), vec2(12.0, 4.5)), 1.0, col);
    }
}

// =================================================================================================
// 3. DELAY DESIGNER (Brushed Metal + Recessed Deep-Navy 6-Tap Timeline)
// =================================================================================================

const TAP_LABELS: [&str; 6] = ["A", "B", "C", "D", "E", "F"];
const TAP_MS_IDS: [&str; 6] = ["tap1_ms", "tap2_ms", "tap3_ms", "tap4_ms", "tap5_ms", "tap6_ms"];
const TAP_DB_IDS: [&str; 6] = ["tap1_db", "tap2_db", "tap3_db", "tap4_db", "tap5_db", "tap6_db"];
const TAP_PAN_IDS: [&str; 6] = ["tap1_pan", "tap2_pan", "tap3_pan", "tap4_pan", "tap5_pan", "tap6_pan"];

/// Renders the Logic-style Delay Designer window (`delay_designer`).
pub fn show_delay_designer(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    const W: f32 = 684.0;
    let id = Id::unique(("dd_ui", tid.0, slot));
    let (mut sel_tap, mut edit_pan) = ui.ctx().data(|d| d.get_temp::<(usize, bool)>(id)).unwrap_or((0, false));
    sel_tap = sel_tap.min(5);

    let sync = pv(ins, "sync", 1.0) >= 0.5;
    let swing = pv(ins, "swing", 50.0);
    let fb = pv(ins, "feedback", 35.0);
    let dry = pv(ins, "dry", 100.0);
    let wet = pv(ins, "wet", 45.0);
    let cut = pv(ins, "cutoff", 12000.0);

    egui::Frame::new().fill(FOOTER_BG).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(0)).show(ui, |ui| {
        ui.set_max_width(W);
        egui::Frame::new().fill(METAL_BG).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.set_max_width(W - 20.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                // Left brushed-metal bay: Sync, Grid, Swing
                egui::Frame::new().fill(METAL_DARK).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                    ui.set_min_size(vec2(64.0, 174.0));
                    ui.set_max_size(vec2(64.0, 174.0));
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Sync").size(10.5).color(INK_DARK));
                        let (sr, sresp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                        ui.painter().circle_filled(sr.center(), 8.0, if sync { DD_RED } else { Color32::from_rgb(100, 104, 110) });
                        if sresp.clicked() {
                            set_p(app, tid, slot, "sync", if sync { 0.0 } else { 1.0 });
                        }
                        ui.add_space(10.0);
                        ui.label(RichText::new("Grid").size(10.0).color(INK_DARK));
                        ui.label(RichText::new("1/16").font(mono(10.0)).color(INK_DARK));
                        ui.add_space(10.0);
                        ui.label(RichText::new("Swing").size(10.0).color(INK_DARK));
                        let mut sw = swing;
                        if ui.add(egui::DragValue::new(&mut sw).range(50.0..=75.0).speed(0.5).suffix("%")).changed() {
                            set_p(app, tid, slot, "swing", sw);
                        }
                    });
                });

                // Center recessed deep-navy multi-tap timeline screen
                delay_tap_screen(app, ui, tid, slot, ins, &mut sel_tap, &mut edit_pan);

                // Right brushed-metal bay: Feedback knob + Dry/Wet red faders
                egui::Frame::new().fill(METAL_DARK).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                    ui.set_min_size(vec2(82.0, 174.0));
                    ui.set_max_size(vec2(82.0, 174.0));
                    ui.vertical_centered(|ui| {
                        if let Some(v) = dial(
                            ui,
                            DialSpec {
                                title: "Feedback",
                                val_text: format!("{fb:.0}%"),
                                val: fb,
                                range: 0.0..=90.0,
                                default: 35.0,
                                log: false,
                                size: 36.0,
                                accent: DD_RED,
                                cap: METAL_BG,
                            },
                        ) {
                            set_p(app, tid, slot, "feedback", v);
                        }
                        ui.add_space(6.0);
                        ui.label(RichText::new("Dry   Wet").size(9.5).color(INK_DARK));
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            if let Some(v) = dd_red_fader(ui, 62.0, dry, 100.0) {
                                set_p(app, tid, slot, "dry", v);
                            }
                            ui.add_space(8.0);
                            if let Some(v) = dd_red_fader(ui, 62.0, wet, 45.0) {
                                set_p(app, tid, slot, "wet", v);
                            }
                        });
                    });
                });
            });

            ui.add_space(8.0);
            // Bottom LCD Tap Strip (matches Delay Designer's iconic blue-white LCD strip!)
            egui::Frame::new()
                .fill(LCD_BG)
                .stroke(Stroke::new(1.0, Color32::from_rgb(112, 134, 158)))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_min_width(W - 40.0);
                    let mut t_ms = pv(ins, TAP_MS_IDS[sel_tap], 250.0);
                    let mut t_db = pv(ins, TAP_DB_IDS[sel_tap], 0.0);
                    let mut t_pan = pv(ins, TAP_PAN_IDS[sel_tap], 0.0);
                    let mut c_hz = cut;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("LP Cutoff:").size(10.5).color(INK_DARK));
                        if ui.add(egui::DragValue::new(&mut c_hz).range(100.0..=20000.0).speed(25.0).suffix(" Hz")).changed() {
                            set_p(app, tid, slot, "cutoff", c_hz);
                        }
                        v_divider(ui, 18.0);
                        ui.label(RichText::new("Tap:").size(10.5).strong().color(INK_DARK));
                        for (i, lbl) in TAP_LABELS.iter().enumerate() {
                            let active = sel_tap == i;
                            if ui.selectable_label(active, RichText::new(*lbl).font(mono(10.5)).color(INK_DARK)).clicked() {
                                sel_tap = i;
                            }
                        }
                        v_divider(ui, 18.0);
                        ui.label(RichText::new("Delay:").size(10.5).color(INK_DARK));
                        if ui.add(egui::DragValue::new(&mut t_ms).range(10.0..=2000.0).speed(5.0).suffix(" ms")).changed() {
                            set_p(app, tid, slot, TAP_MS_IDS[sel_tap], t_ms);
                        }
                        ui.label(RichText::new("Pan:").size(10.5).color(INK_DARK));
                        if ui.add(egui::DragValue::new(&mut t_pan).range(-100.0..=100.0).speed(1.0)).changed() {
                            set_p(app, tid, slot, TAP_PAN_IDS[sel_tap], t_pan);
                        }
                        ui.label(RichText::new("Level:").size(10.5).color(INK_DARK));
                        if ui.add(egui::DragValue::new(&mut t_db).range(-48.0..=0.0).speed(0.2).suffix(" dB")).changed() {
                            set_p(app, tid, slot, TAP_DB_IDS[sel_tap], t_db);
                        }
                    });
                });
        });
        footer_bar(ui, W, "Delay Designer");
    });

    ui.ctx().data_mut(|d| d.insert_temp(id, (sel_tap, edit_pan)));
}

fn dd_red_fader(ui: &mut Ui, h: f32, val: f32, default: f32) -> Option<f32> {
    let (r, resp) = ui.allocate_exact_size(vec2(18.0, h), Sense::click_and_drag());
    let mut out = None;
    if resp.double_clicked() {
        out = Some(default);
    } else if (resp.dragged() || resp.clicked())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        out = Some((((r.max.y - pos.y) / r.height().max(1.0)).clamp(0.0, 1.0)) * 100.0);
    }
    let v = out.unwrap_or(val).clamp(0.0, 100.0);
    let y = r.max.y - (v / 100.0) * r.height();
    let p = ui.painter_at(r);
    let cx = r.center().x;
    p.line_segment([pos2(cx, r.min.y), pos2(cx, r.max.y)], Stroke::new(2.5, Color32::from_rgb(90, 94, 100)));
    p.line_segment([pos2(cx, r.max.y), pos2(cx, y)], Stroke::new(2.5, DD_RED));
    p.rect_filled(Rect::from_center_size(pos2(cx, y), vec2(14.0, 5.0)), 1.0, Color32::WHITE);
    out
}

fn delay_tap_screen(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert, sel_tap: &mut usize, edit_pan: &mut bool) {
    let (outer, resp) = ui.allocate_exact_size(vec2(476.0, 186.0), Sense::click_and_drag());
    let p = ui.painter_at(outer);
    p.rect_filled(outer, 4.0, DD_SCREEN);
    p.rect_stroke(outer, 4.0, Stroke::new(1.5, Color32::from_rgb(48, 66, 94)), StrokeKind::Inside);

    // Top mode pills inside screen: Level | Pan
    let lvl_pill = Rect::from_min_size(pos2(outer.center().x - 54.0, outer.min.y + 6.0), vec2(50.0, 16.0));
    let pan_pill = Rect::from_min_size(pos2(outer.center().x + 4.0, outer.min.y + 6.0), vec2(50.0, 16.0));
    p.rect_filled(lvl_pill, 2.0, if !*edit_pan { Color32::from_rgb(76, 118, 166) } else { Color32::from_rgb(28, 56, 92) });
    p.rect_filled(pan_pill, 2.0, if *edit_pan { Color32::from_rgb(76, 118, 166) } else { Color32::from_rgb(28, 56, 92) });
    p.text(lvl_pill.center(), Align2::CENTER_CENTER, "Level", mono(9.5), Color32::WHITE);
    p.text(pan_pill.center(), Align2::CENTER_CENTER, "Pan", mono(9.5), Color32::WHITE);

    let r = Rect::from_min_max(pos2(outer.min.x + 12.0, outer.min.y + 28.0), pos2(outer.max.x - 12.0, outer.max.y - 20.0));
    for i in 0..=8 {
        let x = r.min.x + r.width() * (i as f32 / 8.0);
        p.line_segment([pos2(x, r.min.y), pos2(x, r.max.y)], Stroke::new(0.7, Color32::from_rgb(32, 62, 102)));
    }
    p.line_segment([pos2(r.min.x, r.center().y), pos2(r.max.x, r.center().y)], Stroke::new(0.8, Color32::from_rgb(56, 94, 138)));
    p.text(pos2(r.min.x, r.max.y + 10.0), Align2::LEFT_CENTER, "0ms", mono(8.5), TEXT_MUTED);
    p.text(pos2(r.max.x, r.max.y + 10.0), Align2::RIGHT_CENTER, "2000ms", mono(8.5), TEXT_MUTED);

    let mut tap_xs = [0.0f32; 6];
    for t in 0..6 {
        let ms = pv(ins, TAP_MS_IDS[t], (t + 1) as f32 * 250.0);
        let db = pv(ins, TAP_DB_IDS[t], if t < 4 { -(t as f32) * 3.0 } else { -48.0 });
        let pan = pv(ins, TAP_PAN_IDS[t], 0.0);
        let x = r.min.x + ((ms / 2000.0).clamp(0.0, 1.0)) * r.width();
        tap_xs[t] = x;
        let selected = *sel_tap == t;
        let col = if selected { DD_CYAN } else { Color32::from_rgb(84, 168, 210) };

        if *edit_pan {
            let y = r.center().y - (pan / 100.0).clamp(-1.0, 1.0) * (r.height() * 0.45);
            p.line_segment([pos2(x, r.center().y), pos2(x, y)], Stroke::new(if selected { 3.0 } else { 2.0 }, col));
            p.circle_filled(pos2(x, y), 3.5, col);
        } else {
            let norm = ((db + 48.0) / 48.0).clamp(0.0, 1.0);
            let y = r.max.y - norm * r.height();
            p.line_segment([pos2(x, r.max.y), pos2(x, y)], Stroke::new(if selected { 3.0 } else { 2.0 }, col));
        }
        let badge = Rect::from_center_size(pos2(x, r.max.y + 9.0), vec2(14.0, 13.0));
        p.rect_filled(badge, 3.0, if selected { DD_CYAN } else { Color32::from_rgb(56, 86, 122) });
        p.text(badge.center(), Align2::CENTER_CENTER, TAP_LABELS[t], mono(8.5), if selected { INK_DARK } else { Color32::WHITE });
    }

    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        if lvl_pill.contains(pos) {
            *edit_pan = false;
            return;
        }
        if pan_pill.contains(pos) {
            *edit_pan = true;
            return;
        }
        if let Some((t, _)) = tap_xs.iter().enumerate().min_by(|a, b| (a.1 - pos.x).abs().total_cmp(&(b.1 - pos.x).abs())) {
            *sel_tap = t;
        }
    }
    if resp.drag_started()
        && let Some(pos) = ui.input(|i| i.pointer.press_origin()).or_else(|| resp.interact_pointer_pos())
        && let Some((t, _)) = tap_xs.iter().enumerate().min_by(|a, b| (a.1 - pos.x).abs().total_cmp(&(b.1 - pos.x).abs()))
    {
        *sel_tap = t;
    }
    if resp.dragged()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let t = *sel_tap;
        let ms = (((pos.x - r.min.x) / r.width().max(1.0)).clamp(0.005, 1.0)) * 2000.0;
        set_p(app, tid, slot, TAP_MS_IDS[t], ms);
        if *edit_pan {
            let pan = (((r.center().y - pos.y) / (r.height() * 0.45)).clamp(-1.0, 1.0)) * 100.0;
            set_p(app, tid, slot, TAP_PAN_IDS[t], pan);
        } else {
            let db = (((r.max.y - pos.y) / r.height().max(1.0)).clamp(0.0, 1.0)) * 48.0 - 48.0;
            set_p(app, tid, slot, TAP_DB_IDS[t], db);
        }
    }
}

fn v_divider(ui: &mut Ui, height: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(6.0, height), Sense::hover());
    ui.painter_at(r).line_segment([pos2(r.center().x, r.min.y), pos2(r.center().x, r.max.y)], Stroke::new(1.0, Color32::from_rgb(50, 68, 88)));
}
