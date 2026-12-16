//! Modular Sample Controls, Fade In/Out, AHDSR Envelope & Modulation Rack for `ZoneSampler`.

use crate::SoundApp;
use crate::theme::{bold, mono};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_dsp::{ModSlot, ModSource, ModTarget, ZoneInstrumentSpec};
use soundcraft_model::{Insert, TrackId};

const RACK_BODY: Color32 = Color32::from_rgb(72, 70, 66);
const RACK_WELL: Color32 = Color32::from_rgb(36, 35, 33);
const RACK_HEADER: Color32 = Color32::from_rgb(156, 150, 136);
const RACK_BORDER: Color32 = Color32::from_rgb(44, 42, 39);
const AMBER: Color32 = Color32::from_rgb(238, 154, 42);
const AMBER_DIM: Color32 = Color32::from_rgb(122, 82, 28);
const INK_DARK: Color32 = Color32::from_rgb(24, 24, 22);
const INK_LIGHT: Color32 = Color32::from_rgb(232, 228, 220);

fn param_val(ins: &Insert, id: &str, default: f32) -> f32 {
    ins.params.get(id).copied().unwrap_or(default)
}

fn set_param(app: &mut SoundApp, tid: TrackId, id: &str, value: f32) {
    let _ = app.engine.execute_merged(
        "mix.instrument_param",
        &json!({"track": tid.0, "param": id, "value": value}),
        &format!("instrument_param:{}:{id}", tid.0),
    );
}

struct KnobSpec<'a> {
    label: &'a str,
    val: f32,
    min: f32,
    max: f32,
    default: f32,
    log: bool,
    fmt: &'a dyn Fn(f32) -> String,
}

fn rack_knob(ui: &mut Ui, id_salt: impl std::hash::Hash, k: KnobSpec<'_>) -> Option<f32> {
    let mut out = None;
    ui.vertical(|ui| {
        ui.set_width(72.0);
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.label(RichText::new(k.label).size(10.0).color(INK_LIGHT));
            let (rect, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click_and_drag());
            let mut val = k.val.clamp(k.min, k.max);
            let to_norm = |v: f32| -> f32 {
                if k.log && k.min > 0.0 {
                    ((v.max(k.min).ln() - k.min.ln()) / (k.max.ln() - k.min.ln())).clamp(0.0, 1.0)
                } else {
                    ((v - k.min) / (k.max - k.min).max(1e-6)).clamp(0.0, 1.0)
                }
            };
            let from_norm = |n: f32| -> f32 {
                let n = n.clamp(0.0, 1.0);
                if k.log && k.min > 0.0 { (k.min.ln() + n * (k.max.ln() - k.min.ln())).exp() } else { k.min + n * (k.max - k.min) }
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
            let r = 16.0;
            let start_a = std::f32::consts::FRAC_PI_4 * 3.0; // 135 deg (bottom-left)
            let sweep = std::f32::consts::PI * 1.5; // 270 deg
            let norm = to_norm(val);

            // Track ring background
            let steps = 28;
            let bg_pts: Vec<Pos2> = (0..=steps)
                .map(|i| {
                    let a = start_a + sweep * (i as f32 / steps as f32);
                    pos2(c.x + a.cos() * r, c.y + a.sin() * r)
                })
                .collect();
            p.add(Shape::line(bg_pts, Stroke::new(3.0, RACK_WELL)));

            // Active amber arc
            let active_steps = ((norm * steps as f32).round() as usize).max(1);
            let fg_pts: Vec<Pos2> = (0..=active_steps)
                .map(|i| {
                    let a = start_a + sweep * (norm * (i as f32 / active_steps as f32));
                    pos2(c.x + a.cos() * r, c.y + a.sin() * r)
                })
                .collect();
            if norm > 0.005 {
                p.add(Shape::line(fg_pts, Stroke::new(3.0, AMBER)));
            }

            // Inner metallic knob cap
            p.circle_filled(c, 12.2, Color32::from_rgb(38, 38, 38));
            p.circle_stroke(c, 12.2, Stroke::new(1.2, Color32::from_rgb(138, 136, 130)));
            let angle = start_a + sweep * norm;
            p.line_segment(
                [pos2(c.x + angle.cos() * 3.0, c.y + angle.sin() * 3.0), pos2(c.x + angle.cos() * 11.0, c.y + angle.sin() * 11.0)],
                Stroke::new(2.0, Color32::WHITE),
            );

            // Value readout badge
            let (vr, _) = ui.allocate_exact_size(vec2(66.0, 15.0), Sense::hover());
            let vp = ui.painter_at(vr);
            vp.rect_filled(vr, 2.0, RACK_WELL);
            vp.rect_stroke(vr, 2.0, Stroke::new(0.8, RACK_BORDER), StrokeKind::Inside);
            vp.text(vr.center(), Align2::CENTER_CENTER, (k.fmt)(val), mono(9.5), AMBER);
            let _ = id_salt;
        });
    });
    out
}

fn amber_toggle(ui: &mut Ui, label: &str, active: &mut bool) -> bool {
    let fill = if *active { AMBER } else { Color32::from_rgb(92, 90, 86) };
    let txt = if *active { INK_DARK } else { INK_LIGHT };
    let resp = ui.add(egui::Button::new(RichText::new(label).size(10.5).color(txt)).fill(fill).corner_radius(2.0));
    if resp.clicked() {
        *active = !*active;
        true
    } else {
        false
    }
}

fn module_frame(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(RACK_BODY)
        .stroke(Stroke::new(1.0, RACK_BORDER))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(egui::Margin::same(0))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            // Header strip
            let (hr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 19.0), Sense::hover());
            let hp = ui.painter_at(hr);
            hp.rect_filled(hr, 2.0, RACK_HEADER);
            hp.line_segment([pos2(hr.min.x, hr.max.y), pos2(hr.max.x, hr.max.y)], Stroke::new(1.0, RACK_BORDER));
            hp.text(pos2(hr.min.x + 8.0, hr.center().y), Align2::LEFT_CENTER, title, bold(11.0), INK_DARK);
            egui::Frame::new().inner_margin(egui::Margin::same(8)).show(ui, body);
        });
}

/// Renders the full PDF-inspired Modulation, Sample Fade In/Out, Amplifier & AHDSR rack.
pub(super) fn show_rack(
    app: &mut SoundApp,
    ui: &mut Ui,
    tid: TrackId,
    ins: &Insert,
    selected_zone: Option<usize>,
    spec: &mut ZoneInstrumentSpec,
    dirty: &mut bool,
) {
    egui::ScrollArea::vertical().id_salt(("zs_rack", tid.0)).max_height(430.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 7.0;
        source_and_fade_module(app, ui, tid, ins, selected_zone, spec, dirty);
        amplifier_module(app, ui, tid, ins, spec, dirty);
        modulation_matrix_module(ui, tid, spec, dirty);
        envelope_module(app, ui, tid, ins);
    });
}

fn source_and_fade_module(
    app: &mut SoundApp,
    ui: &mut Ui,
    tid: TrackId,
    ins: &Insert,
    selected_zone: Option<usize>,
    spec: &mut ZoneInstrumentSpec,
    dirty: &mut bool,
) {
    let z_idx = selected_zone.filter(|&i| i < spec.zones.len()).or_else(|| (!spec.zones.is_empty()).then_some(0));
    let title = match z_idx.and_then(|i| spec.zones.get(i)) {
        Some(z) => format!("Source & Sample Fade  ·  {} ({})", z.name, if z.audio_file.is_empty() { "No audio" } else { &z.audio_file }),
        None => "Source & Sample Fade  ·  (Load a sample zone to shape fades)".to_string(),
    };
    module_frame(ui, &title, |ui| {
        ui.horizontal(|ui| {
            let tune = param_val(ins, "tune", 0.0);
            if let Some(v) = rack_knob(
                ui,
                "tune",
                KnobSpec { label: "Tune", val: tune, min: -24.0, max: 24.0, default: 0.0, log: false, fmt: &|x| format!("{x:+.1} st") },
            ) {
                set_param(app, tid, "tune", v);
            }
            let fine = param_val(ins, "fine", 0.0);
            if let Some(v) = rack_knob(
                ui,
                "fine",
                KnobSpec { label: "Fine", val: fine, min: -50.0, max: 50.0, default: 0.0, log: false, fmt: &|x| format!("{x:+.0} ct") },
            ) {
                set_param(app, tid, "fine", v);
            }
            let lfo = param_val(ins, "lfo_rate", 2.5);
            if let Some(v) = rack_knob(
                ui,
                "lfo",
                KnobSpec { label: "LFO Rate", val: lfo, min: 0.05, max: 20.0, default: 2.5, log: true, fmt: &|x| format!("{x:.2} Hz") },
            ) {
                set_param(app, tid, "lfo_rate", v);
            }

            if let Some(zi) = z_idx
                && let Some(z) = spec.zones.get_mut(zi)
            {
                ui.separator();
                if let Some(v) = rack_knob(
                    ui,
                    ("fi", zi),
                    KnobSpec { label: "Fade In", val: z.fade_in_ms, min: 0.0, max: 3000.0, default: 0.0, log: false, fmt: &|x| format!("{x:.0} ms") },
                ) {
                    z.fade_in_ms = v;
                    *dirty = true;
                }
                if let Some(v) = rack_knob(
                    ui,
                    ("fo", zi),
                    KnobSpec {
                        label: "Fade Out",
                        val: z.fade_out_ms,
                        min: 0.0,
                        max: 3000.0,
                        default: 0.0,
                        log: false,
                        fmt: &|x| format!("{x:.0} ms"),
                    },
                ) {
                    z.fade_out_ms = v;
                    *dirty = true;
                }
                if let Some(v) = rack_knob(
                    ui,
                    ("st", zi),
                    KnobSpec { label: "Start", val: z.start_pct, min: 0.0, max: 95.0, default: 0.0, log: false, fmt: &|x| format!("{x:.1} %") },
                ) {
                    z.start_pct = v.min(z.end_pct - 1.0);
                    *dirty = true;
                }
                if let Some(v) = rack_knob(
                    ui,
                    ("en", zi),
                    KnobSpec { label: "End", val: z.end_pct, min: 5.0, max: 100.0, default: 100.0, log: false, fmt: &|x| format!("{x:.1} %") },
                ) {
                    z.end_pct = v.max(z.start_pct + 1.0);
                    *dirty = true;
                }
                ui.vertical(|ui| {
                    ui.add_space(6.0);
                    if amber_toggle(ui, "Tracking", &mut z.pitch_track) {
                        *dirty = true;
                    }
                    if amber_toggle(ui, "1Shot", &mut z.one_shot) {
                        *dirty = true;
                    }
                    if amber_toggle(ui, "Reverse", &mut z.reverse) {
                        *dirty = true;
                    }
                });
                // Mini visual Fade In / Fade Out envelope preview
                draw_fade_preview(ui, z.start_pct, z.end_pct, z.fade_in_ms, z.fade_out_ms);
            }
        });
    });
}

fn draw_fade_preview(ui: &mut Ui, start_pct: f32, end_pct: f32, fade_in_ms: f32, fade_out_ms: f32) {
    let w = ui.available_width().max(110.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, 64.0), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 3.0, RACK_WELL);
    p.rect_stroke(r, 3.0, Stroke::new(1.0, RACK_BORDER), StrokeKind::Inside);

    let x0 = r.min.x + 4.0 + (r.width() - 8.0) * (start_pct / 100.0).clamp(0.0, 0.99);
    let x1 = r.min.x + 4.0 + (r.width() - 8.0) * (end_pct / 100.0).clamp(0.01, 1.0);
    let span = (x1 - x0).max(4.0);
    let fi_w = (span * (fade_in_ms / 3000.0).clamp(0.0, 0.48)).min(span * 0.48);
    let fo_w = (span * (fade_out_ms / 3000.0).clamp(0.0, 0.48)).min(span * 0.48);
    let top = r.min.y + 8.0;
    let bot = r.max.y - 8.0;

    // Active trimmed sample body shading
    p.rect_filled(Rect::from_min_max(pos2(x0, top), pos2(x1, bot)), 1.0, AMBER_DIM.gamma_multiply(0.35));

    // Smooth cosine fade-in -> sustain -> fade-out contour
    let mut pts = Vec::with_capacity(40);
    let seg = 14;
    for i in 0..=seg {
        let t = i as f32 / seg as f32;
        let g = if fi_w > 0.5 { 0.5 - 0.5 * (t * std::f32::consts::PI).cos() } else { 1.0 };
        pts.push(pos2(x0 + fi_w * t, bot - (bot - top) * g));
    }
    pts.push(pos2(x1 - fo_w, top));
    for i in 0..=seg {
        let t = i as f32 / seg as f32;
        let g = if fo_w > 0.5 { 0.5 + 0.5 * (t * std::f32::consts::PI).cos() } else { 1.0 };
        pts.push(pos2((x1 - fo_w) + fo_w * t, bot - (bot - top) * g));
    }
    p.add(Shape::line(pts, Stroke::new(2.0, AMBER)));
    p.text(pos2(r.min.x + 5.0, r.min.y + 3.0), Align2::LEFT_TOP, "Fade In / Out", mono(8.5), Color32::from_rgb(165, 160, 150));
}

fn amplifier_module(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, ins: &Insert, spec: &mut ZoneInstrumentSpec, dirty: &mut bool) {
    module_frame(ui, "Amplifier & Filter", |ui| {
        ui.horizontal(|ui| {
            let vol = param_val(ins, "volume", 0.0);
            if let Some(v) = rack_knob(
                ui,
                "vol",
                KnobSpec { label: "Volume", val: vol, min: -48.0, max: 12.0, default: 0.0, log: false, fmt: &|x| format!("{x:+.1} dB") },
            ) {
                set_param(app, tid, "volume", v);
            }
            let pan = param_val(ins, "pan", 0.0);
            if let Some(v) = rack_knob(
                ui,
                "pan",
                KnobSpec {
                    label: "Pan",
                    val: pan,
                    min: -100.0,
                    max: 100.0,
                    default: 0.0,
                    log: false,
                    fmt: &|x| {
                        if x.abs() < 1.0 {
                            "Center".into()
                        } else if x < 0.0 {
                            format!("L {:.0}", -x)
                        } else {
                            format!("R {:.0}", x)
                        }
                    },
                },
            ) {
                set_param(app, tid, "pan", v);
            }
            ui.vertical(|ui| {
                ui.add_space(12.0);
                if amber_toggle(ui, "Phase Invert", &mut spec.phase_invert) {
                    *dirty = true;
                }
                ui.add_space(4.0);
                if amber_toggle(ui, "L/R Swap", &mut spec.lr_swap) {
                    *dirty = true;
                }
            });
            ui.separator();
            let cutoff = param_val(ins, "cutoff", 20000.0);
            if let Some(v) = rack_knob(
                ui,
                "cut",
                KnobSpec {
                    label: "Cutoff",
                    val: cutoff,
                    min: 20.0,
                    max: 20000.0,
                    default: 20000.0,
                    log: true,
                    fmt: &|x| if x >= 1000.0 { format!("{:.1} kHz", x / 1000.0) } else { format!("{x:.0} Hz") },
                },
            ) {
                set_param(app, tid, "cutoff", v);
            }
            let reso = param_val(ins, "resonance", 0.0);
            if let Some(v) = rack_knob(
                ui,
                "res",
                KnobSpec { label: "Resonance", val: reso, min: 0.0, max: 100.0, default: 0.0, log: false, fmt: &|x| format!("{x:.0} %") },
            ) {
                set_param(app, tid, "resonance", v);
            }
            let drive = param_val(ins, "drive", 0.0);
            if let Some(v) = rack_knob(
                ui,
                "drv",
                KnobSpec { label: "Drive", val: drive, min: 0.0, max: 100.0, default: 0.0, log: false, fmt: &|x| format!("{x:.0} %") },
            ) {
                set_param(app, tid, "drive", v);
            }
        });
    });
}

fn modulation_matrix_module(ui: &mut Ui, tid: TrackId, spec: &mut ZoneInstrumentSpec, dirty: &mut bool) {
    module_frame(ui, "Modulation", |ui| {
        let mut remove_idx = None;
        for (mi, m) in spec.mods.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt(("msrc", tid.0, mi)).width(136.0).selected_text(m.source.label()).show_ui(ui, |ui| {
                    for s in ModSource::ALL {
                        if ui.selectable_value(&mut m.source, s, s.label()).changed() {
                            *dirty = true;
                        }
                    }
                });
                if amber_toggle(ui, "Invert", &mut m.invert) {
                    *dirty = true;
                }
                // Horizontal white-filled modulation amount bar (like the PDF!)
                if mod_amount_bar(ui, &mut m.amount) {
                    *dirty = true;
                }
                egui::ComboBox::from_id_salt(("mtgt", tid.0, mi)).width(105.0).selected_text(m.target.label()).show_ui(ui, |ui| {
                    for tgt in ModTarget::ALL {
                        if ui.selectable_value(&mut m.target, tgt, tgt.label()).changed() {
                            *dirty = true;
                        }
                    }
                });
                if ui.small_button("x").on_hover_text("Remove modulator").clicked() {
                    remove_idx = Some(mi);
                }
            });
        }
        if let Some(idx) = remove_idx {
            spec.mods.remove(idx);
            *dirty = true;
        }
        ui.add_space(4.0);
        ui.menu_button("Add Modulator...", |ui| {
            for s in ModSource::ALL {
                if ui.button(s.label()).clicked() {
                    let target = match s {
                        ModSource::LfoSine | ModSource::LfoTri => ModTarget::Pitch,
                        ModSource::Envelope => ModTarget::Cutoff,
                        ModSource::RandomBipolar => ModTarget::Pan,
                        _ => ModTarget::Volume,
                    };
                    spec.mods.push(ModSlot { source: s, target, amount: 0.4, invert: false });
                    *dirty = true;
                    ui.close();
                }
            }
        });
    });
}

fn mod_amount_bar(ui: &mut Ui, amount: &mut f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(170.0, 18.0), Sense::click_and_drag());
    let mut changed = false;
    if resp.double_clicked() {
        *amount = 0.0;
        changed = true;
    } else if (resp.dragged() || resp.clicked())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let norm = ((pos.x - r.min.x) / r.width()).clamp(0.0, 1.0);
        *amount = (norm * 2.0 - 1.0).clamp(-1.0, 1.0);
        changed = true;
    }
    let p = ui.painter_at(r);
    p.rect_filled(r, 2.0, RACK_WELL);
    let mid = r.center().x;
    let tip = r.min.x + ((*amount + 1.0) * 0.5) * r.width();
    let bar = Rect::from_min_max(pos2(mid.min(tip), r.min.y + 3.0), pos2(mid.max(tip), r.max.y - 3.0));
    p.rect_filled(bar, 1.0, Color32::from_rgb(235, 232, 224));
    p.line_segment([pos2(mid, r.min.y), pos2(mid, r.max.y)], Stroke::new(1.0, AMBER));
    p.rect_stroke(r, 2.0, Stroke::new(1.0, RACK_BORDER), StrokeKind::Inside);
    p.text(pos2(r.max.x - 4.0, r.center().y), Align2::RIGHT_CENTER, format!("{:+.0}%", *amount * 100.0), mono(9.0), AMBER);
    changed
}

fn envelope_module(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, ins: &Insert) {
    module_frame(ui, "Volume Envelope (AHDSR)", |ui| {
        let curve = param_val(ins, "env_curve", 0.0);
        let atk = param_val(ins, "attack", 1.0);
        let hold = param_val(ins, "hold", 0.0);
        let dec = param_val(ins, "decay", 300.0);
        let sus = param_val(ins, "sustain", 100.0);
        let rel = param_val(ins, "release", 120.0);

        ui.horizontal(|ui| {
            if let Some(v) = rack_knob(
                ui,
                "ecrv",
                KnobSpec { label: "Curve", val: curve, min: -100.0, max: 100.0, default: 0.0, log: false, fmt: &|x| format!("{x:+.0} %") },
            ) {
                set_param(app, tid, "env_curve", v);
            }
            if let Some(v) = rack_knob(
                ui,
                "eatk",
                KnobSpec { label: "Attack", val: atk, min: 0.1, max: 5000.0, default: 1.0, log: true, fmt: &|x| format!("{x:.1} ms") },
            ) {
                set_param(app, tid, "attack", v);
            }
            if let Some(v) = rack_knob(
                ui,
                "ehld",
                KnobSpec { label: "Hold", val: hold, min: 0.0, max: 2000.0, default: 0.0, log: false, fmt: &|x| format!("{x:.1} ms") },
            ) {
                set_param(app, tid, "hold", v);
            }
            if let Some(v) = rack_knob(
                ui,
                "edec",
                KnobSpec { label: "Decay", val: dec, min: 1.0, max: 10000.0, default: 300.0, log: true, fmt: &|x| format!("{x:.0} ms") },
            ) {
                set_param(app, tid, "decay", v);
            }
            if let Some(v) = rack_knob(
                ui,
                "esus",
                KnobSpec { label: "Sustain", val: sus, min: 0.0, max: 100.0, default: 100.0, log: false, fmt: &|x| format!("{x:.0} %") },
            ) {
                set_param(app, tid, "sustain", v);
            }
            if let Some(v) = rack_knob(
                ui,
                "erel",
                KnobSpec { label: "Release", val: rel, min: 1.0, max: 10000.0, default: 120.0, log: true, fmt: &|x| format!("{x:.0} ms") },
            ) {
                set_param(app, tid, "release", v);
            }
        });

        ui.add_space(4.0);
        // Live orange AHDSR curve plot (just like the PDF!)
        let w = ui.available_width().max(400.0);
        let (r, _) = ui.allocate_exact_size(vec2(w, 54.0), Sense::hover());
        let p = ui.painter_at(r);
        p.rect_filled(r, 3.0, RACK_WELL);
        p.rect_stroke(r, 3.0, Stroke::new(1.0, RACK_BORDER), StrokeKind::Inside);

        let pad = 6.0;
        let iw = (r.width() - pad * 2.0).max(10.0);
        let top = r.min.y + pad;
        let bot = r.max.y - pad;
        let ih = (bot - top).max(8.0);
        let a_w = iw * (0.04 + 0.22 * (atk.ln() - 0.1f32.ln()) / (5000.0f32.ln() - 0.1f32.ln())).clamp(0.02, 0.28);
        let h_w = iw * (0.14 * (hold / 2000.0)).clamp(0.0, 0.16);
        let d_w = iw * (0.05 + 0.20 * (dec.ln() / 10000.0f32.ln())).clamp(0.04, 0.24);
        let r_w = iw * (0.05 + 0.22 * (rel.ln() / 10000.0f32.ln())).clamp(0.04, 0.26);
        let s_w = (iw - a_w - h_w - d_w - r_w).max(iw * 0.12);
        let sus_y = bot - ih * (sus / 100.0).clamp(0.0, 1.0);
        let exp = 2.0f32.powf((-curve / 100.0) * 1.5);

        let mut pts = Vec::with_capacity(64);
        let x0 = r.min.x + pad;
        for i in 0..=14 {
            let t = i as f32 / 14.0;
            pts.push(pos2(x0 + a_w * t, bot - ih * t.powf(exp)));
        }
        let x_h = x0 + a_w + h_w;
        pts.push(pos2(x_h, top));
        for i in 1..=14 {
            let t = i as f32 / 14.0;
            let k = 1.0 - (1.0 - t).powf(exp);
            pts.push(pos2(x_h + d_w * t, top + (sus_y - top) * k));
        }
        let x_s = x_h + d_w + s_w;
        pts.push(pos2(x_s, sus_y));
        for i in 1..=14 {
            let t = i as f32 / 14.0;
            let k = 1.0 - (1.0 - t).powf(exp);
            pts.push(pos2(x_s + r_w * t, sus_y + (bot - sus_y) * k));
        }
        p.add(Shape::line(pts, Stroke::new(2.0, AMBER)));
    });
}

const NKSP_PRESETS: &[(&str, &str)] = &[
    (
        "Velocity -> Cutoff, Fade In & Attack",
        "{ Soft notes fade in gently with a warm filter; hard notes punch bright }\non init\n    set_engine_par($ENGINE_PAR_RESONANCE, 20, 0, -1, -1)\n    set_engine_par($ENGINE_PAR_CURVE, -30, 0, -1, -1)\nend on\n\non note\n    declare $cut := 400 + $EVENT_VELOCITY * 120\n    declare $fi := clamp(180 - $EVENT_VELOCITY * 1.4, 0, 200)\n    set_engine_par($ENGINE_PAR_CUTOFF, $cut, 0, -1, -1)\n    set_engine_par($ENGINE_PAR_FADE_IN, $fi, 0, -1, -1)\n    set_engine_par($ENGINE_PAR_ATTACK, 1 + $fi * 0.25, 0, -1, -1)\nend on\n",
    ),
    (
        "Humanize Pan, Cutoff & Volume",
        "{ Subtle per-note random variation for natural acoustic feel }\non note\n    set_engine_par($ENGINE_PAR_PAN, random(-22, 22), 0, -1, -1)\n    set_engine_par($ENGINE_PAR_VOLUME, random(-2.5, 0.5), 0, -1, -1)\n    set_engine_par($ENGINE_PAR_CUTOFF, random(3200, 9500), 0, -1, -1)\n    set_engine_par($ENGINE_PAR_ATTACK, random(1, 14), 0, -1, -1)\nend on\n",
    ),
    (
        "Mod Wheel (CC1) -> Cutoff, Resonance, Drive & Mod",
        "{ Sweep CC1 (Mod Wheel) to open filter, add drive & boost modulation }\non controller\n    if ($CC_NUM = 1)\n        set_engine_par($ENGINE_PAR_CUTOFF, 250 + $CC_VAL * 140, 0, -1, -1)\n        set_engine_par($ENGINE_PAR_RESONANCE, $CC_VAL * 0.55, 0, -1, -1)\n        set_engine_par($ENGINE_PAR_DRIVE, $CC_VAL * 0.6, 0, -1, -1)\n        set_engine_par($ENGINE_PAR_MOD_AMOUNT, $CC_VAL * 0.78, 0, 0, -1)\n    end if\nend on\n",
    ),
    (
        "Full Sample Start/End & AHDSR Envelope",
        "{ Automate start, end, fade in/out, and full AHDSR envelope }\non init\n    set_engine_par($ENGINE_PAR_START, 2, 0, -1, -1)\n    set_engine_par($ENGINE_PAR_END, 95, 0, -1, -1)\n    set_engine_par($ENGINE_PAR_FADE_IN, 25, 0, -1, -1)\n    set_engine_par($ENGINE_PAR_FADE_OUT, 160, 0, -1, -1)\n    set_engine_par($ENGINE_PAR_CURVE, -33, 0, -1, -1)\n    set_engine_par($ENGINE_PAR_ATTACK, 35, 0, -1, -1)\n    set_engine_par($ENGINE_PAR_HOLD, 15, 0, -1, -1)\n    set_engine_par($ENGINE_PAR_DECAY, 450, 0, -1, -1)\n    set_engine_par($ENGINE_PAR_SUSTAIN, 78, 0, -1, -1)\n    set_engine_par($ENGINE_PAR_RELEASE, 320, 0, -1, -1)\n    set_engine_par($ENGINE_PAR_LFO_RATE, 3.2, 0, -1, -1)\nend on\n",
    ),
    (
        "Keyswitch Automation (Velocity & CC1)",
        "{ Switch articulations automatically via $ENGINE_PAR_KEYSWITCH }\non note\n    if ($EVENT_VELOCITY > 95)\n        set_engine_par($ENGINE_PAR_KEYSWITCH, 25, -1, -1, -1)\n    else\n        set_engine_par($ENGINE_PAR_KEYSWITCH, 24, -1, -1, -1)\n    end if\nend on\n",
    ),
];

/// Renders the NKSP Script Editor tab inside `ZoneSampler`.
pub(super) fn show_script_editor(ui: &mut Ui, tid: TrackId, spec: &mut ZoneInstrumentSpec, dirty: &mut bool) {
    module_frame(ui, "NKSP Script Automation", |ui| {
        ui.horizontal(|ui| {
            let lbl = if spec.script_enabled { "Script Active" } else { "Script Bypassed" };
            if amber_toggle(ui, lbl, &mut spec.script_enabled) {
                *dirty = true;
            }
            ui.menu_button("Presets", |ui| {
                for &(name, code) in NKSP_PRESETS {
                    if ui.button(name).clicked() {
                        spec.script = code.to_string();
                        spec.script_enabled = true;
                        *dirty = true;
                        ui.close();
                    }
                }
            });
            if ui.button("Clear").clicked() {
                spec.script.clear();
                spec.script_enabled = false;
                *dirty = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if spec.script.trim().is_empty() {
                    ui.label(RichText::new("No script").font(mono(10.0)).color(Color32::from_rgb(170, 166, 156)));
                } else {
                    match soundcraft_dsp::plugins::nksp::compile(&spec.script) {
                        Ok(prog) => {
                            ui.label(
                                RichText::new(format!("Compiled OK · {} statements, {} vars", prog.statement_count(), prog.num_vars))
                                    .font(mono(10.0))
                                    .color(Color32::from_rgb(104, 218, 118)),
                            );
                        }
                        Err(err) => {
                            ui.label(RichText::new(err).font(mono(10.0)).color(Color32::from_rgb(248, 108, 96)));
                        }
                    }
                }
            });
        });

        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt(("zs_nksp_edit", tid.0)).max_height(210.0).show(ui, |ui| {
            let resp =
                ui.add(egui::TextEdit::multiline(&mut spec.script).font(mono(11.5)).code_editor().desired_width(f32::INFINITY).desired_rows(12));
            if resp.changed() {
                *dirty = true;
            }
        });

        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Callbacks: on init | on note | on release | on controller   Vars: $EVENT_NOTE $EVENT_VELOCITY $NOTE_COUNT $CC_NUM $CC_VAL",
            )
            .font(mono(9.5))
            .color(Color32::from_rgb(198, 192, 178)),
        );
        ui.label(
            RichText::new(
                "Params ($ENGINE_PAR_*): START, END, FADE_IN, FADE_OUT, VOLUME, PAN, CUTOFF, RESONANCE, DRIVE, MOD_AMOUNT, LFO_RATE, CURVE, ATTACK, HOLD, DECAY, SUSTAIN, RELEASE",
            )
            .font(mono(9.5))
            .color(AMBER),
        );
    });
}
