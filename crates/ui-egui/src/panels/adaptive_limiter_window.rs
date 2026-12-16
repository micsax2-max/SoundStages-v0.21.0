//! Logic-style Adaptive Limiter window (`adaptive_limiter`).
//!
//! Deep-navy triple meter bay (`INPUT`, `REDUCTION`, `OUTPUT`) on the left and a slate-blue
//! control panel on the right with mint-green rotary dials (`Gain`, `Out Ceiling`, `Lookahead`),
//! `Remove DC Offset`, `True Peak Detection`, and `Optimal Lookahead` (`Apply`).

use crate::SoundApp;
use crate::theme::{bold, mono, regular};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_model::{Insert, TrackId};

pub const ADAPTIVE_LIMITER: &str = "adaptive_limiter";

const METER_BG: Color32 = Color32::from_rgb(13, 23, 35);
const CTRL_BG: Color32 = Color32::from_rgb(31, 50, 72);
const FOOTER_BG: Color32 = Color32::from_rgb(24, 26, 30);
const GRID_LINE: Color32 = Color32::from_rgb(28, 44, 62);
const GRID_ZERO: Color32 = Color32::from_rgb(76, 98, 122);
const MINT: Color32 = Color32::from_rgb(142, 240, 156);
const AMBER: Color32 = Color32::from_rgb(242, 166, 58);
const RED_CLIP: Color32 = Color32::from_rgb(236, 78, 74);
const TEXT_MUTED: Color32 = Color32::from_rgb(148, 166, 186);
const DIAL_CAP: Color32 = Color32::from_rgb(44, 58, 74);
const DIAL_RING_BG: Color32 = Color32::from_rgb(14, 22, 32);
const PILL_BG: Color32 = Color32::from_rgb(22, 34, 48);

const METER_W: f32 = 264.0;
const CTRL_W: f32 = 340.0;
const BODY_H: f32 = 258.0;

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

/// Renders the Logic-style Adaptive Limiter window.
pub fn show(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    let total_w = METER_W + CTRL_W;
    egui::Frame::new().fill(FOOTER_BG).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(0)).show(ui, |ui| {
        ui.set_max_width(total_w);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            meter_bay(app, ui, tid, ins);
            control_panel(app, ui, tid, slot, ins);
        });
        // Footer bar matching the screenshot
        let (fr, _) = ui.allocate_exact_size(vec2(total_w, 26.0), Sense::hover());
        let fp = ui.painter_at(fr);
        fp.rect_filled(fr, 0.0, FOOTER_BG);
        fp.text(fr.center(), Align2::CENTER_CENTER, "Adaptive Limiter", bold(13.5), Color32::from_rgb(232, 236, 242));
    });
}

fn meter_bay(app: &SoundApp, ui: &mut Ui, tid: TrackId, ins: &Insert) {
    let (r, _) = ui.allocate_exact_size(vec2(METER_W, BODY_H), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, METER_BG);

    let md = app.meters.get(&tid).copied().unwrap_or_default();
    let out_l = md.level.first().copied().unwrap_or(-60.0).max(-60.0);
    let out_r = md.level.get(1).copied().unwrap_or(out_l).max(-60.0);
    let gr = md.gr.clamp(0.0, 60.0);
    let gain_db = pv(ins, "gain", 0.0);
    // Estimate driven pre-limiter input peak from track output + gain reduction.
    let in_l = if out_l > -59.5 { (out_l + gr).clamp(-60.0, 12.0) } else { (-60.0 + gain_db).min(-60.0) };
    let in_r = if out_r > -59.5 { (out_r + gr).clamp(-60.0, 12.0) } else { (-60.0 + gain_db).min(-60.0) };

    let top_y = r.min.y + 44.0;
    let bot_y = r.max.y - 14.0;
    let h = bot_y - top_y;

    let col_w = METER_W / 3.0;
    let headers = ["INPUT", "REDUCTION", "OUTPUT"];
    for (ci, title) in headers.iter().enumerate() {
        let cx = r.min.x + col_w * (ci as f32 + 0.5);
        p.text(pos2(cx, r.min.y + 14.0), Align2::CENTER_CENTER, *title, regular(11.0), TEXT_MUTED);
        p.text(pos2(r.min.x + col_w * ci as f32 + 24.0, r.min.y + 30.0), Align2::RIGHT_CENTER, "dB", mono(8.5), TEXT_MUTED.gamma_multiply(0.75));
    }

    // 1. INPUT column (+12 .. -60 dB)
    let in_ticks: &[(f32, &str)] = &[
        (12.0, "12"),
        (9.0, "9"),
        (6.0, "6"),
        (3.0, "3"),
        (1.5, "1.5"),
        (0.0, "0"),
        (-1.5, "-1.5"),
        (-3.0, "-3"),
        (-6.0, "-6"),
        (-9.0, "-9"),
        (-12.0, "-12"),
        (-20.0, "-20"),
        (-30.0, "-30"),
        (-60.0, "-60"),
    ];
    let in_map = |db: f32| -> f32 {
        let norm = if db >= -12.0 { 0.28 + 0.72 * ((db + 12.0) / 24.0) } else { 0.28 * ((db + 60.0) / 48.0) };
        bot_y - norm.clamp(0.0, 1.0) * h
    };
    draw_meter_column(&p, MeterCol { x0: r.min.x, w: col_w, top_y, bot_y }, in_ticks, &in_map, Some(0.0));
    draw_stereo_bars(&p, r.min.x + 30.0, col_w - 38.0, bot_y, in_map(in_l), in_map(in_r), in_l > 0.0 || in_r > 0.0);

    // 2. REDUCTION column (0 .. 60 dB downward)
    let red_ticks: &[(f32, &str)] = &[
        (0.0, "0"),
        (1.5, "1.5"),
        (3.0, "3"),
        (6.0, "6"),
        (9.0, "9"),
        (12.0, "12"),
        (15.0, "15"),
        (20.0, "20"),
        (25.0, "25"),
        (30.0, "30"),
        (35.0, "35"),
        (40.0, "40"),
        (50.0, "50"),
        (60.0, "60"),
    ];
    let red_map = |db: f32| -> f32 {
        let norm = if db <= 15.0 { 0.45 * (db / 15.0) } else { 0.45 + 0.55 * ((db - 15.0) / 45.0) };
        top_y + norm.clamp(0.0, 1.0) * h
    };
    draw_meter_column(&p, MeterCol { x0: r.min.x + col_w, w: col_w, top_y, bot_y }, red_ticks, &red_map, Some(0.0));
    if gr > 0.05 {
        let bx = r.min.x + col_w + 30.0;
        let bw = col_w - 38.0;
        let gr_y = red_map(gr);
        p.rect_filled(Rect::from_min_max(pos2(bx, top_y), pos2(bx + bw, gr_y)), 1.0, AMBER);
    }

    // 3. OUTPUT column (0 .. -60 dB)
    let out_ticks: &[(f32, &str)] = &[
        (0.0, "0"),
        (-1.5, "-1.5"),
        (-3.0, "-3"),
        (-6.0, "-6"),
        (-9.0, "-9"),
        (-12.0, "-12"),
        (-15.0, "-15"),
        (-20.0, "-20"),
        (-25.0, "-25"),
        (-30.0, "-30"),
        (-35.0, "-35"),
        (-40.0, "-40"),
        (-50.0, "-50"),
        (-60.0, "-60"),
    ];
    let out_map = |db: f32| -> f32 {
        let d = (-db).clamp(0.0, 60.0);
        let norm = if d <= 15.0 { 0.45 * (d / 15.0) } else { 0.45 + 0.55 * ((d - 15.0) / 45.0) };
        top_y + norm.clamp(0.0, 1.0) * h
    };
    draw_meter_column(&p, MeterCol { x0: r.min.x + col_w * 2.0, w: col_w, top_y, bot_y }, out_ticks, &out_map, Some(0.0));
    draw_stereo_bars(&p, r.min.x + col_w * 2.0 + 30.0, col_w - 38.0, bot_y, out_map(out_l), out_map(out_r), false);
}

struct MeterCol {
    x0: f32,
    w: f32,
    top_y: f32,
    bot_y: f32,
}

fn draw_meter_column(p: &egui::Painter, c: MeterCol, ticks: &[(f32, &str)], map: &dyn Fn(f32) -> f32, zero_mark: Option<f32>) {
    let bx0 = c.x0 + 28.0;
    let bx1 = c.x0 + c.w - 6.0;
    p.rect_filled(Rect::from_min_max(pos2(bx0, c.top_y), pos2(bx1, c.bot_y)), 1.0, Color32::from_rgb(10, 18, 28));
    for &(v, lbl) in ticks {
        let y = map(v);
        let is_zero = zero_mark.is_some_and(|z| (v - z).abs() < 1e-3);
        let col = if is_zero { GRID_ZERO } else { GRID_LINE };
        p.line_segment([pos2(bx0, y), pos2(bx1, y)], Stroke::new(0.8, col));
        p.text(
            pos2(bx0 - 4.0, y),
            Align2::RIGHT_CENTER,
            lbl,
            mono(8.0),
            if is_zero { Color32::from_rgb(190, 206, 224) } else { TEXT_MUTED.gamma_multiply(0.75) },
        );
    }
}

fn draw_stereo_bars(p: &egui::Painter, x0: f32, w: f32, bot_y: f32, yl: f32, yr: f32, hot: bool) {
    let bw = (w - 3.0) * 0.5;
    let col = if hot { RED_CLIP } else { MINT };
    if yl < bot_y - 0.5 {
        p.rect_filled(Rect::from_min_max(pos2(x0, yl), pos2(x0 + bw, bot_y)), 1.0, col);
    }
    if yr < bot_y - 0.5 {
        p.rect_filled(Rect::from_min_max(pos2(x0 + bw + 3.0, yr), pos2(x0 + w, bot_y)), 1.0, col);
    }
}

struct DialSpec<'a> {
    title: &'a str,
    val: f32,
    min: f32,
    max: f32,
    default: f32,
    min_lbl: &'a str,
    max_lbl: &'a str,
    val_text: String,
}

fn mint_dial(ui: &mut Ui, d: DialSpec<'_>) -> Option<f32> {
    let mut out = None;
    ui.vertical(|ui| {
        ui.set_width(102.0);
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.label(RichText::new(d.title).size(11.5).color(TEXT_MUTED));
            ui.label(RichText::new(&d.val_text).size(14.0).color(MINT));
            ui.add_space(4.0);
            let (rect, resp) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::click_and_drag());
            let mut val = d.val.clamp(d.min, d.max);
            let norm = ((val - d.min) / (d.max - d.min).max(1e-6)).clamp(0.0, 1.0);
            if resp.double_clicked() {
                val = d.default;
                out = Some(val);
            } else if resp.dragged() {
                let speed = if ui.input(|i| i.modifiers.shift) { 0.0015 } else { 0.0055 };
                let delta = -resp.drag_delta().y * speed;
                if delta.abs() > 1e-6 {
                    val = (d.min + (norm + delta).clamp(0.0, 1.0) * (d.max - d.min)).clamp(d.min, d.max);
                    out = Some(val);
                }
            }
            let p = ui.painter_at(rect);
            let c = rect.center();
            let r = 27.0;
            let start_a = std::f32::consts::FRAC_PI_4 * 3.0;
            let sweep = std::f32::consts::PI * 1.5;
            let n = ((val - d.min) / (d.max - d.min).max(1e-6)).clamp(0.0, 1.0);

            let steps = 36;
            let bg: Vec<Pos2> = (0..=steps)
                .map(|i| {
                    let a = start_a + sweep * (i as f32 / steps as f32);
                    pos2(c.x + a.cos() * r, c.y + a.sin() * r)
                })
                .collect();
            p.add(Shape::line(bg, Stroke::new(4.0, DIAL_RING_BG)));

            let active = ((n * steps as f32).round() as usize).max(1);
            if n > 0.004 {
                let fg: Vec<Pos2> = (0..=active)
                    .map(|i| {
                        let a = start_a + sweep * (n * (i as f32 / active as f32));
                        pos2(c.x + a.cos() * r, c.y + a.sin() * r)
                    })
                    .collect();
                p.add(Shape::line(fg, Stroke::new(4.2, MINT)));
            }

            p.circle_filled(c, 22.5, DIAL_CAP);
            let ang = start_a + sweep * n;
            p.line_segment([c, pos2(c.x + ang.cos() * 21.0, c.y + ang.sin() * 21.0)], Stroke::new(1.8, MINT));

            // Min / Max ticks below dial
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(RichText::new(d.min_lbl).font(mono(9.5)).color(TEXT_MUTED));
                ui.add_space(22.0);
                ui.label(RichText::new(d.max_lbl).font(mono(9.5)).color(TEXT_MUTED));
            });
        });
    });
    out
}

fn control_panel(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    let gain = pv(ins, "gain", 0.0);
    let ceil = pv(ins, "ceiling", -0.1);
    let la = pv(ins, "lookahead", 50.0);
    let dc_on = pv(ins, "remove_dc", 1.0) >= 0.5;
    let tp_on = pv(ins, "true_peak", 0.0) >= 0.5;

    egui::Frame::new().fill(CTRL_BG).inner_margin(egui::Margin::symmetric(12, 16)).show(ui, |ui| {
        ui.set_min_size(vec2(CTRL_W - 24.0, BODY_H - 32.0));
        ui.set_max_size(vec2(CTRL_W - 24.0, BODY_H - 32.0));

        // Top Row: Gain, Out Ceiling, Lookahead rotary dials
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if let Some(v) = mint_dial(
                ui,
                DialSpec {
                    title: "Gain",
                    val: gain,
                    min: 0.0,
                    max: 12.0,
                    default: 0.0,
                    min_lbl: "0",
                    max_lbl: "12",
                    val_text: format!("{gain:.1} dB"),
                },
            ) {
                set_p(app, tid, slot, "gain", v);
            }
            if let Some(v) = mint_dial(
                ui,
                DialSpec {
                    title: "Out Ceiling",
                    val: ceil,
                    min: -2.0,
                    max: 0.0,
                    default: -0.1,
                    min_lbl: "-2",
                    max_lbl: "0",
                    val_text: format!("{ceil:.1} dB"),
                },
            ) {
                set_p(app, tid, slot, "ceiling", v);
            }
            if let Some(v) = mint_dial(
                ui,
                DialSpec {
                    title: "Lookahead",
                    val: la,
                    min: 20.0,
                    max: 200.0,
                    default: 50.0,
                    min_lbl: "20",
                    max_lbl: "200",
                    val_text: format!("{la:.0} ms"),
                },
            ) {
                set_p(app, tid, slot, "lookahead", v);
            }
        });

        ui.add_space(16.0);

        // Bottom Row: Remove DC Offset, True Peak Detection, Optimal Lookahead
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.vertical(|ui| {
                ui.set_width(102.0);
                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                    ui.label(RichText::new("Remove\nDC Offset").size(10.5).color(TEXT_MUTED));
                    ui.add_space(4.0);
                    let lbl = if dc_on { "ON" } else { "OFF" };
                    let col = if dc_on { MINT } else { TEXT_MUTED };
                    if ui.add(egui::Button::new(RichText::new(lbl).size(11.0).color(col)).fill(PILL_BG).min_size(vec2(44.0, 22.0))).clicked() {
                        set_p(app, tid, slot, "remove_dc", if dc_on { 0.0 } else { 1.0 });
                    }
                });
            });

            ui.vertical(|ui| {
                ui.set_width(102.0);
                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                    ui.label(RichText::new("True Peak\nDetection").size(10.5).color(TEXT_MUTED));
                    ui.add_space(4.0);
                    let lbl = if tp_on { "ON" } else { "OFF" };
                    let col = if tp_on { MINT } else { TEXT_MUTED };
                    if ui.add(egui::Button::new(RichText::new(lbl).size(11.0).color(col)).fill(PILL_BG).min_size(vec2(44.0, 22.0))).clicked() {
                        set_p(app, tid, slot, "true_peak", if tp_on { 0.0 } else { 1.0 });
                    }
                });
            });

            ui.vertical(|ui| {
                ui.set_width(102.0);
                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                    ui.label(RichText::new("Optimal\nLookahead").size(10.5).color(TEXT_MUTED));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.label(RichText::new("20 ms").size(11.0).color(TEXT_MUTED));
                        if ui
                            .add(egui::Button::new(RichText::new("Apply").size(11.0).color(TEXT_MUTED)).fill(Color32::from_rgb(44, 62, 82)))
                            .clicked()
                        {
                            set_p(app, tid, slot, "lookahead", 20.0);
                        }
                    });
                });
            });
        });
    });
}
