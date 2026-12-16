//! AI Conductor panel: embedded `micro-ai` natural-language conducting + AIEP directive controls.

use egui::{Color32, RichText, Ui, vec2};
use serde_json::json;
use soundcraft_midi::conductor::{ConductReport, ConductorDirective, DEFAULT_CONDUCTOR_SEED};
use soundcraft_model::ClipId;

use crate::SoundApp;

const QUICK_STYLES: &[(&str, &str)] = &[
    ("Romantic Rubato", "romantic rubato, warm swell and gentle rit at end"),
    ("Cinematic Swell", "cinematic film score swell with smooth connected notes"),
    ("Solo Piano", "intimate solo piano with gentle chord roll"),
    ("Chamber Strings", "chamber string quartet with expressive dynamics"),
    ("Laid-Back Jazz", "laid back jazz piano feel with rolled chords"),
    ("Acoustic Strum", "natural acoustic guitar strum"),
    ("Baroque Crisp", "baroque crisp bach with clean pocket"),
    ("Tight Groove", "tight studio groove with subtle humanize"),
];

#[derive(Clone)]
struct ConductorUiState {
    prompt: String,
    directive: ConductorDirective,
    intensity: f32,
    apply_timing: bool,
    apply_velocity: bool,
    apply_articulation: bool,
    apply_tempo_map: bool,
    seed: u64,
    last_source: String,
    last_report: Option<ConductReport>,
    last_error: Option<String>,
}

impl Default for ConductorUiState {
    fn default() -> Self {
        Self {
            prompt: "romantic rubato, warm swell and gentle rit at end".to_string(),
            directive: ConductorDirective::default(),
            intensity: 1.0,
            apply_timing: true,
            apply_velocity: true,
            apply_articulation: true,
            apply_tempo_map: false,
            seed: DEFAULT_CONDUCTOR_SEED,
            last_source: "ready".to_string(),
            last_report: None,
            last_error: None,
        }
    }
}

/// Show the floating AI Conductor window when `app.ui.show_conductor` is true.
pub fn show(app: &mut SoundApp, ctx: &egui::Context) {
    let mut open = app.ui.show_conductor;
    if !open {
        return;
    }
    let state_id = egui::Id::unique("soundstages_ai_conductor_state");
    let mut st = ctx.data_mut(|d| d.get_temp::<ConductorUiState>(state_id).unwrap_or_default());

    let clip_ctx = active_midi_context(app);
    egui::Window::new("AI Conductor (Micro-AI)")
        .id(egui::Id::unique("AI Conductor"))
        .open(&mut open)
        .resizable(true)
        .default_size(vec2(520.0, 470.0))
        .min_size(vec2(440.0, 380.0))
        .show(ctx, |ui| {
            draw_header(ui, &clip_ctx, &st.last_source);
            ui.add_space(6.0);
            draw_prompt_section(app, ui, &mut st, &clip_ctx);
            ui.add_space(6.0);
            draw_directive_controls(ui, &mut st.directive);
            ui.add_space(8.0);
            draw_apply_section(app, ui, &mut st, &clip_ctx);
            draw_report_footer(ui, &st);
        });

    ctx.data_mut(|d| d.insert_temp(state_id, st));
    app.ui.show_conductor = open;
}

struct ClipContext {
    clip_id: ClipId,
    track_name: String,
    clip_name: String,
    instrument: &'static str,
    bpm: f64,
    note_count: usize,
}

fn active_midi_context(app: &SoundApp) -> Option<ClipContext> {
    let cid = crate::midi_editor::target_clip(app)?;
    let s = app.engine.session();
    let (tid, clip) = s.find_clip(cid)?;
    let note_count = match &clip.content {
        soundcraft_model::ClipContent::Midi { sequence } => sequence.notes.len(),
        _ => return None,
    };
    let track_name = s.track(tid).map_or_else(String::new, |t| t.name.clone());
    let base_tick = s.tempo.samples_to_ticks(clip.start, s.sample_rate);
    let bpm = s.tempo.tempo_at_tick(base_tick);
    let instrument = soundcraft_engine::conductor_ai::guess_instrument(&track_name);
    Some(ClipContext {
        clip_id: cid,
        track_name,
        clip_name: clip.name.clone(),
        instrument,
        bpm,
        note_count,
    })
}

fn draw_header(ui: &mut Ui, ctx: &Option<ClipContext>, source: &str) {
    ui.horizontal(|ui| {
        if let Some(c) = ctx {
            ui.label(RichText::new(format!("{} — {}", c.track_name, c.clip_name)).strong());
            ui.label(
                RichText::new(format!("({} · {:.0} BPM · {} notes)", c.instrument, c.bpm, c.note_count))
                    .small()
                    .color(Color32::from_gray(165)),
            );
        } else {
            ui.label(RichText::new("Select a MIDI clip to conduct").color(Color32::from_rgb(230, 180, 90)));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let badge_color = if source == "micro-ai" {
                Color32::from_rgb(90, 210, 150)
            } else {
                Color32::from_gray(150)
            };
            ui.label(RichText::new(format!("Model: {source}")).small().color(badge_color));
        });
    });
}

fn infer_from_prompt(app: &mut SoundApp, st: &mut ConductorUiState, ctx: &Option<ClipContext>) {
    let inst = ctx.as_ref().map(|c| c.instrument).unwrap_or("piano");
    let bpm = ctx.as_ref().map(|c| c.bpm).unwrap_or(120.0);
    let params = json!({
        "prompt": st.prompt,
        "instrument": inst,
        "bpm": bpm,
    });
    match app.engine.execute("midi.conduct_infer", &params) {
        Ok(val) => {
            if let Ok(dir) = serde_json::from_value::<ConductorDirective>(val["directive"].clone()) {
                st.directive = dir;
            }
            st.last_source = val["source"].as_str().unwrap_or("micro-ai").to_string();
            st.last_error = None;
        }
        Err(err) => {
            st.last_error = Some(err.to_string());
        }
    }
}

fn draw_prompt_section(app: &mut SoundApp, ui: &mut Ui, st: &mut ConductorUiState, ctx: &Option<ClipContext>) {
    ui.label(RichText::new("Conductor Direction (Natural Language)").small().strong());
    let mut trigger_infer = false;
    ui.horizontal(|ui| {
        let edit = ui.add(
            egui::TextEdit::singleline(&mut st.prompt)
                .desired_width(ui.available_width() - 108.0)
                .hint_text("e.g. romantic rubato, warm swell, laid back jazz, rolled chords..."),
        );
        if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            trigger_infer = true;
        }
        if ui.button("Ask Micro-AI").clicked() {
            trigger_infer = true;
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for &(label, prompt) in QUICK_STYLES {
            if ui.small_button(label).clicked() {
                st.prompt = prompt.to_string();
                trigger_infer = true;
            }
        }
    });

    if trigger_infer {
        infer_from_prompt(app, st, ctx);
    }
}

fn draw_directive_controls(ui: &mut Ui, d: &mut ConductorDirective) {
    ui.group(|ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("AIEP Conducting Parameters").small().strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format!("Style: {}", d.style)).small().color(Color32::from_rgb(130, 195, 255)));
            });
        });
        ui.separator();
        egui::Grid::new("conductor_params_grid").num_columns(4).spacing(vec2(10.0, 4.0)).show(ui, |ui| {
            ui.label("Rubato");
            ui.add(egui::DragValue::new(&mut d.rubato).range(0.0..=1.0).speed(0.02).fixed_decimals(2));
            ui.label("Tempo Drift");
            ui.add(egui::DragValue::new(&mut d.tempo_drift).range(0.0..=0.15).speed(0.005).fixed_decimals(2));
            ui.end_row();

            ui.label("Phrase Arch");
            ui.add(egui::DragValue::new(&mut d.phrase_arch).range(0.0..=1.0).speed(0.02).fixed_decimals(2));
            ui.label("Pocket (ms)");
            ui.add(egui::DragValue::new(&mut d.push_ms).range(-25..=25).speed(1));
            ui.end_row();

            ui.label("Chord Roll (ms)");
            ui.add(egui::DragValue::new(&mut d.chord_roll_ms).range(0..=45).speed(1));
            ui.label("Metric Accent");
            ui.add(egui::DragValue::new(&mut d.accent).range(0.0..=1.0).speed(0.02).fixed_decimals(2));
            ui.end_row();

            ui.label("Legato");
            ui.add(egui::DragValue::new(&mut d.legato).range(0.45..=1.15).speed(0.02).fixed_decimals(2));
            ui.label("Breath (ms)");
            ui.add(egui::DragValue::new(&mut d.breath_ms).range(0..=90).speed(2));
            ui.end_row();

            ui.label("Human Jitter (ms)");
            ui.add(egui::DragValue::new(&mut d.jitter_ms).range(0..=18).speed(1));
            ui.label("End Rit.");
            ui.add(egui::DragValue::new(&mut d.rit_end).range(0.0..=0.30).speed(0.01).fixed_decimals(2));
            ui.end_row();
        });
    });
}

fn draw_apply_section(app: &mut SoundApp, ui: &mut Ui, st: &mut ConductorUiState, ctx: &Option<ClipContext>) {
    ui.horizontal(|ui| {
        ui.label("Intensity");
        ui.add(egui::Slider::new(&mut st.intensity, 0.0..=1.5).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
    });
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut st.apply_timing, "Timing & Rubato");
        ui.checkbox(&mut st.apply_velocity, "Dynamics & Arch");
        ui.checkbox(&mut st.apply_articulation, "Legato & Breath");
        ui.checkbox(&mut st.apply_tempo_map, "Write Tempo Map");
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let can_apply = ctx.is_some();
        let conduct_btn = egui::Button::new(RichText::new("Conduct Clip").strong())
            .fill(if can_apply { Color32::from_rgb(45, 115, 200) } else { Color32::from_gray(60) });
        if ui.add_enabled(can_apply, conduct_btn).clicked()
            && let Some(c) = ctx
        {
            apply_conduct(app, st, c);
        }
        if ui.add_enabled(can_apply, egui::Button::new("New Take")).clicked()
            && let Some(c) = ctx
        {
            st.seed = st.seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let _ = app.engine.undo();
            apply_conduct(app, st, c);
        }
        if ui.button("Undo").clicked() {
            let _ = app.engine.undo();
        }
    });
}

fn apply_conduct(app: &mut SoundApp, st: &mut ConductorUiState, c: &ClipContext) {
    let params = json!({
        "clip": c.clip_id.0,
        "directive": st.directive,
        "intensity": st.intensity,
        "apply_timing": st.apply_timing,
        "apply_velocity": st.apply_velocity,
        "apply_articulation": st.apply_articulation,
        "apply_tempo_map": st.apply_tempo_map,
        "seed": st.seed,
    });
    match app.engine.execute("midi.conduct", &params) {
        Ok(val) => {
            st.last_report = serde_json::from_value::<ConductReport>(val["report"].clone()).ok();
            st.last_error = None;
        }
        Err(err) => {
            st.last_error = Some(err.to_string());
        }
    }
}

fn draw_report_footer(ui: &mut Ui, st: &ConductorUiState) {
    if let Some(err) = &st.last_error {
        ui.add_space(4.0);
        ui.label(RichText::new(err).small().color(Color32::from_rgb(240, 100, 100)));
    } else if let Some(rep) = &st.last_report {
        ui.add_space(4.0);
        let tempo_note = if rep.tempo_points.is_empty() {
            String::new()
        } else {
            format!(" · {} tempo pts", rep.tempo_points.len())
        };
        ui.label(
            RichText::new(format!(
                "Conducted {} notes · {} phrases · {} chords rolled · avg ±{:.1} ms · vel {}–{}{}",
                rep.notes_conducted,
                rep.phrases_detected,
                rep.chords_rolled,
                rep.mean_timing_shift_ms,
                rep.velocity_min,
                rep.velocity_max,
                tempo_note,
            ))
            .small()
            .color(Color32::from_rgb(140, 215, 165)),
        );
    }
}
