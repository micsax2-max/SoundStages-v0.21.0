//! Logic-style Bottom Docked Editor Pane: unified tabbed container hosting
//! Piano Roll (MIDI), Audio Track (Pitch & Time workspace), and Tempo & Grid.

use crate::SoundApp;
use crate::theme::{Tokens, bold, mono, regular, rgb};
use egui::{Align2, Color32, CornerRadius, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_model::{Clip, ClipContent, Session, TrackId};

/// Active tab inside the Bottom Docked Editor Pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditorTab {
    #[default]
    PianoRoll,
    AudioTrack,
    TempoGrid,
}

impl EditorTab {
    const ALL: [Self; 3] = [Self::PianoRoll, Self::AudioTrack, Self::TempoGrid];

    const fn label(self) -> &'static str {
        match self {
            Self::PianoRoll => "Piano Roll",
            Self::AudioTrack => "Audio Track",
            Self::TempoGrid => "Tempo & Grid",
        }
    }
}

/// Persisted UI state for the Audio Track / Pitch & Time inspector controls.
#[derive(Clone, Debug)]
struct AudioInspectorState {
    pitch_correction: f32,
    time_quantize: &'static str,
    quantize_strength: f32,
    scale_quantize: &'static str,
}

impl Default for AudioInspectorState {
    fn default() -> Self {
        Self { pitch_correction: 0.0, time_quantize: "Off", quantize_strength: 100.0, scale_quantize: "Off" }
    }
}

/// Draw the unified Bottom Docked Editor Pane inside the lower dock body.
pub fn show(app: &mut SoundApp, ui: &mut Ui) {
    let t = Tokens::current();
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, t.window_bg);

    let tab_id = ui.make_persistent_id("bottom_editor_active_tab");
    let mut active = ui.ctx().data_mut(|d| d.get_temp::<EditorTab>(tab_id)).unwrap_or_else(|| default_tab_for_session(app.engine.session()));

    // Top centered tab bar matching Logic Pro's Track / File / Smart Tempo header.
    let bar = Rect::from_min_max(full.min, pos2(full.max.x, full.min.y + 26.0));
    ui.painter().rect_filled(bar, 0.0, t.panel_bg2);
    ui.painter().line_segment([pos2(bar.min.x, bar.min.y + 0.5), pos2(bar.max.x, bar.min.y + 0.5)], Stroke::new(1.0, t.border));
    ui.painter().line_segment([pos2(bar.min.x, bar.max.y - 0.5), pos2(bar.max.x, bar.max.y - 0.5)], Stroke::new(1.0, t.border));

    let tab_w = 108.0;
    let total_w = tab_w * EditorTab::ALL.len() as f32;
    let start_x = (bar.center().x - total_w * 0.5).max(bar.min.x + 8.0);
    for (i, tab) in EditorTab::ALL.into_iter().enumerate() {
        let tr = Rect::from_min_size(pos2(start_x + i as f32 * tab_w, bar.min.y + 3.0), vec2(tab_w - 2.0, bar.height() - 6.0));
        let resp = ui.interact(tr, ui.scope_id().with(("ed_tab", i)), Sense::click());
        let on = active == tab;
        let fill = if on {
            t.accent
        } else if resp.hovered() {
            t.button
        } else {
            t.panel_bg
        };
        ui.painter().rect(tr, CornerRadius::same(3), fill, Stroke::new(1.0, t.border), StrokeKind::Inside);
        let txt = crate::localization::text(tab.label());
        ui.painter().text(tr.center(), Align2::CENTER_CENTER, txt, bold(10.5), if on { Color32::WHITE } else { t.text_dim });
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, txt));
        if resp.clicked() {
            active = tab;
            ui.ctx().data_mut(|d| d.insert_temp(tab_id, active));
        }
    }

    let body = Rect::from_min_max(pos2(full.min.x, bar.max.y), full.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
    match active {
        EditorTab::PianoRoll => crate::midi_editor::show(app, &mut child),
        EditorTab::AudioTrack => audio_track_editor(app, &mut child, body),
        EditorTab::TempoGrid => tempo_grid_editor(app, &mut child, body),
    }
}

/// Pick the most helpful initial tab based on what is currently selected.
pub(crate) fn default_tab_for_session(session: &Session) -> EditorTab {
    for cid in &session.edit.selected_clips {
        if let Some((_, c)) = session.find_clip(*cid) {
            return match c.content {
                ClipContent::Midi { .. } | ClipContent::Video { .. } => EditorTab::PianoRoll,
                ClipContent::Audio { .. } => EditorTab::AudioTrack,
            };
        }
    }
    if let Some(tid) = session.edit.selected_tracks.first()
        && let Some(tr) = session.track(*tid)
        && tr.kind.is_midi()
    {
        return EditorTab::PianoRoll;
    }
    EditorTab::PianoRoll
}

/// Resolve the active audio clip (selected clip, or first audio clip on a selected track).
pub(crate) fn target_audio_clip(session: &Session) -> Option<(TrackId, Clip)> {
    for cid in &session.edit.selected_clips {
        if let Some((tid, c)) = session.find_clip(*cid)
            && matches!(c.content, ClipContent::Audio { .. })
        {
            return Some((tid, c.clone()));
        }
    }
    for tid in &session.edit.selected_tracks {
        if let Some(tr) = session.track(*tid)
            && let Some(c) = tr.clips().iter().find(|c| matches!(c.content, ClipContent::Audio { .. }))
        {
            return Some((*tid, c.clone()));
        }
    }
    session.tracks.iter().find_map(|tr| tr.clips().iter().find(|c| matches!(c.content, ClipContent::Audio { .. })).map(|c| (tr.id, c.clone())))
}

/// Logic-style Audio Track / Pitch & Time editor pane.
fn audio_track_editor(app: &mut SoundApp, ui: &mut Ui, rect: Rect) {
    let t = Tokens::current();
    let insp_w = 186.0;
    let insp_r = Rect::from_min_max(rect.min, pos2((rect.min.x + insp_w).min(rect.max.x), rect.max.y));
    let canvas_r = Rect::from_min_max(pos2(insp_r.max.x, rect.min.y), rect.max);

    ui.painter().rect_filled(insp_r, 0.0, t.panel_bg);
    ui.painter().line_segment([pos2(insp_r.max.x - 0.5, insp_r.min.y), pos2(insp_r.max.x - 0.5, insp_r.max.y)], Stroke::new(1.0, t.border));

    let target = target_audio_clip(app.engine.session());
    audio_editor_inspector(app, ui, insp_r, target.as_ref());
    audio_editor_canvas(app, ui, canvas_r, target.as_ref());
}

/// Left inspector column inside the Audio Track editor (Pitch Correction, Time Quantize, Gain, Scale).
fn audio_editor_inspector(app: &mut SoundApp, ui: &mut Ui, rect: Rect, target: Option<&(TrackId, Clip)>) {
    let t = Tokens::current();
    let state_id = ui.make_persistent_id("audio_editor_insp_state");
    let mut st = ui.ctx().data_mut(|d| d.get_temp::<AudioInspectorState>(state_id)).unwrap_or_default();

    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(8.0)).layout(egui::Layout::top_down(egui::Align::Min)));
    child.spacing_mut().item_spacing.y = 6.0;

    if let Some((tid, clip)) = target {
        let track_color = app.engine.session().track(*tid).map_or([80, 140, 210], |tr| tr.color);
        child.horizontal(|ui| {
            let (sw, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            ui.painter().rect_filled(sw, 2.0, rgb(track_color));
            ui.label(egui::RichText::new(&clip.name).strong().size(11.0).color(t.header_text));
        });
    } else {
        child.label(egui::RichText::new(crate::localization::text("No Audio Clip")).strong().size(11.0).color(t.text_dim));
    }
    child.separator();

    // Pitch Correction slider (Phase 5 DSP hook).
    child.label(egui::RichText::new(crate::localization::text("Pitch Correction")).small().color(t.text_dim));
    child.add(egui::Slider::new(&mut st.pitch_correction, 0.0..=100.0).suffix("%").fixed_decimals(0));

    // Time Quantize + Strength.
    child.label(egui::RichText::new(crate::localization::text("Time Quantize")).small().color(t.text_dim));
    egui::ComboBox::from_id_salt("audio_time_quantize").selected_text(st.time_quantize).width(156.0).show_ui(&mut child, |ui| {
        for opt in ["Off", "1/4 Note", "1/8 Note", "1/16 Note", "1/8 Triplet"] {
            ui.selectable_value(&mut st.time_quantize, opt, opt);
        }
    });
    child.add(egui::Slider::new(&mut st.quantize_strength, 0.0..=100.0).text(crate::localization::text("Strength")).suffix("%").fixed_decimals(0));

    // Live Clip Gain control.
    child.label(egui::RichText::new(crate::localization::text("Gain")).small().color(t.text_dim));
    if let Some((_, clip)) = target {
        let mut gain = clip.gain_db;
        let resp = child
            .add(egui::Slider::new(&mut gain, -36.0..=24.0).suffix(" dB").fixed_decimals(1))
            .accessible_name(crate::localization::text("Audio clip gain (dB)"));
        if resp.changed() {
            let _ = app.engine.execute_merged("clip.gain", &json!({"clip": clip.id.0, "db": gain}), &format!("ed_cgain:{}", clip.id.0));
        }
        if resp.drag_stopped() || resp.lost_focus() {
            app.engine.end_merge();
        }
    } else {
        child.label(egui::RichText::new("0.0 dB").small().color(t.text_dim));
    }

    // Scale Quantize selector.
    child.label(egui::RichText::new(crate::localization::text("Scale Quantize")).small().color(t.text_dim));
    egui::ComboBox::from_id_salt("audio_scale_quantize").selected_text(st.scale_quantize).width(156.0).show_ui(&mut child, |ui| {
        for opt in ["Off", "Major", "Natural Minor", "Pentatonic", "Chromatic"] {
            ui.selectable_value(&mut st.scale_quantize, opt, opt);
        }
    });

    ui.ctx().data_mut(|d| d.insert_temp(state_id, st));
}

/// Right waveform + vertical piano-key pitch ruler canvas for the Audio Track editor.
fn audio_editor_canvas(app: &SoundApp, ui: &mut Ui, rect: Rect, target: Option<&(TrackId, Clip)>) {
    let t = Tokens::current();
    ui.painter().rect_filled(rect, 0.0, t.playlist_bg);

    let key_w = 24.0;
    let keys_r = Rect::from_min_max(rect.min, pos2((rect.min.x + key_w).min(rect.max.x), rect.max.y));
    let wave_area = Rect::from_min_max(pos2(keys_r.max.x, rect.min.y), rect.max);

    // Mini vertical piano pitch strip (2 octaves C3..C5) matching Logic Pro's Pitch Editor layout.
    let rows = 24;
    let row_h = (keys_r.height() / rows as f32).max(4.0);
    for i in 0..rows {
        let pitch: i32 = 72 - i;
        let y0 = keys_r.min.y + i as f32 * row_h;
        let kr = Rect::from_min_size(pos2(keys_r.min.x, y0), vec2(key_w, row_h));
        let black = matches!(pitch.rem_euclid(12), 1 | 3 | 6 | 8 | 10);
        ui.painter().rect_filled(kr, 0.0, if black { Color32::from_rgb(32, 33, 36) } else { Color32::from_rgb(208, 210, 214) });
        ui.painter().line_segment([pos2(kr.min.x, kr.max.y), pos2(kr.max.x, kr.max.y)], Stroke::new(0.5, t.border));
        if pitch.rem_euclid(12) == 0 {
            let oct = pitch / 12 - 1;
            ui.painter().text(pos2(kr.min.x + 2.0, kr.center().y), Align2::LEFT_CENTER, format!("C{oct}"), regular(8.0), t.text_dark);
        }
        // Subtle horizontal pitch lane guide across the waveform canvas.
        let lane_bg = if black { t.playlist_bg } else { t.playlist_alt };
        ui.painter().rect_filled(Rect::from_min_size(pos2(wave_area.min.x, y0), vec2(wave_area.width(), row_h)), 0.0, lane_bg);
    }
    ui.painter().line_segment([pos2(keys_r.max.x, keys_r.min.y), pos2(keys_r.max.x, keys_r.max.y)], Stroke::new(1.0, t.border));

    let Some((tid, clip)) = target else {
        ui.painter().text(
            wave_area.center(),
            Align2::CENTER_CENTER,
            crate::localization::text("Select an audio clip to inspect its waveform and pitch"),
            regular(12.0),
            t.text_dim,
        );
        return;
    };

    // Clip header bar at the top of the waveform canvas, with synced Logic Pro yellow Cycle ribbon overlay.
    let hdr_r = Rect::from_min_max(wave_area.min, pos2(wave_area.max.x, wave_area.min.y + 20.0));
    let track_col = app.engine.session().track(*tid).map_or([80, 140, 210], |tr| tr.color);
    ui.painter().rect_filled(hdr_r, 0.0, rgb(track_col).lerp_to_gamma(Color32::WHITE, 0.25));
    let s = app.engine.session();
    let sel = s.edit.selection;
    if !sel.is_empty() && clip.length > 0 {
        let a = ((sel.start - clip.start) as f32 / clip.length as f32).clamp(0.0, 1.0);
        let b = ((sel.end - clip.start) as f32 / clip.length as f32).clamp(0.0, 1.0);
        if b > a {
            let cyc =
                Rect::from_min_max(pos2(hdr_r.min.x + a * hdr_r.width(), hdr_r.min.y), pos2(hdr_r.min.x + b * hdr_r.width(), hdr_r.min.y + 6.0));
            let col = if s.edit.loop_playback { Color32::from_rgb(228, 184, 34) } else { Color32::from_rgb(94, 88, 62) };
            ui.painter().rect_filled(cyc, 1.0, col);
        }
    }
    ui.painter().text(pos2(hdr_r.min.x + 8.0, hdr_r.center().y + 1.0), Align2::LEFT_CENTER, &clip.name, bold(10.5), t.text_dark);

    let body = Rect::from_min_max(pos2(wave_area.min.x, hdr_r.max.y), wave_area.max).shrink2(vec2(6.0, 10.0));
    if body.width() <= 4.0 || body.height() <= 8.0 {
        return;
    }

    // Center zero-crossing reference line.
    ui.painter().line_segment([pos2(body.min.x, body.center().y), pos2(body.max.x, body.center().y)], Stroke::new(1.0, t.bar_line));

    // Draw real audio waveform peaks fitted cleanly across `body`.
    let ClipContent::Audio { source, offset } = clip.content else {
        return;
    };
    let Some(audio) = app.engine.session().pool.get(source) else {
        return;
    };
    let Some(samples) = audio.channel(0) else {
        return;
    };
    let cols = (body.width() as usize).clamp(16, 1200);
    let start_s = offset.max(0) as usize;
    let len_s = (clip.length.max(1) as usize).min(samples.len().saturating_sub(start_s));
    if len_s == 0 {
        return;
    }
    let gain = 10.0_f32.powf(clip.gain_db / 20.0);
    let wave_col = rgb(track_col).lerp_to_gamma(Color32::WHITE, 0.4);
    let half_h = body.height() * 0.45;
    let cy = body.center().y;
    for col in 0..cols {
        let i0 = start_s + col * len_s / cols;
        let i1 = (start_s + (col + 1) * len_s / cols).max(i0 + 1).min(samples.len());
        let (mut lo, mut hi) = (0.0_f32, 0.0_f32);
        let step = ((i1 - i0) / 64).max(1);
        let mut i = i0;
        while i < i1 {
            let v = (samples[i] * gain).clamp(-1.0, 1.0);
            lo = lo.min(v);
            hi = hi.max(v);
            i += step;
        }
        let x = body.min.x + body.width() * (col as f32 + 0.5) / cols as f32;
        ui.painter().line_segment([pos2(x, cy - hi * half_h), pos2(x, cy - lo * half_h)], Stroke::new(1.2, wave_col));
    }

    // Playhead overlay when playback position is inside this clip.
    let pos = app.position();
    if pos >= clip.start && pos <= clip.end() && clip.length > 0 {
        let frac = (pos - clip.start) as f32 / clip.length as f32;
        let px = body.min.x + frac * body.width();
        ui.painter().line_segment([pos2(px, hdr_r.min.y), pos2(px, wave_area.max.y)], Stroke::new(1.5, t.playback));
    }
}

/// Docked Tempo & Grid editor tab: interactive tempo curve + session tempo/meter summary.
fn tempo_grid_editor(app: &mut SoundApp, ui: &mut Ui, rect: Rect) {
    let t = Tokens::current();
    let s = app.engine.session();
    let sr = s.sample_rate;
    let info_w = 186.0;
    let info_r = Rect::from_min_max(rect.min, pos2((rect.min.x + info_w).min(rect.max.x), rect.max.y));
    let graph_r = Rect::from_min_max(pos2(info_r.max.x, rect.min.y), rect.max);

    ui.painter().rect_filled(info_r, 0.0, t.panel_bg);
    ui.painter().line_segment([pos2(info_r.max.x - 0.5, info_r.min.y), pos2(info_r.max.x - 0.5, info_r.max.y)], Stroke::new(1.0, t.border));

    let tick = s.tempo.samples_to_ticks(app.position(), sr);
    let bpm = s.tempo.tempo_at_tick(tick);
    let meter = s.tempo.meter_at_tick(tick);
    let ev_count = s.tempo.tempos().len();

    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(info_r.shrink(10.0)).layout(egui::Layout::top_down(egui::Align::Min)));
    child.spacing_mut().item_spacing.y = 6.0;
    child.label(egui::RichText::new(crate::localization::text("Session Tempo")).strong().size(11.0).color(t.header_text));
    child.label(egui::RichText::new(format!("{bpm:.2} BPM")).font(mono(16.0)).color(t.lcd_text));
    child.label(
        egui::RichText::new(format!("{}: {}/{}", crate::localization::text("Meter"), meter.numerator, meter.denominator)).small().color(t.text),
    );
    child.label(egui::RichText::new(format!("{}: {} Hz", crate::localization::text("Sample Rate"), sr.hz())).small().color(t.text_dim));
    child.label(egui::RichText::new(format!("{}: {ev_count}", crate::localization::text("Tempo Events"))).small().color(t.text_dim));
    child.add_space(6.0);
    child.label(
        egui::RichText::new(crate::localization::text("Click the curve to add a tempo point; Alt-click to remove.")).small().color(t.text_dim),
    );

    // Tempo curve canvas.
    ui.painter().rect_filled(graph_r, 0.0, t.lcd_bg);
    let pad = graph_r.shrink2(vec2(12.0, 14.0));
    if pad.width() <= 10.0 || pad.height() <= 10.0 {
        return;
    }
    let evs = s.tempo.tempos().to_vec();
    let (lo, hi) = evs.iter().fold((f64::MAX, f64::MIN), |(a, b), e| (a.min(e.bpm), b.max(e.bpm)));
    let (lo, hi) = ((lo - 20.0).max(20.0), (hi + 20.0).min(300.0));
    let max_tick = evs.last().map_or(1, |e| e.tick).max(16 * 960);
    let x_of = |tk: i64| pad.min.x + (tk as f32 / max_tick as f32).clamp(0.0, 1.0) * pad.width();
    let y_of = |b: f64| pad.max.y - ((b - lo) / (hi - lo).max(1.0)) as f32 * pad.height();

    for frac in [0.0_f32, 0.25, 0.5, 0.75, 1.0] {
        let y = pad.min.y + frac * pad.height();
        ui.painter().line_segment([pos2(pad.min.x, y), pos2(pad.max.x, y)], Stroke::new(1.0, t.lcd_divider));
    }

    let mut pts = Vec::new();
    for (k, e) in evs.iter().enumerate() {
        let x = x_of(e.tick);
        let x_next = evs.get(k + 1).map_or(pad.max.x, |n| x_of(n.tick));
        pts.push(pos2(x, y_of(e.bpm)));
        pts.push(pos2(x_next, y_of(e.bpm)));
        ui.painter().circle_filled(pos2(x, y_of(e.bpm)), 3.5, t.accent);
    }
    ui.painter().add(Shape::line(pts, Stroke::new(1.8, t.accent)));

    let resp = ui.interact(pad, ui.scope_id().with("bottom_tempo_curve"), Sense::click());
    if resp.clicked()
        && let Some(p) = resp.interact_pointer_pos()
    {
        let frac_x = ((p.x - pad.min.x) / pad.width()).clamp(0.0, 1.0);
        let at_tick = (f64::from(frac_x) * max_tick as f64) as i64;
        let at_samples = app.engine.session().tempo.tick_to_samples(at_tick, sr);
        if ui.input(|i| i.modifiers.alt) {
            if let Some(near) = evs
                .iter()
                .filter(|e| e.tick > 0)
                .min_by_key(|e| ((x_of(e.tick) - p.x).abs() * 10.0) as i64)
                .map(|e| app.engine.session().tempo.tick_to_samples(e.tick, sr))
            {
                let _ = app.run("event.tempo_remove", json!({"at": near}));
            }
        } else {
            let new_bpm = lo + f64::from((pad.max.y - p.y) / pad.height()) * (hi - lo);
            let _ = app.run("event.tempo", json!({"bpm": (new_bpm * 10.0).round() / 10.0, "at": at_samples}));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Services;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn bottom_editor_tabs_switch_between_piano_roll_audio_and_tempo() {
        let mut engine = soundcraft_engine::Engine::default();
        engine.execute("track.new", &json!({"name": "Vox", "kind": "audio"})).unwrap();
        let mut app = SoundApp::new(engine, None, Services::default());
        app.set_system_fonts(false);

        let mut harness = Harness::builder().with_size(vec2(900.0, 320.0)).build_ui_state(
            |ui, app: &mut SoundApp| {
                let installed = app.fonts_installed;
                app.logic(ui.ctx());
                if installed {
                    show(app, ui);
                }
            },
            app,
        );
        harness.run_steps(4);
        harness.get_by_label("Audio Track").click();
        harness.run_steps(2);
        harness.get_by_label("Tempo & Grid").click();
        harness.run_steps(2);
        harness.get_by_label("Piano Roll").click();
        harness.run_steps(2);
    }
}
