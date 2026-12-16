//! Unified Logic-inspired hardware skins for all remaining built-in SoundCraft plugins.
//!
//! Every built-in effect and instrument without its own dedicated window gets a fixed-width
//! brushed faceplate, category-matched accent palette, tailored parametric hero display,
//! rotary arc knobs, segmented choice pills, illuminated toggle switches, and centered footer bar.

use super::{Color32, Rect, Sense, SoundApp, Stroke, Ui, json, mono, pos2, vec2};
use egui::{Align2, RichText};
use soundcraft_dsp::{Category, ParamInfo, PluginInfo, Taper, Unit};
use soundcraft_model::{Insert, TrackId};

// ── Palettes ─────────────────────────────────────────────────────────────────

#[derive(Clone, Copy)]
struct Theme {
    body: Color32,
    tray: Color32,
    accent: Color32,
    metallic_knobs: bool,
}

const FOOTER_BG: Color32 = Color32::from_rgb(24, 26, 30);
const TEXT_HI: Color32 = Color32::from_rgb(228, 234, 242);
const TEXT_MUTED: Color32 = Color32::from_rgb(142, 158, 178);
const KNOB_WELL: Color32 = Color32::from_rgb(36, 46, 58);

fn theme_for(info: &PluginInfo) -> Theme {
    if info.is_instrument {
        return Theme {
            body: Color32::from_rgb(25, 39, 56),
            tray: Color32::from_rgb(18, 28, 42),
            accent: Color32::from_rgb(66, 197, 245),
            metallic_knobs: true,
        };
    }
    match info.category {
        Category::Eq => Theme {
            body: Color32::from_rgb(18, 28, 41),
            tray: Color32::from_rgb(12, 20, 31),
            accent: Color32::from_rgb(106, 168, 224),
            metallic_knobs: false,
        },
        Category::Dynamics => Theme {
            body: Color32::from_rgb(26, 44, 66),
            tray: Color32::from_rgb(18, 30, 46),
            accent: Color32::from_rgb(122, 234, 156),
            metallic_knobs: true,
        },
        Category::Reverb => Theme {
            body: Color32::from_rgb(24, 24, 38),
            tray: Color32::from_rgb(16, 16, 28),
            accent: Color32::from_rgb(226, 44, 122),
            metallic_knobs: false,
        },
        Category::Delay | Category::Modulation => Theme {
            body: Color32::from_rgb(27, 46, 67),
            tray: Color32::from_rgb(18, 32, 48),
            accent: Color32::from_rgb(122, 234, 156),
            metallic_knobs: false,
        },
        Category::Harmonic => Theme {
            body: Color32::from_rgb(29, 40, 53),
            tray: Color32::from_rgb(20, 28, 38),
            accent: Color32::from_rgb(242, 174, 72),
            metallic_knobs: false,
        },
        Category::PitchShift => Theme {
            body: Color32::from_rgb(24, 32, 44),
            tray: Color32::from_rgb(16, 22, 32),
            accent: Color32::from_rgb(54, 200, 244),
            metallic_knobs: false,
        },
        Category::Dither | Category::Other | Category::Instrument => Theme {
            body: Color32::from_rgb(27, 37, 50),
            tray: Color32::from_rgb(19, 26, 36),
            accent: Color32::from_rgb(122, 234, 156),
            metallic_knobs: false,
        },
    }
}

/// Fixed window width tailored to parameter count so egui never grows the window on hover.
pub fn default_width(info: &PluginInfo) -> f32 {
    if info.id == "sampler" {
        return 660.0;
    }
    let n = info.params.len();
    if n <= 4 {
        448.0
    } else if n <= 9 {
        556.0
    } else {
        652.0
    }
}

fn cols_for(info: &PluginInfo) -> usize {
    let n = info.params.len();
    if n <= 4 {
        4.min(n.max(1))
    } else if n <= 9 {
        5
    } else {
        6
    }
}

fn pv(ins: &Insert, id: &str, default: f32) -> f32 {
    ins.params.get(id).copied().unwrap_or(default)
}

fn set_param(app: &mut SoundApp, tid: TrackId, slot: usize, instrument: bool, param_id: &str, val: f32) {
    if instrument {
        let _ = app.engine.execute_merged(
            "mix.instrument_param",
            &json!({"track": tid.0, "param": param_id, "value": val}),
            &format!("instrument_param:{}:{}", tid.0, param_id),
        );
    } else {
        let _ = app.engine.execute_merged(
            "mix.insert_param",
            &json!({"track": tid.0, "slot": slot, "param": param_id, "value": val}),
            &format!("param:{}:{slot}:{}", tid.0, param_id),
        );
        if let Some(pl) = &app.player {
            pl.editor_set_param(tid, slot, param_id, val);
        }
    }
}

/// Renders the skinned Logic-style faceplate for any built-in plugin.
pub fn show(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, instrument: bool, info: &PluginInfo, ins: &Insert) {
    let w = default_width(info) - 16.0;
    let theme = theme_for(info);
    let md = app.meters.get(&tid).cloned().unwrap_or_default();

    ui.vertical(|ui| {
        ui.set_width(w);
        egui::Frame::NONE.fill(theme.body).inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| {
            let inner_w = w - 28.0;
            ui.set_width(inner_w);

            // Sampler sample-drop strip stays integrated at top of its styled faceplate.
            if instrument && info.id == crate::sampler_window::SAMPLER {
                egui::Frame::NONE.fill(theme.tray).corner_radius(4.0).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                    crate::sampler_window::sample_strip(app, ui, tid, ins);
                });
                ui.add_space(8.0);
            }

            // Hero visual display tailored to the plugin / category.
            draw_hero(ui, inner_w, info, ins, theme, &md);
            ui.add_space(10.0);

            if info.params.is_empty() {
                // Zero-parameter utility plugins (e.g. Invert).
                egui::Frame::NONE.fill(theme.tray).corner_radius(4.0).inner_margin(egui::Margin::symmetric(12, 14)).show(ui, |ui| {
                    ui.set_width(inner_w - 24.0);
                    ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                        let badge = if info.id == "invert" { "Ø  180° PHASE INVERT ACTIVE" } else { "ACTIVE PROCESSOR" };
                        ui.label(RichText::new(badge).font(mono(12.0)).color(theme.accent));
                    });
                });
            } else {
                // Separate top-level choices/toggles cleanly or lay out in balanced fixed-width rows.
                let mut choice_or_toggle: Vec<&ParamInfo> = Vec::new();
                let mut continuous: Vec<&ParamInfo> = Vec::new();
                for p in info.params {
                    if !p.choices.is_empty() || p.unit == Unit::Toggle {
                        choice_or_toggle.push(p);
                    } else {
                        continuous.push(p);
                    }
                }

                // Controls tray for knobs.
                if !continuous.is_empty() {
                    let cols = cols_for(info);
                    let cell_w = (inner_w - 16.0) / cols as f32;
                    let knob_sz = if cols <= 4 {
                        52.0
                    } else if cols == 5 {
                        46.0
                    } else {
                        40.0
                    };
                    egui::Frame::NONE.fill(theme.tray).corner_radius(5.0).inner_margin(egui::Margin::symmetric(8, 10)).show(ui, |ui| {
                        for chunk in continuous.chunks(cols) {
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                for &p in chunk {
                                    let cur = pv(ins, p.id, p.default);
                                    if let Some(next) = draw_param_knob(ui, vec2(cell_w, knob_sz), p, cur, instrument, info.id, theme) {
                                        set_param(app, tid, slot, instrument, p.id, next);
                                    }
                                }
                            });
                            ui.add_space(8.0);
                        }
                    });
                }

                // Switches & choice selectors tray.
                if !choice_or_toggle.is_empty() {
                    if !continuous.is_empty() {
                        ui.add_space(8.0);
                    }
                    egui::Frame::NONE.fill(theme.tray).corner_radius(5.0).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                        ui.set_width(inner_w - 20.0);
                        let per_row = if choice_or_toggle.len() <= 3 { choice_or_toggle.len() } else { 3 };
                        let col_w = (inner_w - 20.0) / per_row as f32;
                        for chunk in choice_or_toggle.chunks(per_row) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                for &p in chunk {
                                    let cur = pv(ins, p.id, p.default);
                                    if let Some(next) = draw_choice_or_toggle(ui, col_w, tid, slot, p, cur, theme) {
                                        set_param(app, tid, slot, instrument, p.id, next);
                                    }
                                }
                            });
                            ui.add_space(4.0);
                        }
                    });
                }
            }
        });

        footer_bar(ui, w, info.name);
    });
}

// ── Hero Visualizations ──────────────────────────────────────────────────────

fn draw_hero(ui: &mut Ui, w: f32, info: &PluginInfo, ins: &Insert, theme: Theme, md: &crate::MeterDisplay) {
    match info.id {
        "eq_1band" => hero_eq1(ui, w, ins, theme),
        "expander_gate" => hero_gate(ui, w, ins, theme, md),
        "maximizer" => hero_maximizer(ui, w, ins, theme, md),
        "room_reverb" | "plate_reverb" => hero_reverb(ui, w, ins, theme),
        "mod_delay" => hero_delay(ui, w, ins, theme),
        "auto_pan" | "flanger" | "phaser" | "ring_mod" | "freq_shifter" => hero_modulation(ui, w, info.id, ins, theme),
        "saturator" | "lofi" | "rectifier" | "subharmonic" => hero_waveshaper(ui, w, info.id, ins, theme),
        "pitch_shifter" => hero_pitch(ui, w, ins, theme),
        "signal_generator" => hero_siggen(ui, w, ins, theme),
        _ => hero_meters_banner(ui, w, info, theme, md),
    }
}

fn hero_frame(ui: &mut Ui, w: f32, h: f32) -> (Rect, egui::Painter) {
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 4.0, Color32::from_rgb(11, 18, 28));
    p.rect_stroke(r, 4.0, Stroke::new(1.0, Color32::from_rgb(42, 58, 76)), egui::StrokeKind::Inside);
    (r, p)
}

fn hero_eq1(ui: &mut Ui, w: f32, ins: &Insert, theme: Theme) {
    let (r, p) = hero_frame(ui, w, 108.0);
    // Horizontal grid lines (-12, 0, +12 dB)
    for db in [-12.0f32, 0.0, 12.0] {
        let y = r.center().y - db / 18.0 * r.height() * 0.46;
        let col = if db == 0.0 { Color32::from_rgb(56, 76, 98) } else { Color32::from_rgb(28, 40, 54) };
        p.line_segment([pos2(r.min.x + 4.0, y), pos2(r.max.x - 4.0, y)], Stroke::new(1.0, col));
    }
    let n = 140;
    let freqs: Vec<f32> = (0..n).map(|i| 20.0 * 1000.0_f32.powf(i as f32 / (n - 1) as f32)).collect();
    let params: Vec<(&str, f32)> = ins.params.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    let resp = soundcraft_dsp::eq1_response(&params, &freqs, 48_000.0);
    let mut pts: Vec<egui::Pos2> = Vec::with_capacity(n);
    for (i, db) in resp.iter().enumerate() {
        let x = r.min.x + 6.0 + (r.width() - 12.0) * i as f32 / (n - 1) as f32;
        let y = r.center().y - db.clamp(-18.0, 18.0) / 18.0 * r.height() * 0.46;
        pts.push(pos2(x, y));
    }
    // Translucent fill under curve
    let base_y = r.center().y;
    for pair in pts.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let fill = Color32::from_rgba_unmultiplied(theme.accent.r(), theme.accent.g(), theme.accent.b(), 36);
        p.add(egui::Shape::convex_polygon(vec![a, b, pos2(b.x, base_y), pos2(a.x, base_y)], fill, Stroke::NONE));
    }
    p.add(egui::Shape::line(pts, Stroke::new(2.0, theme.accent)));
    p.text(pos2(r.min.x + 8.0, r.max.y - 10.0), Align2::LEFT_CENTER, "20 Hz", mono(8.5), TEXT_MUTED);
    p.text(pos2(r.center().x, r.max.y - 10.0), Align2::CENTER_CENTER, "1 kHz", mono(8.5), TEXT_MUTED);
    p.text(pos2(r.max.x - 8.0, r.max.y - 10.0), Align2::RIGHT_CENTER, "20 kHz", mono(8.5), TEXT_MUTED);
}

fn hero_gate(ui: &mut Ui, w: f32, ins: &Insert, theme: Theme, md: &crate::MeterDisplay) {
    let (r, p) = hero_frame(ui, w, 96.0);
    let thresh = pv(ins, "threshold", -40.0);
    let ratio = pv(ins, "ratio", 4.0).max(1.0);
    let range = pv(ins, "range", -40.0);
    // Transfer curve in left 70%
    let gx0 = r.min.x + 12.0;
    let gx1 = r.min.x + r.width() * 0.68;
    let gy0 = r.min.y + 10.0;
    let gy1 = r.max.y - 12.0;
    p.line_segment([pos2(gx0, gy1), pos2(gx1, gy0)], Stroke::new(1.0, Color32::from_rgb(36, 50, 66)));
    let mut pts = Vec::with_capacity(48);
    for i in 0..48 {
        let t = i as f32 / 47.0;
        let in_db = -60.0 + t * 60.0;
        let out_db = if in_db < thresh { (thresh - (thresh - in_db) * ratio).max(in_db + range).max(-60.0) } else { in_db };
        let x = gx0 + (in_db + 60.0) / 60.0 * (gx1 - gx0);
        let y = gy1 - ((out_db + 60.0) / 60.0).clamp(0.0, 1.0) * (gy1 - gy0);
        pts.push(pos2(x, y));
    }
    p.add(egui::Shape::line(pts, Stroke::new(2.0, theme.accent)));
    // Right-side GR bar
    let mx = gx1 + 20.0;
    let mw = (r.max.x - mx - 12.0).max(24.0);
    p.text(pos2(mx, gy0 + 4.0), Align2::LEFT_CENTER, "GAIN REDUCTION", mono(8.5), TEXT_MUTED);
    let bar = Rect::from_min_size(pos2(mx, gy0 + 18.0), vec2(mw, 14.0));
    p.rect_filled(bar, 2.0, Color32::from_rgb(20, 30, 42));
    let gr_norm = (md.gr.abs() / 30.0).clamp(0.0, 1.0);
    p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * gr_norm, bar.height())), 2.0, Color32::from_rgb(236, 150, 64));
    p.text(pos2(mx, gy0 + 48.0), Align2::LEFT_CENTER, format!("THRESH  {thresh:.1} dB"), mono(9.5), TEXT_HI);
    p.text(pos2(mx, gy0 + 64.0), Align2::LEFT_CENTER, format!("RATIO   {ratio:.1}:1"), mono(9.5), theme.accent);
}

fn hero_maximizer(ui: &mut Ui, w: f32, ins: &Insert, theme: Theme, md: &crate::MeterDisplay) {
    let (r, p) = hero_frame(ui, w, 86.0);
    let thresh = pv(ins, "threshold", -3.0);
    let ceil = pv(ins, "ceiling", -0.3);
    let in_db = md.level.first().copied().unwrap_or(-60.0);
    let out_db = md.level.get(1).copied().unwrap_or(in_db);
    let rows = [
        ("INPUT", ((in_db + 60.0) / 60.0).clamp(0.0, 1.0), theme.accent, format!("{in_db:.1} dB")),
        ("REDUCTION", (md.gr.abs() / 24.0).clamp(0.0, 1.0), Color32::from_rgb(240, 148, 66), format!("-{:.1} dB", md.gr.abs())),
        ("OUTPUT", ((out_db + 60.0) / 60.0).clamp(0.0, 1.0), Color32::from_rgb(92, 198, 242), format!("{out_db:.1} dB")),
    ];
    for (idx, (lbl, norm, col, val)) in rows.iter().enumerate() {
        let y = r.min.y + 14.0 + idx as f32 * 22.0;
        p.text(pos2(r.min.x + 10.0, y + 6.0), Align2::LEFT_CENTER, *lbl, mono(8.5), TEXT_MUTED);
        let bx = r.min.x + 84.0;
        let bw = (r.width() - 166.0).max(80.0);
        let bar = Rect::from_min_size(pos2(bx, y), vec2(bw, 12.0));
        p.rect_filled(bar, 2.0, Color32::from_rgb(20, 30, 42));
        if *norm > 0.005 {
            p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * *norm, bar.height())), 2.0, *col);
        }
        p.text(pos2(r.max.x - 10.0, y + 6.0), Align2::RIGHT_CENTER, val, mono(9.0), TEXT_HI);
    }
    let _ = (thresh, ceil);
}

fn hero_reverb(ui: &mut Ui, w: f32, ins: &Insert, theme: Theme) {
    let (r, p) = hero_frame(ui, w, 96.0);
    let decay = pv(ins, "decay", 1.8).clamp(0.1, 12.0);
    let predelay = pv(ins, "predelay", 15.0).clamp(0.0, 200.0);
    let pre_frac = (predelay / 200.0) * 0.25;
    let x0 = r.min.x + 12.0;
    let x1 = r.max.x - 12.0;
    let y0 = r.min.y + 14.0;
    let y1 = r.max.y - 16.0;
    let tail_x0 = x0 + (x1 - x0) * pre_frac;
    // Early reflection impulses
    for i in 0..5 {
        let ix = x0 + (tail_x0 - x0).max(16.0) * (i as f32 + 0.5) / 5.0;
        let ih = (y1 - y0) * (0.45 - i as f32 * 0.06);
        p.line_segment([pos2(ix, y1), pos2(ix, y1 - ih)], Stroke::new(2.0, Color32::from_rgb(160, 120, 220)));
    }
    // Exponential reverb tail
    let steps = 64;
    let mut pts = Vec::with_capacity(steps);
    let rate = 3.2 / decay.sqrt();
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32;
        let x = tail_x0 + t * (x1 - tail_x0);
        let env = (-t * rate * 2.2).exp();
        let y = y1 - env * (y1 - y0) * 0.85;
        pts.push(pos2(x, y));
    }
    let fill = Color32::from_rgba_unmultiplied(theme.accent.r(), theme.accent.g(), theme.accent.b(), 44);
    for pair in pts.windows(2) {
        p.add(egui::Shape::convex_polygon(vec![pair[0], pair[1], pos2(pair[1].x, y1), pos2(pair[0].x, y1)], fill, Stroke::NONE));
    }
    p.add(egui::Shape::line(pts, Stroke::new(2.0, theme.accent)));
    p.text(pos2(x0, r.max.y - 7.0), Align2::LEFT_CENTER, format!("PRE-DELAY {predelay:.0} ms"), mono(8.5), TEXT_MUTED);
    p.text(pos2(x1, r.max.y - 7.0), Align2::RIGHT_CENTER, format!("DECAY {decay:.2} s"), mono(8.5), theme.accent);
}

fn hero_delay(ui: &mut Ui, w: f32, ins: &Insert, theme: Theme) {
    let (r, p) = hero_frame(ui, w, 92.0);
    let fb = (pv(ins, "feedback", 35.0) / 100.0).clamp(0.0, 0.95);
    let delay_ms = pv(ins, "delay_ms", 250.0);
    let x0 = r.min.x + 16.0;
    let x1 = r.max.x - 16.0;
    let y1 = r.max.y - 16.0;
    let max_h = r.height() - 32.0;
    let taps = 8;
    for i in 0..taps {
        let x = x0 + (x1 - x0) * (i as f32 / (taps - 1) as f32);
        let amp = fb.powi(i);
        let h = (amp * max_h).max(3.0);
        let bar = Rect::from_min_max(pos2(x - 6.0, y1 - h), pos2(x + 6.0, y1));
        let alpha = (255.0 * (0.35 + 0.65 * amp)) as u8;
        p.rect_filled(bar, 2.0, Color32::from_rgba_unmultiplied(theme.accent.r(), theme.accent.g(), theme.accent.b(), alpha));
    }
    p.text(pos2(x0, r.min.y + 10.0), Align2::LEFT_CENTER, format!("DELAY {delay_ms:.0} ms"), mono(9.0), TEXT_HI);
    p.text(pos2(x1, r.min.y + 10.0), Align2::RIGHT_CENTER, format!("FEEDBACK {:.0}%", fb * 100.0), mono(9.0), theme.accent);
}

fn hero_modulation(ui: &mut Ui, w: f32, id: &str, ins: &Insert, theme: Theme) {
    let (r, p) = hero_frame(ui, w, 90.0);
    let rate = pv(ins, "rate", pv(ins, "freq", 1.0)).clamp(0.05, 20.0);
    let depth = (pv(ins, "depth", pv(ins, "mix", 50.0)) / 100.0).clamp(0.05, 1.0);
    let x0 = r.min.x + 12.0;
    let x1 = r.max.x - 12.0;
    let cy = r.center().y;
    let amp = r.height() * 0.34 * depth;
    p.line_segment([pos2(x0, cy), pos2(x1, cy)], Stroke::new(1.0, Color32::from_rgb(32, 46, 62)));
    let cycles = (1.5 + rate.ln().max(0.0) * 1.4).clamp(1.5, 6.0);
    let n = 110;
    let mut pts_l = Vec::with_capacity(n);
    let mut pts_r = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / (n - 1) as f32;
        let x = x0 + t * (x1 - x0);
        let ph = t * cycles * std::f32::consts::TAU;
        let yl = cy - ph.sin() * amp;
        let yr = cy - (ph + std::f32::consts::FRAC_PI_2).sin() * amp * 0.8;
        pts_l.push(pos2(x, yl));
        pts_r.push(pos2(x, yr));
    }
    p.add(egui::Shape::line(pts_r, Stroke::new(1.2, Color32::from_rgba_unmultiplied(92, 180, 232, 130))));
    p.add(egui::Shape::line(pts_l, Stroke::new(2.0, theme.accent)));
    let tag = match id {
        "auto_pan" => "STEREO PAN LFO",
        "flanger" => "COMB SWEEP",
        "phaser" => "ALL-PASS NOTCH SWEEP",
        "ring_mod" => "CARRIER MODULATION",
        _ => "FREQUENCY SHIFT",
    };
    p.text(pos2(x0, r.min.y + 10.0), Align2::LEFT_CENTER, tag, mono(8.5), TEXT_MUTED);
}

fn hero_waveshaper(ui: &mut Ui, w: f32, id: &str, ins: &Insert, theme: Theme) {
    let (r, p) = hero_frame(ui, w, 92.0);
    let drive = pv(ins, "drive", pv(ins, "gain", 6.0));
    let x0 = r.min.x + 14.0;
    let x1 = r.max.x - 14.0;
    let cy = r.center().y;
    let amp = r.height() * 0.36;
    p.line_segment([pos2(x0, cy), pos2(x1, cy)], Stroke::new(1.0, Color32::from_rgb(34, 46, 60)));
    p.line_segment([pos2(r.center().x, r.min.y + 8.0), pos2(r.center().x, r.max.y - 8.0)], Stroke::new(1.0, Color32::from_rgb(34, 46, 60)));
    let n = 100;
    let mut pts = Vec::with_capacity(n);
    let k = (1.0 + drive.max(0.0) * 0.35).clamp(1.0, 12.0);
    for i in 0..n {
        let u = (i as f32 / (n - 1) as f32) * 2.0 - 1.0;
        let y_val = match id {
            "lofi" => {
                let bits = pv(ins, "bits", 8.0).clamp(2.0, 16.0);
                let steps = (bits * 1.5).clamp(3.0, 24.0);
                (u * steps).round() / steps
            }
            "rectifier" => u.abs() * 2.0 - 1.0,
            "subharmonic" => (u * std::f32::consts::PI).sin() * 0.6 + (u * std::f32::consts::TAU).sin() * 0.4,
            _ => (u * k).tanh(),
        };
        let x = x0 + (u + 1.0) * 0.5 * (x1 - x0);
        let y = cy - y_val.clamp(-1.0, 1.0) * amp;
        pts.push(pos2(x, y));
    }
    p.add(egui::Shape::line(pts, Stroke::new(2.0, theme.accent)));
    p.text(pos2(x0, r.min.y + 10.0), Align2::LEFT_CENTER, "TRANSFER RESPONSE", mono(8.5), TEXT_MUTED);
}

fn hero_pitch(ui: &mut Ui, w: f32, ins: &Insert, theme: Theme) {
    let (r, p) = hero_frame(ui, w, 78.0);
    let semi = pv(ins, "semitones", 0.0);
    let cents = pv(ins, "cents", 0.0);
    p.text(pos2(r.center().x, r.min.y + 26.0), Align2::CENTER_CENTER, format!("{semi:+.1} st   {cents:+.0} ct"), mono(18.0), theme.accent);
    let bar = Rect::from_min_size(pos2(r.min.x + 20.0, r.max.y - 22.0), vec2(r.width() - 40.0, 8.0));
    p.rect_filled(bar, 4.0, Color32::from_rgb(20, 30, 42));
    let norm = ((semi + 12.0) / 24.0).clamp(0.0, 1.0);
    let cx = bar.center().x;
    let tx = bar.min.x + norm * bar.width();
    p.rect_filled(Rect::from_min_max(pos2(cx.min(tx), bar.min.y), pos2(cx.max(tx), bar.max.y)), 3.0, theme.accent);
}

fn hero_siggen(ui: &mut Ui, w: f32, ins: &Insert, theme: Theme) {
    let (r, p) = hero_frame(ui, w, 82.0);
    let shape = pv(ins, "waveform", 0.0).round() as i32;
    let x0 = r.min.x + 14.0;
    let x1 = r.max.x - 14.0;
    let cy = r.center().y;
    let amp = r.height() * 0.34;
    let n = 100;
    let mut pts = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / (n - 1) as f32;
        let ph = (t * 3.0).fract();
        let v = match shape {
            0 => (ph * std::f32::consts::TAU).sin(),
            1 => {
                if ph < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            2 => ph * 2.0 - 1.0,
            3 => 1.0 - (ph * 2.0 - 1.0).abs() * 2.0,
            _ => ((i as f32 * 12.9898).sin() * 43_758.547).fract() * 2.0 - 1.0,
        };
        pts.push(pos2(x0 + t * (x1 - x0), cy - v * amp));
    }
    p.add(egui::Shape::line(pts, Stroke::new(2.0, theme.accent)));
}

fn hero_meters_banner(ui: &mut Ui, w: f32, info: &PluginInfo, theme: Theme, md: &crate::MeterDisplay) {
    let (r, p) = hero_frame(ui, w, 52.0);
    let l_db = md.level.first().copied().unwrap_or(-60.0);
    let r_db = md.level.get(1).copied().unwrap_or(l_db);
    let cat = format!("{:?}", info.category).to_uppercase();
    p.text(pos2(r.min.x + 12.0, r.min.y + 16.0), Align2::LEFT_CENTER, info.short_name.to_uppercase(), mono(11.0), TEXT_HI);
    p.text(pos2(r.min.x + 12.0, r.max.y - 14.0), Align2::LEFT_CENTER, cat, mono(8.5), theme.accent);

    let mx = r.min.x + 150.0;
    let mw = (r.max.x - mx - 14.0).max(80.0);
    for (idx, (lbl, db)) in [("L", l_db), ("R", r_db)].iter().enumerate() {
        let y = r.min.y + 12.0 + idx as f32 * 16.0;
        p.text(pos2(mx - 12.0, y + 5.0), Align2::RIGHT_CENTER, *lbl, mono(8.5), TEXT_MUTED);
        let bar = Rect::from_min_size(pos2(mx, y), vec2(mw, 10.0));
        p.rect_filled(bar, 2.0, Color32::from_rgb(20, 30, 42));
        let norm = ((*db + 60.0) / 60.0).clamp(0.0, 1.0);
        if norm > 0.01 {
            p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * norm, bar.height())), 2.0, theme.accent);
        }
    }
}

// ── Hardware Controls ────────────────────────────────────────────────────────

fn draw_param_knob(ui: &mut Ui, dims: egui::Vec2, p: &ParamInfo, val: f32, instrument: bool, plugin_id: &str, theme: Theme) -> Option<f32> {
    let (cell_w, knob_sz) = (dims.x, dims.y);
    let mut changed = None;
    let label_text = crate::localization::text(p.name);
    let val_text = if instrument { crate::sampler_window::format_param(plugin_id, p, val) } else { p.format(val) };
    let whole = instrument && crate::sampler_window::whole_number(plugin_id, p.id);
    let is_log = p.taper == Taper::Log && p.min > 0.0;

    ui.vertical(|ui| {
        ui.set_width(cell_w);
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.label(RichText::new(label_text).font(mono(9.0)).color(TEXT_MUTED));
            ui.label(RichText::new(val_text).font(mono(10.0)).color(theme.accent));
            ui.add_space(2.0);
            let (rect, resp) = ui.allocate_exact_size(vec2(knob_sz, knob_sz), Sense::click_and_drag());

            let norm = if is_log {
                let lo = p.min.max(1e-4).ln();
                let hi = p.max.max(p.min + 1e-4).ln();
                ((val.max(p.min).ln() - lo) / (hi - lo)).clamp(0.0, 1.0)
            } else {
                let span = (p.max - p.min).max(1e-6);
                ((val - p.min) / span).clamp(0.0, 1.0)
            };

            let mut next_norm = norm;
            if resp.dragged() {
                let sens = if ui.input(|i| i.modifiers.shift) { 0.0015 } else { 0.0055 };
                next_norm = (norm - resp.drag_delta().y * sens).clamp(0.0, 1.0);
            }
            if resp.double_clicked() || (resp.clicked() && ui.input(|i| i.modifiers.alt)) {
                changed = Some(p.default);
            } else if (next_norm - norm).abs() > 1e-5 {
                let raw = if is_log {
                    let lo = p.min.max(1e-4).ln();
                    let hi = p.max.max(p.min + 1e-4).ln();
                    (lo + next_norm * (hi - lo)).exp()
                } else {
                    p.min + next_norm * (p.max - p.min)
                };
                let snapped = if whole { raw.round() } else { raw };
                changed = Some(snapped.clamp(p.min, p.max));
            }

            paint_knob(ui, rect, norm, theme);
        });
    });
    changed
}

fn paint_knob(ui: &Ui, rect: Rect, norm: f32, theme: Theme) {
    let painter = ui.painter_at(rect);
    let c = rect.center();
    let r = rect.width() * 0.44;
    let a0 = 135.0_f32.to_radians();
    let sweep = 270.0_f32.to_radians();

    // Background arc
    let steps = 28;
    let bg_pts: Vec<egui::Pos2> = (0..=steps)
        .map(|i| {
            let a = a0 + sweep * (i as f32 / steps as f32);
            pos2(c.x + a.cos() * r, c.y + a.sin() * r)
        })
        .collect();
    painter.add(egui::Shape::line(bg_pts, Stroke::new(3.0, Color32::from_rgb(16, 22, 30))));

    // Active accent arc
    let active_steps = ((norm * steps as f32).round() as usize).max(1);
    if norm > 0.005 {
        let fg_pts: Vec<egui::Pos2> = (0..=active_steps)
            .map(|i| {
                let a = a0 + sweep * (i as f32 / steps as f32);
                pos2(c.x + a.cos() * r, c.y + a.sin() * r)
            })
            .collect();
        painter.add(egui::Shape::line(fg_pts, Stroke::new(3.0, theme.accent)));
    }

    // Knob cap
    let cap_r = r * 0.78;
    if theme.metallic_knobs {
        painter.circle_filled(c, cap_r, Color32::from_rgb(154, 160, 168));
        painter.circle_stroke(c, cap_r, Stroke::new(1.5, Color32::from_rgb(68, 74, 82)));
        painter.circle_filled(c, cap_r * 0.84, Color32::from_rgb(176, 182, 190));
    } else {
        painter.circle_filled(c, cap_r, KNOB_WELL);
        painter.circle_stroke(c, cap_r, Stroke::new(1.2, Color32::from_rgb(14, 20, 28)));
    }

    // Pointer line
    let ang = a0 + sweep * norm;
    let ptr_col = if theme.metallic_knobs { Color32::from_rgb(24, 28, 34) } else { theme.accent };
    painter.line_segment(
        [pos2(c.x + ang.cos() * cap_r * 0.25, c.y + ang.sin() * cap_r * 0.25), pos2(c.x + ang.cos() * cap_r * 0.92, c.y + ang.sin() * cap_r * 0.92)],
        Stroke::new(2.0, ptr_col),
    );
}

fn draw_choice_or_toggle(ui: &mut Ui, col_w: f32, tid: TrackId, slot: usize, p: &ParamInfo, cur: f32, theme: Theme) -> Option<f32> {
    let mut changed = None;
    let label_text = crate::localization::text(p.name);
    ui.vertical(|ui| {
        ui.set_width(col_w);
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.label(RichText::new(label_text).font(mono(9.0)).color(TEXT_MUTED));
            ui.add_space(3.0);
            if p.unit == Unit::Toggle {
                let on = cur >= 0.5;
                let fill = if on { theme.accent } else { Color32::from_rgb(38, 48, 62) };
                let tc = if on { Color32::from_rgb(14, 20, 26) } else { TEXT_HI };
                let btn =
                    egui::Button::new(RichText::new(if on { "ON" } else { "OFF" }).font(mono(10.0)).color(tc)).fill(fill).min_size(vec2(56.0, 22.0));
                if ui.add(btn).clicked() {
                    changed = Some(if on { 0.0 } else { 1.0 });
                }
            } else if p.choices.len() <= 4 {
                let mut idx = cur.round().max(0.0) as usize;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (i, choice) in p.choices.iter().enumerate() {
                        let active = i == idx;
                        let fill = if active { theme.accent } else { Color32::from_rgb(34, 44, 58) };
                        let tc = if active { Color32::from_rgb(14, 20, 26) } else { TEXT_HI };
                        let txt = crate::localization::text(choice);
                        let resp = ui.add(egui::Button::new(RichText::new(txt).font(mono(9.0)).color(tc)).fill(fill));
                        if resp.clicked() {
                            if ui.input(|inp| inp.modifiers.alt) {
                                changed = Some(p.default);
                            } else {
                                idx = i;
                                changed = Some(idx as f32);
                            }
                        }
                    }
                });
            } else {
                let mut idx = cur.round().max(0.0) as usize;
                let sel = p.choices.get(idx).copied().unwrap_or("?");
                let sel_txt = crate::localization::text(sel);
                let resp = egui::ComboBox::from_id_salt(("fxskin_cb", tid.0, slot, p.id))
                    .width((col_w - 16.0).max(96.0))
                    .selected_text(RichText::new(sel_txt).font(mono(9.5)))
                    .show_ui(ui, |ui| {
                        for (i, c) in p.choices.iter().enumerate() {
                            ui.selectable_value(&mut idx, i, crate::localization::text(c));
                        }
                    });
                if resp.response.clicked() && ui.input(|inp| inp.modifiers.alt) {
                    changed = Some(p.default);
                    egui::Popup::close_all(ui.ctx());
                } else if (idx as f32 - cur).abs() > 0.1 {
                    changed = Some(idx as f32);
                }
            }
        });
    });
    changed
}

fn footer_bar(ui: &mut Ui, width: f32, title: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, FOOTER_BG);
    p.text(r.center(), Align2::CENTER_CENTER, title, egui::FontId::proportional(14.5), Color32::WHITE);
}
