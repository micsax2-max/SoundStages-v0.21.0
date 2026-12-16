//! AI Composer panel: embeds Wuerfel's Dual-AI Composer (10M Command AI + 10M Piano Melody AI +
//! 14 Style DNA libraries) to sketch melody and harmony/chord ideas directly onto the Piano Roll.

use egui::{Color32, RichText, Ui, vec2};
use serde_json::json;
use soundcraft_model::{ClipContent, ClipId, TrackId, TrackKind};

use crate::SoundApp;

const STYLES: &[(&str, &str)] = &[
    ("maestro", "Maestro (Disklavier)"),
    ("fusion", "Fusion (All Styles)"),
    ("chopin", "Chopin"),
    ("bach", "Bach"),
    ("beethoven", "Beethoven"),
    ("debussy", "Debussy"),
    ("mendelssohn", "Mendelssohn"),
    ("tchaikovsky", "Tchaikovsky"),
    ("puccini", "Puccini"),
    ("classical", "Classical"),
    ("romantic", "Romantic"),
    ("baroque", "Baroque"),
    ("jazz", "Jazz Modal"),
    ("ambient", "Ambient"),
];

const KEYS: &[&str] = &["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
const MODES: &[(&str, &str)] = &[
    ("major", "Major"),
    ("minor", "Minor"),
    ("harmonic_minor", "Harmonic Minor"),
    ("dorian", "Dorian"),
    ("phrygian", "Phrygian"),
    ("lydian", "Lydian"),
    ("mixolydian", "Mixolydian"),
];
const TIME_SIGS: &[&str] = &["4/4", "3/4", "6/8", "2/4", "5/4"];

const PARTS_CHOICES: &[(&str, &str)] = &[
    ("full", "Full (Melody + Chords + Bass)"),
    ("melody_and_chords", "Melody + Chords"),
    ("melody_only", "Melody Only"),
    ("chords_and_bass", "Chords + Bass"),
    ("chords_only", "Harmony / Chords Only"),
    ("bass_only", "Bass Only"),
];

const INSERT_MODES: &[(&str, &str)] = &[
    ("replace", "Replace Clip"),
    ("layer", "Layer (Merge)"),
    ("append", "Append at End"),
];

const IDEA_PRESETS: &[(&str, &str)] = &[
    ("Chopin Nocturne", "8-bar Chopin nocturne in E minor 6/8 at 72 bpm"),
    ("Maestro Grand", "8-bar Maestro concert piano in D minor 4/4"),
    ("Bach Invention", "8-bar Bach counterpoint in C minor 4/4"),
    ("Debussy Dream", "8-bar Debussy impression in F# lydian 3/4"),
    ("Jazz Modal", "8-bar Jazz modal in D dorian 4/4"),
    ("Romantic Waltz", "8-bar Romantic expressive waltz in A minor 3/4"),
    ("Beethoven Drama", "8-bar Beethoven symphonic in C minor 4/4"),
    ("Ambient Float", "8-bar dreamy ambient minimal in G major 4/4"),
];

#[derive(Clone)]
struct ComposerUiState {
    prompt: String,
    use_prompt: bool,
    style: String,
    key: String,
    mode: String,
    bars: usize,
    time_sig: String,
    parts: String,
    insert_mode: String,
    use_neural_melody: bool,
    ornament_density: f32,
    dynamic_phrasing: bool,
    seed: u64,
    last_summary: Option<String>,
    last_error: Option<String>,
}

impl Default for ComposerUiState {
    fn default() -> Self {
        Self {
            prompt: "8-bar Chopin nocturne in E minor 6/8 at 72 bpm".to_string(),
            use_prompt: true,
            style: "maestro".to_string(),
            key: "C".to_string(),
            mode: "major".to_string(),
            bars: 8,
            time_sig: "4/4".to_string(),
            parts: "full".to_string(),
            insert_mode: "replace".to_string(),
            use_neural_melody: true,
            ornament_density: 0.40,
            dynamic_phrasing: true,
            seed: 1787,
            last_summary: None,
            last_error: None,
        }
    }
}

/// Show the floating AI Composer (Wuerfel) window when `app.ui.show_composer` is true.
pub fn show(app: &mut SoundApp, ctx: &egui::Context) {
    let mut open = app.ui.show_composer;
    if !open {
        return;
    }
    let state_id = egui::Id::unique("soundstages_ai_composer_state");
    let mut st = ctx.data_mut(|d| d.get_temp::<ComposerUiState>(state_id).unwrap_or_default());

    let target = active_target(app);
    egui::Window::new("AI Composer (Wuerfel Dual-AI)")
        .id(egui::Id::unique("AI Composer"))
        .open(&mut open)
        .resizable(true)
        .default_size(vec2(560.0, 500.0))
        .min_size(vec2(460.0, 410.0))
        .show(ctx, |ui| {
            draw_header(app, ui, &target);
            ui.add_space(6.0);
            draw_prompt_or_controls(ui, &mut st);
            ui.add_space(6.0);
            draw_parts_and_options(ui, &mut st);
            ui.add_space(8.0);
            draw_action_row(app, ui, &mut st, &target);
            draw_status_footer(ui, &st);
        });

    ctx.data_mut(|d| d.insert_temp(state_id, st));
    app.ui.show_composer = open;
}

struct TargetInfo {
    clip_id: Option<ClipId>,
    track_id: Option<TrackId>,
    label: String,
}

fn active_target(app: &SoundApp) -> TargetInfo {
    let s = app.engine.session();
    if let Some(cid) = crate::midi_editor::target_clip(app)
        && let Some((tid, clip)) = s.find_clip(cid)
        && matches!(clip.content, ClipContent::Midi { .. })
    {
        let tname = s.track(tid).map_or("Track", |t| t.name.as_str());
        return TargetInfo {
            clip_id: Some(cid),
            track_id: Some(tid),
            label: format!("{tname} — {}", clip.name),
        };
    }
    let midi_track = s
        .tracks
        .iter()
        .find(|t| matches!(t.kind, TrackKind::Instrument | TrackKind::Midi));
    if let Some(t) = midi_track {
        return TargetInfo {
            clip_id: None,
            track_id: Some(t.id),
            label: format!("{} (will create MIDI clip)", t.name),
        };
    }
    TargetInfo {
        clip_id: None,
        track_id: None,
        label: "Add an Instrument or MIDI track to sketch".to_string(),
    }
}

fn draw_header(app: &mut SoundApp, ui: &mut Ui, target: &TargetInfo) {
    let (has_cmd, has_mel) = soundcraft_engine::composer_ai::models_available();
    ui.horizontal(|ui| {
        if target.clip_id.is_some() {
            ui.label(RichText::new(&target.label).strong());
        } else if let Some(tid) = target.track_id {
            ui.label(RichText::new(&target.label).color(Color32::from_rgb(230, 195, 110)));
            if ui.small_button("+ New Clip").clicked()
                && let Ok(v) = app.run("midi.new_clip", json!({"track": tid.0}))
                && let Some(cid) = v["clip"].as_u64()
            {
                app.midi.clip = Some(ClipId(cid));
                app.ui.show_midi_editor = true;
            }
        } else {
            ui.label(RichText::new(&target.label).color(Color32::from_rgb(230, 180, 90)));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let badge = match (has_cmd, has_mel) {
                (true, true) => ("Dual 10M AI Ready", Color32::from_rgb(90, 210, 150)),
                (true, false) | (false, true) => ("10M AI Ready", Color32::from_rgb(130, 200, 240)),
                (false, false) => ("Rule Solver", Color32::from_gray(160)),
            };
            ui.label(RichText::new(badge.0).small().color(badge.1));
        });
    });
}

fn draw_prompt_or_controls(ui: &mut Ui, st: &mut ComposerUiState) {
    ui.horizontal(|ui| {
        ui.selectable_value(&mut st.use_prompt, true, "Natural Language (Command AI)");
        ui.selectable_value(&mut st.use_prompt, false, "Style & Key Controls");
    });
    ui.add_space(4.0);

    if st.use_prompt {
        ui.add(
            egui::TextEdit::singleline(&mut st.prompt)
                .desired_width(ui.available_width())
                .hint_text("e.g. 8-bar Chopin nocturne in E minor 6/8; modulate to dominant at bar 5"),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for &(label, prompt) in IDEA_PRESETS {
                if ui.small_button(label).clicked() {
                    st.prompt = prompt.to_string();
                }
            }
        });
    } else {
        egui::Grid::new("composer_controls_grid").num_columns(4).spacing(vec2(10.0, 5.0)).show(ui, |ui| {
            ui.label("Style");
            let cur_style = STYLES.iter().find(|(k, _)| *k == st.style).map_or(st.style.as_str(), |(_, l)| *l);
            egui::ComboBox::from_id_salt("composer_style").selected_text(cur_style).show_ui(ui, |ui| {
                for &(k, l) in STYLES {
                    ui.selectable_value(&mut st.style, k.to_string(), l);
                }
            });
            ui.label("Bars");
            ui.horizontal(|ui| {
                for b in [4usize, 8, 12, 16] {
                    ui.selectable_value(&mut st.bars, b, format!("{b}"));
                }
            });
            ui.end_row();

            ui.label("Key");
            egui::ComboBox::from_id_salt("composer_key").selected_text(&st.key).width(70.0).show_ui(ui, |ui| {
                for &k in KEYS {
                    ui.selectable_value(&mut st.key, k.to_string(), k);
                }
            });
            ui.label("Mode");
            let cur_mode = MODES.iter().find(|(k, _)| *k == st.mode).map_or(st.mode.as_str(), |(_, l)| *l);
            egui::ComboBox::from_id_salt("composer_mode").selected_text(cur_mode).show_ui(ui, |ui| {
                for &(k, l) in MODES {
                    ui.selectable_value(&mut st.mode, k.to_string(), l);
                }
            });
            ui.end_row();

            ui.label("Meter");
            egui::ComboBox::from_id_salt("composer_ts").selected_text(&st.time_sig).width(70.0).show_ui(ui, |ui| {
                for &ts in TIME_SIGS {
                    ui.selectable_value(&mut st.time_sig, ts.to_string(), ts);
                }
            });
            ui.label("");
            ui.label("");
            ui.end_row();
        });
    }
}

fn draw_parts_and_options(ui: &mut Ui, st: &mut ComposerUiState) {
    ui.group(|ui| {
        ui.label(RichText::new("Melody & Harmony / Chords Sketch").small().strong());
        ui.separator();
        egui::Grid::new("composer_parts_grid").num_columns(2).spacing(vec2(12.0, 5.0)).show(ui, |ui| {
            ui.label("Voices to Sketch");
            let cur_parts = PARTS_CHOICES.iter().find(|(k, _)| *k == st.parts).map_or("Full", |(_, l)| *l);
            egui::ComboBox::from_id_salt("composer_parts").selected_text(cur_parts).width(240.0).show_ui(ui, |ui| {
                for &(k, l) in PARTS_CHOICES {
                    ui.selectable_value(&mut st.parts, k.to_string(), l);
                }
            });
            ui.end_row();

            ui.label("Insert Mode");
            let cur_ins = INSERT_MODES.iter().find(|(k, _)| *k == st.insert_mode).map_or("Replace Clip", |(_, l)| *l);
            egui::ComboBox::from_id_salt("composer_insert").selected_text(cur_ins).width(180.0).show_ui(ui, |ui| {
                for &(k, l) in INSERT_MODES {
                    ui.selectable_value(&mut st.insert_mode, k.to_string(), l);
                }
            });
            ui.end_row();
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut st.use_neural_melody, "Neural Piano Melody AI (10M)");
            ui.checkbox(&mut st.dynamic_phrasing, "Golden Ratio Dynamics");
        });
        ui.horizontal(|ui| {
            ui.label("Ornaments");
            ui.add(
                egui::Slider::new(&mut st.ornament_density, 0.0..=1.0)
                    .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
            );
        });
    });
}

fn draw_action_row(app: &mut SoundApp, ui: &mut Ui, st: &mut ComposerUiState, target: &TargetInfo) {
    ui.horizontal(|ui| {
        let can_run = target.clip_id.is_some() || target.track_id.is_some();
        let compose_btn = egui::Button::new(RichText::new("Compose Sketch").strong())
            .fill(if can_run { Color32::from_rgb(50, 130, 95) } else { Color32::from_gray(60) });
        if ui.add_enabled(can_run, compose_btn).clicked() {
            run_compose(app, st, target);
        }
        if ui.add_enabled(can_run, egui::Button::new("New Idea")).clicked() {
            st.seed = st.seed.wrapping_add(0x9E37_79B9);
            run_compose(app, st, target);
        }
        if ui.button("Undo").clicked() {
            let _ = app.engine.undo();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("AI Conductor →").on_hover_text("Open AI Conductor to add live rubato & performance feel").clicked() {
                app.ui.show_conductor = true;
            }
        });
    });
}

fn run_compose(app: &mut SoundApp, st: &mut ComposerUiState, target: &TargetInfo) {
    let cid = if let Some(c) = target.clip_id {
        c
    } else if let Some(tid) = target.track_id {
        match app.run("midi.new_clip", json!({"track": tid.0})) {
            Ok(v) => match v["clip"].as_u64() {
                Some(id) => {
                    app.midi.clip = Some(ClipId(id));
                    ClipId(id)
                }
                None => {
                    st.last_error = Some("Could not create MIDI clip".to_string());
                    return;
                }
            },
            Err(err) => {
                st.last_error = Some(err.to_string());
                return;
            }
        }
    } else {
        st.last_error = Some("No Instrument or MIDI track available".to_string());
        return;
    };

    let prompt = if st.use_prompt { st.prompt.as_str() } else { "" };
    let params = json!({
        "clip": cid.0,
        "prompt": prompt,
        "style": st.style,
        "key": st.key,
        "mode": st.mode,
        "bars": st.bars,
        "time_sig": st.time_sig,
        "parts": st.parts,
        "use_neural_melody": st.use_neural_melody,
        "ornament_density": st.ornament_density,
        "dynamic_phrasing": st.dynamic_phrasing,
        "insert_mode": st.insert_mode,
        "seed": st.seed,
    });

    match app.engine.execute("midi.compose", &params) {
        Ok(val) => {
            app.ui.show_midi_editor = true;
            app.midi.clip = Some(cid);
            let mel = val["melody_notes"].as_u64().unwrap_or(0);
            let ch = val["chord_notes"].as_u64().unwrap_or(0);
            let bas = val["bass_notes"].as_u64().unwrap_or(0);
            let bars = val["bars"].as_u64().unwrap_or(0);
            let style = val["style"].as_str().unwrap_or("Maestro");
            let key = val["key"].as_str().unwrap_or("");
            st.last_summary = Some(format!(
                "Composed {bars} bars ({style} · {key}) — {mel} melody · {ch} chord · {bas} bass notes"
            ));
            st.last_error = None;
        }
        Err(err) => {
            st.last_error = Some(err.to_string());
        }
    }
}

fn draw_status_footer(ui: &mut Ui, st: &ComposerUiState) {
    if let Some(err) = &st.last_error {
        ui.add_space(4.0);
        ui.label(RichText::new(err).small().color(Color32::from_rgb(240, 100, 100)));
    } else if let Some(msg) = &st.last_summary {
        ui.add_space(4.0);
        ui.label(RichText::new(msg).small().color(Color32::from_rgb(140, 215, 165)));
    }
}
