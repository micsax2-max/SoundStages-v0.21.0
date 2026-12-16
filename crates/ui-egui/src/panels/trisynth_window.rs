//! Custom ES2-inspired metallic-silver & deep-navy UI for the built-in `TriSynth` 3-Oscillator
//! Polyphonic Vector/Subtractive Synthesizer.

use crate::SoundApp;
use crate::theme::{bold, mono};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_model::{Insert, TrackId};

pub const TRISYNTH: &str = "trisynth";

const PLATE_BG: Color32 = Color32::from_rgb(166, 176, 186);
const PLATE_DARK: Color32 = Color32::from_rgb(132, 142, 154);
const WELL_BG: Color32 = Color32::from_rgb(14, 24, 34);
const WELL_BORDER: Color32 = Color32::from_rgb(38, 66, 86);
const LED_ORANGE: Color32 = Color32::from_rgb(242, 148, 42);
const LED_GREEN: Color32 = Color32::from_rgb(76, 224, 96);
const LED_CYAN: Color32 = Color32::from_rgb(72, 198, 236);
const INK_DARK: Color32 = Color32::from_rgb(20, 24, 30);

fn get_p(ins: &Insert, id: &str, def: f32) -> f32 {
    ins.params.get(id).copied().unwrap_or(def)
}

fn set_p(app: &mut SoundApp, tid: TrackId, _slot: usize, id: &str, value: f32) {
    let _ = app.engine.execute_merged(
        "mix.instrument_param",
        &json!({"track": tid.0, "param": id, "value": value}),
        &format!("instrument_param:{}:{id}", tid.0),
    );
}

/// Apply one of the built-in TriSynth factory presets.
fn apply_preset(app: &mut SoundApp, tid: TrackId, _slot: usize, name: &str) {
    let pairs: &[(&str, f32)] = match name {
        "Warm Analog Pad" => &[
            ("voice_mode", 3.0),
            ("analog", 35.0),
            ("osc1_wave", 0.0),
            ("osc2_wave", 0.0),
            ("osc2_detune", 14.0),
            ("osc3_wave", 3.0),
            ("osc3_semi", -12.0),
            ("mix_x", 50.0),
            ("mix_y", 38.0),
            ("cutoff", 1200.0),
            ("resonance", 18.0),
            ("drive", 20.0),
            ("filter_env", 30.0),
            ("f_attack", 420.0),
            ("f_decay", 900.0),
            ("f_sustain", 55.0),
            ("f_release", 1400.0),
            ("a_attack", 380.0),
            ("a_decay", 600.0),
            ("a_sustain", 82.0),
            ("a_release", 1600.0),
            ("chorus", 65.0),
            ("sine_level", 25.0),
            ("distortion", 0.0),
        ],
        "Supersaw Lead" => &[
            ("voice_mode", 3.0),
            ("analog", 22.0),
            ("osc1_wave", 0.0),
            ("osc2_wave", 0.0),
            ("osc2_semi", 0.0),
            ("osc2_detune", 18.0),
            ("osc3_wave", 0.0),
            ("osc3_semi", 12.0),
            ("osc3_detune", -14.0),
            ("mix_x", 50.0),
            ("mix_y", 30.0),
            ("cutoff", 4800.0),
            ("resonance", 28.0),
            ("drive", 35.0),
            ("filter_env", 45.0),
            ("f_attack", 4.0),
            ("f_decay", 260.0),
            ("f_sustain", 50.0),
            ("a_attack", 3.0),
            ("a_sustain", 85.0),
            ("a_release", 280.0),
            ("chorus", 50.0),
            ("distortion", 15.0),
        ],
        "Deep Sub Bass" => &[
            ("voice_mode", 2.0),
            ("glide", 45.0),
            ("osc1_wave", 2.0),
            ("osc2_wave", 1.0),
            ("osc2_semi", -12.0),
            ("osc3_wave", 0.0),
            ("osc3_semi", -12.0),
            ("mix_x", 35.0),
            ("mix_y", 25.0),
            ("cutoff", 420.0),
            ("resonance", 20.0),
            ("drive", 45.0),
            ("filter_env", 35.0),
            ("f_attack", 2.0),
            ("f_decay", 180.0),
            ("f_sustain", 20.0),
            ("a_attack", 2.0),
            ("a_sustain", 90.0),
            ("a_release", 140.0),
            ("sine_level", 75.0),
            ("chorus", 0.0),
            ("distortion", 20.0),
        ],
        "Pluck Keys" => &[
            ("voice_mode", 0.0),
            ("osc1_wave", 3.0),
            ("osc2_wave", 0.0),
            ("osc2_semi", 12.0),
            ("osc3_wave", 2.0),
            ("mix_x", 45.0),
            ("mix_y", 20.0),
            ("cutoff", 620.0),
            ("resonance", 26.0),
            ("drive", 15.0),
            ("filter_env", 68.0),
            ("f_attack", 1.0),
            ("f_decay", 220.0),
            ("f_sustain", 5.0),
            ("f_release", 240.0),
            ("a_attack", 1.0),
            ("a_decay", 340.0),
            ("a_sustain", 15.0),
            ("a_release", 280.0),
            ("chorus", 35.0),
            ("distortion", 0.0),
        ],
        _ => &[
            ("voice_mode", 0.0),
            ("analog", 15.0),
            ("glide", 5.0),
            ("osc1_wave", 0.0),
            ("osc1_semi", 0.0),
            ("osc2_wave", 0.0),
            ("osc2_semi", 0.0),
            ("osc2_detune", 7.0),
            ("osc3_wave", 1.0),
            ("osc3_semi", -12.0),
            ("mix_x", 50.0),
            ("mix_y", 35.0),
            ("cutoff", 2600.0),
            ("resonance", 22.0),
            ("drive", 18.0),
            ("filter_env", 38.0),
            ("a_attack", 6.0),
            ("a_sustain", 75.0),
            ("a_release", 380.0),
            ("chorus", 25.0),
            ("sine_level", 20.0),
            ("distortion", 0.0),
        ],
    };
    for &(id, val) in pairs {
        let _ = app.run("mix.instrument_param", json!({"track": tid.0, "param": id, "value": val}));
    }
}

/// Render the full custom TriSynth interface inside its plugin window.
pub fn show(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    ui.set_min_width(690.0);
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

    // 1. Top Voice Mode & Presets Bar.
    top_mode_bar(app, ui, tid, slot, ins);

    // 2. Upper Metallic Synth Plate: Oscillators + Triangle Mixer | Circular Filter Wheel | Output & XY Pad.
    egui::Frame::NONE.fill(PLATE_BG).stroke(Stroke::new(1.0, Color32::from_rgb(80, 90, 100))).inner_margin(egui::Margin::symmetric(10, 8)).show(
        ui,
        |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                oscillators_and_triangle(app, ui, tid, slot, ins);
                filter_wheel(app, ui, tid, slot, ins);
                output_and_xy(app, ui, tid, slot, ins);
            });
        },
    );

    // 3. Middle Dark-Navy Modulation Matrix Strip.
    mod_matrix_strip(app, ui, tid, slot, ins);

    // 4. Bottom Metallic LFO & Dual ADSR Envelopes Strip.
    lfo_and_envelopes_strip(app, ui, tid, slot, ins);
}

fn top_mode_bar(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    egui::Frame::NONE.fill(Color32::from_rgb(36, 40, 46)).inner_margin(egui::Margin::symmetric(10, 5)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("TriSynth").strong().size(13.0).color(Color32::from_rgb(228, 236, 246)));
            ui.add_space(12.0);
            let cur_mode = get_p(ins, "voice_mode", 0.0).round() as usize;
            for (i, label) in ["Poly", "Mono", "Legato", "Unison"].iter().enumerate() {
                let on = cur_mode == i;
                let (r, resp) = ui.allocate_exact_size(vec2(52.0, 18.0), Sense::click());
                let fill = if on { Color32::from_rgb(56, 62, 72) } else { Color32::from_rgb(28, 31, 36) };
                ui.painter().rect(r, CornerRadius::same(3), fill, Stroke::new(1.0, Color32::from_rgb(66, 72, 82)), StrokeKind::Inside);
                ui.painter().circle_filled(pos2(r.min.x + 8.0, r.center().y), 3.0, if on { LED_ORANGE } else { Color32::from_rgb(70, 74, 80) });
                ui.painter().text(pos2(r.min.x + 15.0, r.center().y), Align2::LEFT_CENTER, *label, bold(9.5), Color32::from_rgb(220, 226, 234));
                if resp.clicked() {
                    set_p(app, tid, slot, "voice_mode", i as f32);
                    app.engine.end_merge();
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button(egui::RichText::new("Presets ▾").size(10.5), |ui| {
                    for name in ["Init Saw", "Warm Analog Pad", "Supersaw Lead", "Deep Sub Bass", "Pluck Keys"] {
                        if ui.button(name).clicked() {
                            apply_preset(app, tid, slot, name);
                            ui.close();
                        }
                    }
                });
            });
        });
    });
}

/// Custom metallic rotary knob with glowing orange arc indicator.
struct KnobSpec<'a> {
    id: &'a str,
    label: &'a str,
    min: f32,
    max: f32,
    log: bool,
    size: f32,
}

fn rotary_knob(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert, spec: KnobSpec<'_>) {
    let val = get_p(ins, spec.id, (spec.min + spec.max) * 0.5).clamp(spec.min, spec.max);
    let norm = if spec.log && spec.min > 0.0 {
        (val.ln() - spec.min.ln()) / (spec.max.ln() - spec.min.ln()).max(1e-4)
    } else {
        (val - spec.min) / (spec.max - spec.min).max(1e-4)
    }
    .clamp(0.0, 1.0);

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        let (r, resp) = ui.allocate_exact_size(vec2(spec.size, spec.size), Sense::click_and_drag());
        let c = r.center();
        let rad = spec.size * 0.44;
        ui.painter().circle(c, rad + 2.0, Color32::from_rgb(56, 62, 70), Stroke::new(1.0, Color32::from_rgb(30, 34, 40)));
        ui.painter().circle(c, rad - 1.0, Color32::from_rgb(206, 212, 220), Stroke::new(1.0, Color32::from_rgb(96, 104, 114)));

        // Glowing orange arc from -135 deg to current value.
        let start_a = -std::f32::consts::FRAC_PI_4 * 3.0 - std::f32::consts::FRAC_PI_2;
        let sweep = std::f32::consts::PI * 1.5;
        let steps = ((norm * 20.0).ceil() as usize).max(2);
        let arc_pts: Vec<Pos2> = (0..=steps)
            .map(|i| {
                let a = start_a + sweep * norm * (i as f32 / steps as f32);
                pos2(c.x + a.cos() * (rad + 1.5), c.y + a.sin() * (rad + 1.5))
            })
            .collect();
        if norm > 0.01 {
            ui.painter().add(Shape::line(arc_pts, Stroke::new(2.2, LED_ORANGE)));
        }

        // Pointer tick.
        let ang = start_a + sweep * norm;
        ui.painter().line_segment(
            [
                pos2(c.x + ang.cos() * (rad * 0.25), c.y + ang.sin() * (rad * 0.25)),
                pos2(c.x + ang.cos() * (rad - 2.0), c.y + ang.sin() * (rad - 2.0)),
            ],
            Stroke::new(2.0, INK_DARK),
        );

        if resp.dragged() {
            let next_norm = (norm - resp.drag_delta().y * 0.006).clamp(0.0, 1.0);
            let next_val = if spec.log && spec.min > 0.0 {
                (spec.min.ln() + next_norm * (spec.max.ln() - spec.min.ln())).exp()
            } else {
                spec.min + next_norm * (spec.max - spec.min)
            };
            set_p(app, tid, slot, spec.id, next_val);
        }
        if resp.drag_stopped() {
            app.engine.end_merge();
        }
        resp.on_hover_text(format!("{}: {:.1}", spec.label, val));
        ui.painter().text(pos2(c.x, r.max.y + 5.0), Align2::CENTER_CENTER, spec.label, bold(8.5), INK_DARK);
        ui.add_space(10.0);
    });
}

fn oscillators_and_triangle(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        // 3 Oscillator rows.
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (idx, w_id, s_id, d_id) in [
                ("1", "osc1_wave", "osc1_semi", "osc1_detune"),
                ("2", "osc2_wave", "osc2_semi", "osc2_detune"),
                ("3", "osc3_wave", "osc3_semi", "osc3_detune"),
            ] {
                egui::Frame::NONE
                    .fill(PLATE_DARK)
                    .corner_radius(CornerRadius::same(4))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(90, 100, 112)))
                    .inner_margin(egui::Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            let (br, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
                            ui.painter().rect_filled(br, 2.0, WELL_BG);
                            ui.painter().text(br.center(), Align2::CENTER_CENTER, idx, bold(11.0), LED_GREEN);

                            let mut w_idx = get_p(ins, w_id, 0.0).round() as usize;
                            let w_labels = ["Saw", "Sqr", "Sin", "Tri", "Nse"];
                            egui::ComboBox::from_id_salt(("ts_w", tid.0, slot, w_id))
                                .selected_text(*w_labels.get(w_idx).unwrap_or(&"Saw"))
                                .width(46.0)
                                .show_ui(ui, |ui| {
                                    for (i, wn) in w_labels.iter().enumerate() {
                                        if ui.selectable_value(&mut w_idx, i, *wn).clicked() {
                                            set_p(app, tid, slot, w_id, i as f32);
                                            app.engine.end_merge();
                                        }
                                    }
                                });

                            rotary_knob(app, ui, tid, slot, ins, KnobSpec { id: s_id, label: "Semi", min: -36.0, max: 36.0, log: false, size: 28.0 });
                            rotary_knob(app, ui, tid, slot, ins, KnobSpec { id: d_id, label: "Fine", min: -50.0, max: 50.0, log: false, size: 28.0 });
                        });
                    });
            }
        });

        // Interactive Triangle Vector Mix Pad + FM knob underneath.
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let (tr, resp) = ui.allocate_exact_size(vec2(88.0, 96.0), Sense::click_and_drag());
            ui.painter().rect(tr, CornerRadius::same(6), WELL_BG, Stroke::new(1.5, WELL_BORDER), StrokeKind::Inside);
            let p1 = pos2(tr.min.x + 12.0, tr.min.y + 16.0);
            let p2 = pos2(tr.max.x - 12.0, tr.min.y + 16.0);
            let p3 = pos2(tr.center().x, tr.max.y - 14.0);
            ui.painter().add(Shape::closed_line(vec![p1, p2, p3], Stroke::new(1.5, LED_CYAN)));
            ui.painter().text(pos2(p1.x - 4.0, p1.y - 8.0), Align2::CENTER_CENTER, "1", bold(9.5), LED_GREEN);
            ui.painter().text(pos2(p2.x + 4.0, p2.y - 8.0), Align2::CENTER_CENTER, "2", bold(9.5), LED_GREEN);
            ui.painter().text(pos2(p3.x, p3.y + 8.0), Align2::CENTER_CENTER, "3", bold(9.5), LED_GREEN);

            let mx = (get_p(ins, "mix_x", 50.0) * 0.01).clamp(0.0, 1.0);
            let my = (get_p(ins, "mix_y", 35.0) * 0.01).clamp(0.0, 1.0);
            let (w1, w2, w3) = soundcraft_dsp::plugins::trisynth::triangle_weights(mx, my);
            let dot = pos2(p1.x * w1 + p2.x * w2 + p3.x * w3, p1.y * w1 + p2.y * w2 + p3.y * w3);
            ui.painter().circle(dot, 5.0, LED_CYAN, Stroke::new(1.5, Color32::WHITE));

            if (resp.clicked() || resp.dragged())
                && let Some(p) = resp.interact_pointer_pos()
            {
                let nx = ((p.x - p1.x) / (p2.x - p1.x).max(1.0)).clamp(0.0, 1.0) * 100.0;
                let ny = ((p.y - p1.y) / (p3.y - p1.y).max(1.0)).clamp(0.0, 1.0) * 100.0;
                set_p(app, tid, slot, "mix_x", nx);
                set_p(app, tid, slot, "mix_y", ny);
            }
            if resp.drag_stopped() {
                app.engine.end_merge();
            }
            resp.on_hover_text("Drag to blend Osc 1 / Osc 2 / Osc 3");

            ui.horizontal(|ui| {
                ui.add_space(26.0);
                rotary_knob(app, ui, tid, slot, ins, KnobSpec { id: "fm_amount", label: "FM", min: 0.0, max: 100.0, log: false, size: 30.0 });
            });
        });
    });
}

/// Iconic circular ES2-style Filter Wheel in the center.
fn filter_wheel(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    let (wheel_r, _) = ui.allocate_exact_size(vec2(174.0, 168.0), Sense::hover());
    let c = wheel_r.center();
    ui.painter().circle(c, 80.0, Color32::from_rgb(186, 194, 204), Stroke::new(2.0, Color32::from_rgb(92, 102, 114)));
    ui.painter().circle(c, 72.0, PLATE_DARK, Stroke::new(1.0, Color32::from_rgb(104, 114, 126)));
    ui.painter().text(pos2(c.x, c.y + 62.0), Align2::CENTER_CENTER, "FILTER", bold(9.5), Color32::from_rgb(24, 120, 48));

    // Place 4 filter knobs neatly around the circular wheel.
    let placements = [
        (pos2(c.x - 42.0, c.y - 36.0), KnobSpec { id: "cutoff", label: "Cut", min: 20.0, max: 20000.0, log: true, size: 34.0 }),
        (pos2(c.x + 42.0, c.y - 36.0), KnobSpec { id: "resonance", label: "Res", min: 0.0, max: 100.0, log: false, size: 34.0 }),
        (pos2(c.x - 42.0, c.y + 24.0), KnobSpec { id: "drive", label: "Drive", min: 0.0, max: 100.0, log: false, size: 34.0 }),
        (pos2(c.x + 42.0, c.y + 24.0), KnobSpec { id: "filter_env", label: "Env", min: -100.0, max: 100.0, log: false, size: 34.0 }),
    ];
    for (pt, spec) in placements {
        let kr = Rect::from_center_size(pt, vec2(44.0, 48.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(kr));
        rotary_knob(app, &mut child, tid, slot, ins, spec);
    }

    // Center Filter Mode LED stack (LP / HP / BP).
    let mode = get_p(ins, "filter_mode", 0.0).round() as usize;
    for (i, name) in ["LP", "HP", "BP"].iter().enumerate() {
        let mr = Rect::from_center_size(pos2(c.x, c.y - 14.0 + i as f32 * 15.0), vec2(32.0, 13.0));
        let resp = ui.interact(mr, ui.scope_id().with(("ts_fm", tid.0, slot, i)), Sense::click());
        let on = mode == i;
        ui.painter().circle_filled(pos2(mr.min.x + 5.0, mr.center().y), 3.0, if on { LED_ORANGE } else { Color32::from_rgb(76, 82, 90) });
        ui.painter().text(pos2(mr.min.x + 12.0, mr.center().y), Align2::LEFT_CENTER, *name, bold(9.0), INK_DARK);
        if resp.clicked() {
            set_p(app, tid, slot, "filter_mode", i as f32);
            app.engine.end_merge();
        }
    }
}

/// Output Volume, Sine Sub Level, Distortion, Chorus + interactive Cutoff/Resonance XY Pad.
fn output_and_xy(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                rotary_knob(app, ui, tid, slot, ins, KnobSpec { id: "output_db", label: "Vol", min: -36.0, max: 12.0, log: false, size: 32.0 });
                rotary_knob(app, ui, tid, slot, ins, KnobSpec { id: "distortion", label: "Dist", min: 0.0, max: 100.0, log: false, size: 32.0 });
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                rotary_knob(app, ui, tid, slot, ins, KnobSpec { id: "sine_level", label: "Sine", min: 0.0, max: 100.0, log: false, size: 32.0 });
                rotary_knob(app, ui, tid, slot, ins, KnobSpec { id: "chorus", label: "Chorus", min: 0.0, max: 100.0, log: false, size: 32.0 });
            });
        });

        // Interactive XY Pad (X = Cutoff, Y = Resonance).
        let (xy, resp) = ui.allocate_exact_size(vec2(92.0, 92.0), Sense::click_and_drag());
        ui.painter().rect(xy, CornerRadius::same(4), WELL_BG, Stroke::new(1.5, WELL_BORDER), StrokeKind::Inside);
        ui.painter().line_segment([pos2(xy.center().x, xy.min.y + 4.0), pos2(xy.center().x, xy.max.y - 4.0)], Stroke::new(0.8, WELL_BORDER));
        ui.painter().line_segment([pos2(xy.min.x + 4.0, xy.center().y), pos2(xy.max.x - 4.0, xy.center().y)], Stroke::new(0.8, WELL_BORDER));
        let cut = get_p(ins, "cutoff", 2600.0).clamp(20.0, 20000.0);
        let nx = ((cut.ln() - 20.0_f32.ln()) / (20000.0_f32.ln() - 20.0_f32.ln())).clamp(0.0, 1.0);
        let ny = (get_p(ins, "resonance", 22.0) * 0.01).clamp(0.0, 1.0);
        let pt = pos2(xy.min.x + 6.0 + nx * (xy.width() - 12.0), xy.max.y - 6.0 - ny * (xy.height() - 12.0));
        ui.painter().rect_stroke(Rect::from_center_size(pt, vec2(8.0, 8.0)), 1.0, Stroke::new(1.5, LED_GREEN), StrokeKind::Middle);
        if (resp.clicked() || resp.dragged())
            && let Some(p) = resp.interact_pointer_pos()
        {
            let fx = ((p.x - (xy.min.x + 6.0)) / (xy.width() - 12.0).max(1.0)).clamp(0.0, 1.0);
            let fy = ((xy.max.y - 6.0 - p.y) / (xy.height() - 12.0).max(1.0)).clamp(0.0, 1.0);
            let new_cut = (20.0_f32.ln() + fx * (20000.0_f32.ln() - 20.0_f32.ln())).exp();
            set_p(app, tid, slot, "cutoff", new_cut);
            set_p(app, tid, slot, "resonance", fy * 100.0);
        }
        if resp.drag_stopped() {
            app.engine.end_merge();
        }
        resp.on_hover_text("XY Pad: Drag to sweep Cutoff (X) & Resonance (Y)");
    });
}

/// Middle dark-navy Modulation Router strip.
fn mod_matrix_strip(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    egui::Frame::NONE.fill(WELL_BG).stroke(Stroke::new(1.0, WELL_BORDER)).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.label(egui::RichText::new("ROUTER").strong().size(10.0).color(LED_CYAN));

            let mut tgt = get_p(ins, "lfo_target", 1.0).round() as usize;
            let targets = ["Off", "Cutoff", "Pitch", "Mix X", "Amp"];
            ui.label(egui::RichText::new("LFO ->").font(mono(10.0)).color(LED_GREEN));
            egui::ComboBox::from_id_salt(("ts_lfo_t", tid.0, slot)).selected_text(*targets.get(tgt).unwrap_or(&"Cutoff")).width(72.0).show_ui(
                ui,
                |ui| {
                    for (i, name) in targets.iter().enumerate() {
                        if ui.selectable_value(&mut tgt, i, *name).clicked() {
                            set_p(app, tid, slot, "lfo_target", i as f32);
                            app.engine.end_merge();
                        }
                    }
                },
            );

            let mut key_f = get_p(ins, "key_follow", 40.0);
            ui.label(egui::RichText::new("Kybd->Cut").font(mono(10.0)).color(LED_CYAN));
            if ui.add_sized(vec2(64.0, 14.0), egui::Slider::new(&mut key_f, 0.0..=100.0).show_value(false)).changed() {
                set_p(app, tid, slot, "key_follow", key_f);
            }

            let mut analog = get_p(ins, "analog", 15.0);
            ui.label(egui::RichText::new("Analog").font(mono(10.0)).color(LED_CYAN));
            if ui.add_sized(vec2(64.0, 14.0), egui::Slider::new(&mut analog, 0.0..=100.0).show_value(false)).changed() {
                set_p(app, tid, slot, "analog", analog);
            }

            let mut glide = get_p(ins, "glide", 5.0);
            ui.label(egui::RichText::new("Glide").font(mono(10.0)).color(LED_CYAN));
            if ui.add_sized(vec2(64.0, 14.0), egui::Slider::new(&mut glide, 0.5..=1000.0).logarithmic(true).show_value(false)).changed() {
                set_p(app, tid, slot, "glide", glide);
            }
        });
    });
}

/// Vertical glowing fader for LFO & ADSR envelopes.
fn vertical_fader(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert, spec: KnobSpec<'_>, fill_col: Color32) {
    let val = get_p(ins, spec.id, (spec.min + spec.max) * 0.5).clamp(spec.min, spec.max);
    let norm = if spec.log && spec.min > 0.0 {
        (val.ln() - spec.min.ln()) / (spec.max.ln() - spec.min.ln()).max(1e-4)
    } else {
        (val - spec.min) / (spec.max - spec.min).max(1e-4)
    }
    .clamp(0.0, 1.0);

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let (r, resp) = ui.allocate_exact_size(vec2(22.0, 68.0), Sense::click_and_drag());
        let track = Rect::from_center_size(r.center(), vec2(6.0, r.height() - 8.0));
        ui.painter().rect(track, 2.0, Color32::from_rgb(34, 38, 44), Stroke::new(1.0, Color32::from_rgb(20, 22, 26)), StrokeKind::Inside);
        let fill_h = track.height() * norm;
        let fill_r = Rect::from_min_max(pos2(track.min.x + 1.0, track.max.y - fill_h), pos2(track.max.x - 1.0, track.max.y - 1.0));
        if fill_h > 1.0 {
            ui.painter().rect_filled(fill_r, 1.0, fill_col);
        }
        let thumb_y = track.max.y - fill_h;
        let thumb = Rect::from_center_size(pos2(track.center().x, thumb_y), vec2(14.0, 7.0));
        ui.painter().rect(thumb, 2.0, Color32::from_rgb(220, 226, 232), Stroke::new(1.0, INK_DARK), StrokeKind::Inside);

        if (resp.clicked() || resp.dragged())
            && let Some(p) = resp.interact_pointer_pos()
        {
            let next_norm = ((track.max.y - p.y) / track.height().max(1.0)).clamp(0.0, 1.0);
            let next_val = if spec.log && spec.min > 0.0 {
                (spec.min.ln() + next_norm * (spec.max.ln() - spec.min.ln())).exp()
            } else {
                spec.min + next_norm * (spec.max - spec.min)
            };
            set_p(app, tid, slot, spec.id, next_val);
        }
        if resp.drag_stopped() {
            app.engine.end_merge();
        }
        resp.on_hover_text(format!("{}: {:.1}", spec.label, val));
        ui.painter().text(pos2(r.center().x, r.max.y + 4.0), Align2::CENTER_CENTER, spec.label, bold(8.5), INK_DARK);
        ui.add_space(8.0);
    });
}

/// Bottom Metallic Strip: LFO Rate/Depth + ENV 2 (Filter ADSR) + ENV 3 (Amp ADSR).
fn lfo_and_envelopes_strip(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, slot: usize, ins: &Insert) {
    egui::Frame::NONE.fill(PLATE_BG).stroke(Stroke::new(1.0, Color32::from_rgb(80, 90, 100))).inner_margin(egui::Margin::symmetric(12, 8)).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;

                // LFO group.
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("LFO").strong().size(10.0).color(INK_DARK));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        vertical_fader(
                            app,
                            ui,
                            tid,
                            slot,
                            ins,
                            KnobSpec { id: "lfo_rate", label: "Rate", min: 0.05, max: 20.0, log: true, size: 22.0 },
                            LED_CYAN,
                        );
                        vertical_fader(
                            app,
                            ui,
                            tid,
                            slot,
                            ins,
                            KnobSpec { id: "lfo_depth", label: "Dep", min: 0.0, max: 100.0, log: false, size: 22.0 },
                            LED_CYAN,
                        );
                    });
                });

                // ENV 2 (Filter).
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("ENV 2 · Filter").strong().size(10.0).color(INK_DARK));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        vertical_fader(
                            app,
                            ui,
                            tid,
                            slot,
                            ins,
                            KnobSpec { id: "f_attack", label: "A", min: 0.5, max: 5000.0, log: true, size: 22.0 },
                            LED_ORANGE,
                        );
                        vertical_fader(
                            app,
                            ui,
                            tid,
                            slot,
                            ins,
                            KnobSpec { id: "f_decay", label: "D", min: 1.0, max: 5000.0, log: true, size: 22.0 },
                            LED_ORANGE,
                        );
                        vertical_fader(
                            app,
                            ui,
                            tid,
                            slot,
                            ins,
                            KnobSpec { id: "f_sustain", label: "S", min: 0.0, max: 100.0, log: false, size: 22.0 },
                            LED_ORANGE,
                        );
                        vertical_fader(
                            app,
                            ui,
                            tid,
                            slot,
                            ins,
                            KnobSpec { id: "f_release", label: "R", min: 1.0, max: 10000.0, log: true, size: 22.0 },
                            LED_ORANGE,
                        );
                    });
                });

                // ENV 3 (Amp).
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("ENV 3 · Amp").strong().size(10.0).color(INK_DARK));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        vertical_fader(
                            app,
                            ui,
                            tid,
                            slot,
                            ins,
                            KnobSpec { id: "a_attack", label: "A", min: 0.5, max: 5000.0, log: true, size: 22.0 },
                            LED_ORANGE,
                        );
                        vertical_fader(
                            app,
                            ui,
                            tid,
                            slot,
                            ins,
                            KnobSpec { id: "a_decay", label: "D", min: 1.0, max: 5000.0, log: true, size: 22.0 },
                            LED_ORANGE,
                        );
                        vertical_fader(
                            app,
                            ui,
                            tid,
                            slot,
                            ins,
                            KnobSpec { id: "a_sustain", label: "S", min: 0.0, max: 100.0, log: false, size: 22.0 },
                            LED_ORANGE,
                        );
                        vertical_fader(
                            app,
                            ui,
                            tid,
                            slot,
                            ins,
                            KnobSpec { id: "a_release", label: "R", min: 1.0, max: 10000.0, log: true, size: 22.0 },
                            LED_ORANGE,
                        );
                    });
                });
            });
        },
    );
}
