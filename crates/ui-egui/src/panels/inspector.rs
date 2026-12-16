//! Logic-style Left Inspector panel: collapsible Region, Track and Groups accordions
//! above dual side-by-side Channel Strips (selected track + its routed Bus/Master destination).

use crate::SoundApp;
use crate::mix_window::{
    Readout, editable_readout, input_name, insert_slot, instrument_slot, parse_db, parse_pan, route_name, route_popup, send_slot,
};
use crate::theme::{Tokens, bold, mono, regular, rgb};
use crate::widgets::{SelectorLabels, db_text, fader, fader_slot, inset, meter, multi_meter, pan_knob, pan_text, selector_box_named, text_toggle};
use egui::{Align2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_model::{AutomationMode, Clip, Route, Session, Track, TrackId, TrackKind};

/// Total width of the Left Inspector panel (two 104 pt channel strips + dividers).
pub const WIDTH: f32 = 212.0;

/// Draw the full Left Inspector panel.
pub fn show(app: &mut SoundApp, ui: &mut Ui) {
    let t = Tokens::current();
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, t.panel_bg);
    ui.painter().line_segment([pos2(full.max.x - 0.5, full.min.y), pos2(full.max.x - 0.5, full.max.y)], Stroke::new(1.0, t.border));

    let inner = full.with_max_x(full.max.x - 1.0);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
    child.spacing_mut().item_spacing = vec2(0.0, 0.0);

    let (left_id, right_id) = resolve_channel_pair(app.engine.session());
    region_accordion(app, &mut child);
    track_accordion(app, &mut child, left_id);
    groups_accordion(app, &mut child);

    let strips_rect = Rect::from_min_max(child.cursor().min, inner.max);
    if strips_rect.height() >= 80.0 {
        dual_channel_strips(app, &mut child, strips_rect, left_id, right_id);
    }
}

/// Resolve the (selected track, routed destination track) pair for the dual channel strips.
pub(crate) fn resolve_channel_pair(session: &Session) -> (Option<TrackId>, Option<TrackId>) {
    let left_id = session
        .edit
        .selected_tracks
        .iter()
        .copied()
        .find(|id| session.track(*id).is_some_and(|tr| tr.kind != TrackKind::Video))
        .or_else(|| session.tracks.iter().find(|tr| !tr.hidden && tr.kind != TrackKind::Video).map(|tr| tr.id));

    let Some(lid) = left_id else {
        return (None, None);
    };
    let Some(left) = session.track(lid) else {
        return (None, None);
    };

    let bus_aux = match left.mixer.output {
        Route::Bus(bus_id) => {
            session.tracks.iter().find(|tr| tr.id != lid && tr.kind == TrackKind::Aux && tr.mixer.input == Route::Bus(bus_id)).map(|tr| tr.id)
        }
        _ => None,
    };

    let master = session.tracks.iter().find(|tr| tr.id != lid && tr.kind == TrackKind::Master).map(|tr| tr.id);
    let right_id = bus_aux.or(master);
    (Some(lid), right_id)
}

/// Collapsible dark accordion header bar with disclosure triangle, title, and right-aligned summary.
fn accordion_header(ui: &mut Ui, id_key: &str, title: &str, summary: &str) -> bool {
    let t = Tokens::current();
    let id = ui.make_persistent_id(id_key);
    let mut open = ui.ctx().data_mut(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    let fill = if resp.hovered() { t.button } else { t.panel_bg2 };
    ui.painter().rect_filled(r, 0.0, fill);
    ui.painter().line_segment([pos2(r.min.x, r.max.y - 0.5), pos2(r.max.x, r.max.y - 0.5)], Stroke::new(1.0, t.border));

    let tri_cx = r.min.x + 11.0;
    let tri_cy = r.center().y;
    let tri = if open {
        vec![pos2(tri_cx - 3.5, tri_cy - 2.0), pos2(tri_cx + 3.5, tri_cy - 2.0), pos2(tri_cx, tri_cy + 3.0)]
    } else {
        vec![pos2(tri_cx - 2.0, tri_cy - 3.5), pos2(tri_cx + 3.0, tri_cy), pos2(tri_cx - 2.0, tri_cy + 3.5)]
    };
    ui.painter().add(egui::Shape::convex_polygon(tri, t.text_dim, Stroke::NONE));
    ui.painter().text(pos2(r.min.x + 20.0, r.center().y), Align2::LEFT_CENTER, crate::localization::text(title), bold(10.5), t.header_text);
    ui.painter().with_clip_rect(r.shrink2(vec2(6.0, 0.0))).text(
        pos2(r.max.x - 6.0, r.center().y),
        Align2::RIGHT_CENTER,
        summary,
        regular(10.0),
        t.text_dim,
    );
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, title));
    if resp.clicked() {
        open = !open;
        ui.ctx().data_mut(|d| d.insert_temp(id, open));
    }
    open
}

/// First selected clip in the session, if any.
fn selected_clip(session: &Session) -> Option<Clip> {
    let sel = session.edit.selection;
    for tid in &session.edit.selected_tracks {
        if let Some(tr) = session.track(*tid)
            && let Some(c) = tr.clips().iter().find(|c| c.start < sel.end && c.end() > sel.start)
        {
            return Some(c.clone());
        }
    }
    session.edit.selected_tracks.first().and_then(|tid| session.track(*tid)).and_then(|tr| tr.clips().first().cloned())
}

/// Collapsible Region inspector section (selected clip gain, fades, length).
fn region_accordion(app: &mut SoundApp, ui: &mut Ui) {
    let t = Tokens::current();
    let clip = selected_clip(app.engine.session());
    let summary = clip.as_ref().map_or_else(|| crate::localization::text("No Region").to_string(), |c| c.name.clone());
    if !accordion_header(ui, "inspector_region_open", "Region:", &summary) {
        return;
    }
    egui::Frame::NONE.fill(t.strip_section).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let Some(c) = clip else {
            ui.label(egui::RichText::new(crate::localization::text("Select a clip to inspect")).small().color(t.text_dim));
            return;
        };
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(crate::localization::text("Gain")).small().color(t.text_dim));
            let mut gain = c.gain_db;
            let resp = ui
                .add(egui::DragValue::new(&mut gain).speed(0.2).range(-60.0..=36.0).suffix(" dB").fixed_decimals(1))
                .accessible_name(crate::localization::text("Region gain (dB)"));
            if resp.changed() {
                let _ = app.engine.execute_merged("clip.gain", &json!({"clip": c.id.0, "db": gain}), &format!("insp_cgain:{}", c.id.0));
            }
            if resp.drag_stopped() || resp.lost_focus() {
                app.engine.end_merge();
            }
        });
        let sr = app.engine.session().sample_rate.hz().max(1) as f64;
        let len_s = c.length as f64 / sr;
        let fin_ms = c.fade_in.len as f64 * 1000.0 / sr;
        let fout_ms = c.fade_out.len as f64 * 1000.0 / sr;
        ui.label(egui::RichText::new(format!("{}: {len_s:.2} s", crate::localization::text("Length"))).small().color(t.text_dim));
        ui.label(egui::RichText::new(format!("{}: {fin_ms:.0} / {fout_ms:.0} ms", crate::localization::text("Fades"))).small().color(t.text_dim));
        if c.is_audio() {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(crate::localization::text("Speed")).small().color(t.text_dim));
                let stretch = if c.stretch.is_finite() && c.stretch > 0.0 { c.stretch } else { 1.0 };
                let mut speed_pct = (100.0 / stretch).clamp(10.0, 1000.0);
                let resp = ui
                    .add(egui::DragValue::new(&mut speed_pct).speed(0.5).range(10.0..=1000.0).suffix("%").fixed_decimals(1))
                    .accessible_name(crate::localization::text("Region time stretch speed (%)"));
                if resp.changed() {
                    let ratio = (100.0 / speed_pct.max(10.0)).clamp(0.1, 10.0);
                    let _ =
                        app.engine.execute_merged("clip.time_stretch", &json!({"clip": c.id.0, "ratio": ratio}), &format!("insp_cstr:{}", c.id.0));
                }
                if resp.drag_stopped() || resp.lost_focus() {
                    app.engine.end_merge();
                    soundcraft_mix::prime_stretch_cache(app.engine.session());
                }
                if (stretch - 1.0).abs() > 0.005 && ui.small_button("100%").on_hover_text("Reset clip speed to 100%").clicked() {
                    let _ = app.run("clip.time_stretch", json!({"clip": c.id.0, "ratio": 1.0}));
                }
            });
        }
    });
}

/// Collapsible Track inspector section (track kind, format, color swatch, quick actions).
fn track_accordion(app: &mut SoundApp, ui: &mut Ui, track_id: Option<TrackId>) {
    let t = Tokens::current();
    let track = track_id.and_then(|id| app.engine.session().track(id).cloned());
    let summary = track.as_ref().map_or_else(|| crate::localization::text("None").to_string(), |tr| tr.name.clone());
    if !accordion_header(ui, "inspector_track_open", "Track:", &summary) {
        return;
    }
    egui::Frame::NONE.fill(t.strip_section).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let Some(tr) = track else {
            ui.label(egui::RichText::new(crate::localization::text("No track selected")).small().color(t.text_dim));
            return;
        };
        let kind = match tr.kind {
            TrackKind::Audio => "Audio",
            TrackKind::Aux => "Aux",
            TrackKind::Master => "Master",
            TrackKind::Midi => "MIDI",
            TrackKind::Instrument => "Instrument",
            TrackKind::Vca => "VCA",
            TrackKind::Folder => "Folder",
            TrackKind::Video => "Video",
        };
        ui.horizontal(|ui| {
            let (sw, resp) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::click());
            ui.painter().rect(sw, CornerRadius::same(2), rgb(tr.color), Stroke::new(1.0, t.border), StrokeKind::Inside);
            if resp.on_hover_text(crate::localization::text("Color Palette")).clicked() {
                let _ = app.run("window.color_palette", json!({}));
            }
            ui.label(egui::RichText::new(format!("{} · {}", crate::localization::text(kind), tr.format.label())).small().color(t.text));
        });
        if tr.kind.has_playlist() {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if text_toggle(ui, vec2(40.0, 18.0), "Rec", tr.mixer.record_arm, t.rec, crate::localization::text("Record Arm")).clicked() {
                    let _ = app.run("mix.record_arm", json!({"track": tr.id.0}));
                }
                if text_toggle(ui, vec2(40.0, 18.0), "In", tr.mixer.input_monitor, t.input, crate::localization::text("Input Monitor")).clicked() {
                    let _ = app.run("mix.input_monitor", json!({"track": tr.id.0}));
                }
            });
        }
        if tr.kind == TrackKind::Audio {
            track_flex_controls(app, ui, &tr);
        }
    });
}

/// Logic-style Flex & Follow Tempo controls inside the Track Inspector for audio tracks.
fn track_flex_controls(app: &mut SoundApp, ui: &mut Ui, tr: &Track) {
    let t = Tokens::current();
    let flex_on = tr.elastic.is_some();
    let alg = tr.elastic.as_deref().unwrap_or("none");
    ui.add_space(5.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let tip = "Follow Tempo & Pitch-Preserving Flex Time Stretch";
        if text_toggle(ui, vec2(44.0, 18.0), "Flex", flex_on, t.accent, tip).clicked() {
            let next = if flex_on { "none" } else { "polyphonic" };
            let _ = app.run("track.elastic", json!({"tracks": [tr.id.0], "algorithm": next}));
        }
        let mode_label = if flex_on { soundcraft_engine::feature_names::display_label(alg) } else { "Off" };
        egui::ComboBox::from_id_salt(("insp_flex_mode", tr.id.0)).width(116.0).selected_text(mode_label).show_ui(ui, |ui| {
            for opt in ["none", "polyphonic", "rhythmic", "monophonic", "varispeed"] {
                let cur = alg == opt;
                let text = if opt == "none" { "Off" } else { soundcraft_engine::feature_names::display_label(opt) };
                if ui.selectable_label(cur, text).clicked() {
                    let _ = app.run("track.elastic", json!({"tracks": [tr.id.0], "algorithm": opt}));
                }
            }
        });
    });
    // Per-track source BPM matching & reset so one track can be conformed to project tempo.
    let project_bpm = app.engine.session().tempo.tempo_at_tick(0);
    let bpm_id = ui.make_persistent_id(("insp_track_src_bpm", tr.id.0));
    let mut src_bpm = ui.ctx().data_mut(|d| d.get_temp::<f64>(bpm_id).unwrap_or(project_bpm));
    ui.add_space(3.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.label(egui::RichText::new("BPM").small().color(t.text_dim));
        let resp = ui
            .add(egui::DragValue::new(&mut src_bpm).speed(0.5).range(20.0..=300.0).fixed_decimals(1))
            .on_hover_text("Original BPM of this track's audio (click Match to stretch to project tempo)");
        if resp.changed() {
            ui.ctx().data_mut(|d| d.insert_temp(bpm_id, src_bpm));
        }
        if ui.small_button("Match").on_hover_text("Time-stretch this track from its original BPM to match project tempo").clicked() {
            let _ = app.run("track.time_stretch", json!({"tracks": [tr.id.0], "source_bpm": src_bpm}));
        }
        if ui.small_button("100%").on_hover_text("Reset all clips on this track to original speed").clicked() {
            let _ = app.run("track.time_stretch", json!({"tracks": [tr.id.0], "ratio": 1.0}));
        }
    });
}

/// Collapsible Groups section in the Inspector.
fn groups_accordion(app: &mut SoundApp, ui: &mut Ui) {
    let t = Tokens::current();
    let groups: Vec<(u64, char, String, bool, [u8; 3])> =
        app.engine.session().groups.iter().map(|g| (g.id.0, g.letter, g.name.clone(), g.active, g.color)).collect();
    let active_count = groups.iter().filter(|g| g.3).count();
    let summary = if groups.is_empty() { crate::localization::text("None").to_string() } else { format!("{active_count}/{}", groups.len()) };
    if !accordion_header(ui, "inspector_groups_open", "Groups", &summary) {
        return;
    }
    egui::Frame::NONE.fill(t.strip_section).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if groups.is_empty() {
            ui.label(egui::RichText::new(crate::localization::text("No groups")).small().color(t.text_dim));
            return;
        }
        for (id, letter, name, active, color) in groups {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 17.0), Sense::click());
            if active {
                ui.painter().rect_filled(Rect::from_min_size(pos2(r.min.x, r.min.y + 2.0), vec2(14.0, 13.0)), 2.0, rgb(color));
            }
            ui.painter().text(
                pos2(r.min.x + 7.0, r.center().y),
                Align2::CENTER_CENTER,
                letter.to_string(),
                bold(9.5),
                if active { t.text_dark } else { t.text_dim },
            );
            ui.painter().text(pos2(r.min.x + 20.0, r.center().y), Align2::LEFT_CENTER, &name, regular(10.5), t.text);
            if resp.clicked() {
                let _ = app.run("track.group_toggle", json!({"group": id}));
            }
        }
    });
}

/// Dual side-by-side Channel Strips (selected track on the left, routed destination on the right).
fn dual_channel_strips(app: &mut SoundApp, ui: &mut Ui, rect: Rect, left_id: Option<TrackId>, right_id: Option<TrackId>) {
    let t = Tokens::current();
    ui.painter().rect_filled(rect, 0.0, t.strip_bg);
    let mid_x = (rect.min.x + rect.width() * 0.5).floor();
    let left_rect = Rect::from_min_max(rect.min, pos2(mid_x - 0.5, rect.max.y));
    let right_rect = Rect::from_min_max(pos2(mid_x + 0.5, rect.max.y - rect.height()), rect.max);

    if let Some(lid) = left_id {
        draw_channel_strip(app, ui, left_rect, lid, "insp_left");
    } else {
        empty_strip(ui, left_rect, "No Track");
    }

    ui.painter().line_segment([pos2(mid_x, rect.min.y), pos2(mid_x, rect.max.y)], Stroke::new(1.0, t.border));

    if let Some(rid) = right_id {
        draw_channel_strip(app, ui, right_rect, rid, "insp_right");
    } else {
        draw_stereo_out_strip(app, ui, right_rect);
    }
}

/// Placeholder when no track is available for a channel strip.
fn empty_strip(ui: &mut Ui, rect: Rect, label: &str) {
    let t = Tokens::current();
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, crate::localization::text(label), regular(10.5), t.text_dim);
}

/// Fallback Stereo Out strip when the session has no explicit Master track.
fn draw_stereo_out_strip(app: &mut SoundApp, ui: &mut Ui, rect: Rect) {
    let t = Tokens::current();
    let x0 = rect.min.x + 5.0;
    let w = rect.width() - 10.0;
    let mut y = rect.min.y + 6.0;

    let set_r = Rect::from_min_size(pos2(x0, y), vec2(w, 16.0));
    ui.painter().rect(set_r, CornerRadius::same(3), t.slot_bg, Stroke::new(1.0, t.border), StrokeKind::Inside);
    ui.painter().text(set_r.center(), Align2::CENTER_CENTER, crate::localization::text("Setting"), regular(9.5), t.text_dim);
    y += 20.0;

    let eq_r = Rect::from_min_size(pos2(x0, y), vec2(w, 32.0));
    ui.painter().rect(eq_r, CornerRadius::same(3), t.lcd_bg, Stroke::new(1.0, t.lcd_border), StrokeKind::Inside);
    ui.painter().line_segment([pos2(eq_r.min.x + 3.0, eq_r.center().y), pos2(eq_r.max.x - 3.0, eq_r.center().y)], Stroke::new(1.0, t.lcd_divider));
    ui.painter().text(eq_r.center(), Align2::CENTER_CENTER, "EQ", bold(9.0), t.lcd_text_dim);
    y += 38.0;

    let out_r = Rect::from_min_size(pos2(x0, y), vec2(w, 17.0));
    ui.painter().rect(out_r, CornerRadius::same(3), t.button, Stroke::new(1.0, t.button_border), StrokeKind::Inside);
    ui.painter().text(out_r.center(), Align2::CENTER_CENTER, crate::localization::text("Stereo Out"), regular(9.5), t.text);
    y += 26.0;

    let foot_h = 26.0;
    let meter_h = (rect.max.y - foot_h - y - 8.0).max(60.0);
    let m = app.main_meter;
    let mr = Rect::from_min_size(pos2(rect.center().x - 10.0, y), vec2(20.0, meter_h));
    meter(ui, Rect::from_min_size(mr.min, vec2(9.0, mr.height())), m.level[0], m.hold[0], m.clip);
    meter(ui, Rect::from_min_size(pos2(mr.min.x + 11.0, mr.min.y), vec2(9.0, mr.height())), m.level[1], m.hold[1], m.clip);

    let name_r = Rect::from_min_max(pos2(rect.min.x, rect.max.y - foot_h), rect.max);
    ui.painter().rect_filled(name_r, 0.0, t.panel_bg2);
    ui.painter().line_segment([pos2(name_r.min.x, name_r.min.y), pos2(name_r.max.x, name_r.min.y)], Stroke::new(1.0, t.border));
    ui.painter().text(name_r.center(), Align2::CENTER_CENTER, crate::localization::text("Stereo Out"), bold(10.0), t.header_text);
}

/// Draw one Logic-style vertical Channel Strip inside `rect`.
fn draw_channel_strip(app: &mut SoundApp, ui: &mut Ui, rect: Rect, id: TrackId, salt: &str) {
    let Some(track) = app.engine.session().track(id).cloned() else {
        return;
    };
    let x0 = rect.min.x + 5.0;
    let w = (rect.width() - 10.0).max(40.0);
    let mut y = rect.min.y + 6.0;

    ui.push_id((salt, id.0), |ui| {
        y = strip_setting_and_eq(app, ui, &track, x0, w, y);
        y = strip_input_and_fx(app, ui, &track, x0, w, y);
        y = strip_sends_and_io(app, ui, &track, x0, w, y);
        y = strip_automation_and_pan(app, ui, &track, x0, w, y);
        strip_fader_meter_footer(app, ui, &track, rect, y);
    });
}

/// Setting pill + live EQ thumbnail box.
fn strip_setting_and_eq(app: &mut SoundApp, ui: &mut Ui, track: &Track, x0: f32, w: f32, mut y: f32) -> f32 {
    let t = Tokens::current();
    let set_r = Rect::from_min_size(pos2(x0, y), vec2(w, 16.0));
    ui.painter().rect(set_r, CornerRadius::same(3), t.slot_bg, Stroke::new(1.0, t.border), StrokeKind::Inside);
    ui.painter().text(set_r.center(), Align2::CENTER_CENTER, crate::localization::text("Setting"), regular(9.5), t.text_dim);
    y += 19.0;

    let eq_r = Rect::from_min_size(pos2(x0, y), vec2(w, 32.0));
    let eq_resp = ui.interact(eq_r, ui.scope_id().with(("insp_eq", track.id.0)), Sense::click());
    ui.painter().rect(eq_r, CornerRadius::same(3), t.lcd_bg, Stroke::new(1.0, t.lcd_border), StrokeKind::Inside);
    ui.painter().line_segment([pos2(eq_r.min.x + 3.0, eq_r.center().y), pos2(eq_r.max.x - 3.0, eq_r.center().y)], Stroke::new(1.0, t.lcd_divider));

    let eq_slot = track
        .mixer
        .inserts
        .iter()
        .enumerate()
        .find_map(|(i, s)| s.as_ref().filter(|ins| ins.plugin == "eq_7band" || ins.plugin == "eq_1band").map(|ins| (i, ins)));
    if let Some((slot_idx, ins)) = eq_slot {
        let n = 32;
        let freqs: Vec<f32> = (0..n).map(|i| 20.0 * 1000f32.powf(i as f32 / (n - 1) as f32)).collect();
        let params: Vec<(&str, f32)> = ins.params.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        let resp = if ins.plugin == "eq_7band" {
            soundcraft_dsp::eq7_response(&params, &freqs, 48_000.0)
        } else {
            soundcraft_dsp::eq1_response(&params, &freqs, 48_000.0)
        };
        let pts: Vec<egui::Pos2> = resp
            .iter()
            .enumerate()
            .map(|(i, db)| {
                pos2(
                    eq_r.min.x + 3.0 + (eq_r.width() - 6.0) * i as f32 / (n - 1) as f32,
                    eq_r.center().y - db.clamp(-18.0, 18.0) / 18.0 * eq_r.height() * 0.42,
                )
            })
            .collect();
        ui.painter().add(egui::Shape::line(pts, Stroke::new(1.5, t.accent)));
        if eq_resp.on_hover_text(crate::localization::text("Open EQ")).clicked() {
            let key = (track.id, slot_idx);
            if !app.ui.plugin_windows.contains(&key) {
                app.ui.plugin_windows.push(key);
            }
        }
    } else {
        ui.painter().text(eq_r.center(), Align2::CENTER_CENTER, "EQ", bold(9.5), t.lcd_text_dim);
        if eq_resp.on_hover_text(crate::localization::text("Insert 7-Band EQ")).clicked()
            && let Some(empty_slot) = track.mixer.inserts.iter().position(Option::is_none)
        {
            let _ = app.run("mix.insert", json!({"track": track.id.0, "slot": empty_slot, "plugin": "eq_7band"}));
            let key = (track.id, empty_slot);
            if !app.ui.plugin_windows.contains(&key) {
                app.ui.plugin_windows.push(key);
            }
        }
    }
    y += 36.0;
    y
}

/// Input / Instrument slot + compact Audio FX insert slots.
fn strip_input_and_fx(app: &mut SoundApp, ui: &mut Ui, track: &Track, x0: f32, w: f32, mut y: f32) -> f32 {
    let t = Tokens::current();
    let in_r = Rect::from_min_size(pos2(x0, y), vec2(w, 17.0));
    if track.kind == TrackKind::Instrument {
        instrument_slot(app, ui, track, in_r);
    } else if track.kind != TrackKind::Master {
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt(("insp-in", track.id.0)).max_rect(in_r));
        let input = input_name(app, track);
        let resp = selector_box_named(
            &mut c,
            in_r.width(),
            in_r.height(),
            &input,
            t.text,
            SelectorLabels {
                name: &crate::localized_format!("Input for {}", track.name),
                value: &input,
                tooltip: crate::localization::text("Input"),
            },
        );
        route_popup(app, &resp, track.id, true);
    } else {
        ui.painter().rect(in_r, CornerRadius::same(3), t.slot_bg, Stroke::new(1.0, t.border), StrokeKind::Inside);
        ui.painter().text(in_r.center(), Align2::CENTER_CENTER, crate::localization::text("Stereo"), regular(9.5), t.text_dim);
    }
    y += 20.0;

    // Audio FX: show all populated inserts (up to 3) + 1 empty slot to add more.
    let mut shown: Vec<usize> = track.mixer.inserts.iter().enumerate().filter_map(|(i, s)| s.as_ref().map(|_| i)).take(3).collect();
    if let Some(empty) = track.mixer.inserts.iter().position(Option::is_none)
        && shown.len() < 4
    {
        shown.push(empty);
    }
    for slot in shown {
        let sr = Rect::from_min_size(pos2(x0, y), vec2(w, 16.0));
        insert_slot(app, ui, track, slot, sr);
        y += 18.0;
    }
    y += 2.0;
    y
}

/// Sends + Output routing pill.
fn strip_sends_and_io(app: &mut SoundApp, ui: &mut Ui, track: &Track, x0: f32, w: f32, mut y: f32) -> f32 {
    let t = Tokens::current();
    // Sends: show first populated send + 1 empty send slot (max 2 rows).
    let mut sends: Vec<usize> = track.mixer.sends.iter().enumerate().filter_map(|(i, s)| s.as_ref().map(|_| i)).take(1).collect();
    if let Some(empty) = track.mixer.sends.iter().position(Option::is_none) {
        sends.push(empty);
    }
    for slot in sends {
        let sr = Rect::from_min_size(pos2(x0, y), vec2(w, 16.0));
        send_slot(app, ui, track, slot, sr);
        y += 18.0;
    }
    y += 2.0;

    let out_r = Rect::from_min_size(pos2(x0, y), vec2(w, 17.0));
    let mut c = ui.new_child(egui::UiBuilder::new().id_salt(("insp-out", track.id.0)).max_rect(out_r));
    let output = route_name(app, &track.mixer.output);
    let resp = selector_box_named(
        &mut c,
        out_r.width(),
        out_r.height(),
        &output,
        t.text,
        SelectorLabels { name: &crate::localized_format!("Output for {}", track.name), value: &output, tooltip: crate::localization::text("Output") },
    );
    route_popup(app, &resp, track.id, false);
    y += 21.0;
    y
}

/// Logic-style colored Automation Mode pill + centered rotary Pan knob.
fn strip_automation_and_pan(app: &mut SoundApp, ui: &mut Ui, track: &Track, x0: f32, w: f32, mut y: f32) -> f32 {
    let t = Tokens::current();
    let mode = track.mixer.automation_mode;
    let (pill_bg, pill_fg) = match mode {
        AutomationMode::Read => (t.auto_read, t.text_dark),
        AutomationMode::Touch | AutomationMode::TouchLatch => (t.auto_touch, t.text_dark),
        AutomationMode::Latch => (t.auto_latch, Color32::WHITE),
        AutomationMode::Write => (t.auto_write, Color32::WHITE),
        AutomationMode::Trim => (t.accent, Color32::WHITE),
        AutomationMode::Off => (t.slot_bg, t.text_dim),
    };
    let am_r = Rect::from_min_size(pos2(x0, y), vec2(w, 17.0));
    let resp = ui.interact(am_r, ui.scope_id().with(("insp_auto", track.id.0)), Sense::click());
    ui.painter().rect(am_r, CornerRadius::same(3), pill_bg, Stroke::new(1.0, t.border), StrokeKind::Inside);
    let label = crate::localization::text(mode.label());
    ui.painter().text(am_r.center(), Align2::CENTER_CENTER, label, bold(9.5), pill_fg);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, label));
    egui::Popup::menu(&resp).show(|ui| {
        for m in AutomationMode::ALL {
            if ui.selectable_label(m == mode, crate::localization::text(m.label())).clicked() {
                let _ = app.run("mix.automation_mode", json!({"track": track.id.0, "mode": m.label()}));
            }
        }
    });
    y += 22.0;

    // Centered rotary pan knob + compact pan readout.
    if !track.mixer.pan.is_empty() && track.kind != TrackKind::Vca {
        let n = track.mixer.pan.len().min(2);
        let ks = if n == 2 { 24.0 } else { 28.0 };
        for i in 0..n {
            let cx = if n == 2 { x0 + w * (0.26 + 0.48 * i as f32) } else { x0 + w * 0.5 };
            let kr = Rect::from_center_size(pos2(cx, y + ks * 0.5), vec2(ks, ks));
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(kr));
            let mut v = track.mixer.pan.get(i).copied().unwrap_or(0.0);
            let before = v;
            let _ = pan_knob(&mut c, ks, &mut v, "Pan (drag; double-click centres)");
            if (v - before).abs() > f32::EPSILON {
                let _ = app.engine.execute_merged("mix.pan", &json!({"track": track.id.0, "pan": v, "index": i}), &format!("pan:{}:{i}", track.id.0));
            }
            let rw = if n == 2 { (w * 0.46).max(32.0) } else { (w - 20.0).max(36.0) };
            let pr = Rect::from_center_size(pos2(cx, y + ks + 9.0), vec2(rw, 14.0));
            inset(ui.painter(), pr, t.lcd_bg);
            let (_, entered) = editable_readout(
                ui,
                pr,
                ui.scope_id().with(("insp_pan", track.id.0, i)),
                Readout {
                    name: &crate::localized_format!("{} pan", track.name),
                    display: &pan_text(v),
                    edit_initial: &format!("{:.0}", v * 100.0),
                    parse: parse_pan,
                    reset: 0.0,
                },
            );
            if let Some(pv) = entered {
                let _ =
                    app.engine.execute_merged("mix.pan", &json!({"track": track.id.0, "pan": pv, "index": i}), &format!("pan:{}:{i}", track.id.0));
            }
        }
        y += ks + 20.0;
    }
    y
}

/// Volume dB readout, vertical fader + live stereo meter, Mute/Solo row, and bottom track nameplate.
fn strip_fader_meter_footer(app: &mut SoundApp, ui: &mut Ui, track: &Track, rect: Rect, mut y: f32) {
    let t = Tokens::current();
    let x0 = rect.min.x + 5.0;
    let w = (rect.width() - 10.0).max(40.0);
    // Volume dB readout pill.
    let vr = Rect::from_min_size(pos2(x0, y), vec2(w, 15.0));
    inset(ui.painter(), vr, t.lcd_bg);
    let (_, entered) = editable_readout(
        ui,
        vr,
        ui.scope_id().with(("insp_vol", track.id.0)),
        Readout {
            name: &crate::localized_format!("{} volume", track.name),
            display: &db_text(track.mixer.volume_db),
            edit_initial: &format!("{:.1}", track.mixer.volume_db),
            parse: parse_db,
            reset: 0.0,
        },
    );
    if let Some(db) = entered {
        let _ = app.engine.execute_merged("mix.volume", &json!({"track": track.id.0, "db": db}), &format!("fader:{}", track.id.0));
    }
    y += 19.0;

    // Reserve footer height for Mute/Solo + Track Nameplate.
    let foot_h = 48.0;
    let fh = (rect.max.y - foot_h - y - 4.0).max(76.0);
    let fr = Rect::from_min_size(pos2(x0, y), vec2(w * 0.54, fh));
    if let Some(db) = fader(ui, fr, track.mixer.volume_db, ui.scope_id().with(("insp_fader", track.id.0)), &format!("{} level", track.name)) {
        app.gesture = Some(crate::Gesture::Fader { track: track.id, start_db: track.mixer.volume_db });
        let _ = app.engine.execute_merged("mix.volume", &json!({"track": track.id.0, "db": db}), &format!("fader:{}", track.id.0));
    }

    let md = app.meters.get(&track.id).copied().unwrap_or_default();
    let slot = fader_slot(fr);
    let mr = Rect::from_min_max(pos2(fr.max.x + 5.0, slot.min.y - 3.0), pos2(x0 + w - 2.0, slot.max.y + 1.0));
    let strip_fmt = if track.kind == TrackKind::Master { app.engine.session().main_format() } else { track.format };
    let all_chans = strip_fmt.channels().min(soundcraft_mix::MAX_CHANNELS);
    if all_chans > 2 {
        let labels: Vec<String> = (0..all_chans).map(|c| strip_fmt.channel_label(c)).collect();
        let level = md.level.get(..all_chans).unwrap_or_default();
        let hold = md.hold.get(..all_chans).unwrap_or_default();
        multi_meter(ui, mr, level, hold, &labels, md.clip);
    } else if all_chans >= 2 {
        let mw = (mr.width() - 2.0) * 0.5;
        meter(ui, Rect::from_min_size(mr.min, vec2(mw, mr.height())), md.level[0], md.hold[0], md.clip);
        meter(ui, Rect::from_min_size(pos2(mr.min.x + mw + 2.0, mr.min.y), vec2(mw, mr.height())), md.level[1], md.hold[1], md.clip);
    } else {
        meter(ui, mr, md.level[0], md.hold[0], md.clip);
    }

    // Mute (M) and Solo (S) row.
    let btn_y = rect.max.y - foot_h + 2.0;
    if track.kind != TrackKind::Master {
        let bw = (w - 4.0) * 0.5;
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_size(pos2(x0, btn_y), vec2(w, 18.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Min)),
        );
        row.spacing_mut().item_spacing.x = 4.0;
        let mute_lbl = crate::localized_format!("Mute for {}", track.name);
        if text_toggle(&mut row, vec2(bw, 17.0), "M", track.mixer.mute, t.accent, &mute_lbl).clicked() {
            let _ = app.run("mix.mute", json!({"track": track.id.0}));
        }
        let solo_lbl = crate::localized_format!("Solo for {}", track.name);
        if text_toggle(&mut row, vec2(bw, 17.0), "S", track.mixer.solo, t.solo, &solo_lbl).clicked() {
            let _ = app.run("mix.solo", json!({"track": track.id.0}));
        }
    }

    // Bottom Track Nameplate + Color Strip.
    let name_r = Rect::from_min_max(pos2(rect.min.x, rect.max.y - 24.0), rect.max);
    ui.painter().rect_filled(name_r, 0.0, t.panel_bg2);
    ui.painter().rect_filled(Rect::from_min_size(name_r.min, vec2(name_r.width(), 3.0)), 0.0, rgb(track.color));
    ui.painter().with_clip_rect(name_r.shrink2(vec2(4.0, 0.0))).text(
        pos2(name_r.center().x, name_r.center().y + 1.5),
        Align2::CENTER_CENTER,
        &track.name,
        mono(9.5),
        t.header_text,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Services;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn resolves_bus_aux_or_master_for_right_channel_strip() {
        let mut engine = soundcraft_engine::Engine::default();
        engine.execute("track.new", &json!({"name": "Keys", "kind": "audio"})).unwrap();
        engine.execute("track.new", &json!({"name": "Master", "kind": "master"})).unwrap();
        let keys = engine.session().tracks[0].id;
        let master = engine.session().tracks[1].id;
        engine.execute("edit.select", &json!({"tracks": [keys.0], "exact": true})).unwrap();

        let (left, right) = resolve_channel_pair(engine.session());
        assert_eq!(left, Some(keys));
        assert_eq!(right, Some(master));
    }

    #[test]
    fn inspector_mute_and_solo_buttons_dispatch_commands() {
        let mut engine = soundcraft_engine::Engine::default();
        engine.execute("track.new", &json!({"name": "Synth", "kind": "audio"})).unwrap();
        let id = engine.session().tracks[0].id;
        engine.execute("edit.select", &json!({"tracks": [id.0], "exact": true})).unwrap();

        let mut app = SoundApp::new(engine, None, Services::default());
        app.set_system_fonts(false);
        let mut harness = Harness::builder().with_size(vec2(WIDTH, 760.0)).build_ui_state(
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
        harness.get_by_label("Mute for Synth").click();
        harness.run_steps(2);
        assert!(harness.state().engine.session().track(id).unwrap().mixer.mute);
        harness.get_by_label("Solo for Synth").click();
        harness.run_steps(2);
        assert!(harness.state().engine.session().track(id).unwrap().mixer.solo);
    }
}
