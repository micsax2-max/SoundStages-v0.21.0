//! Logic-style Score Editor: Left Inspector (Region / Event / Part Box), Top Score Local Bar
//! (Layout / Edit / Functions / View, Linear / Wrapped / Page modes, Pointer / Pencil tools, Zoom),
//! Bar/Beat Ruler with green playhead, and white score sheet with bundled `LASSUS.TTF` glyphs,
//! automatic beaming, rests, accidentals, and direct note editing.

use super::score_engraver::{
    Accidental, BarLayout, DisplayQuantize, EngraveOpts, EngravedNote, INK, KeySig, LASSUS_BASELINE, NoteDur, SELECT_GREEN, StaffStyle,
    draw_accidental, draw_bar_number, draw_clef, draw_key_signature, draw_measure_rests, draw_notes_and_beams, draw_rest, draw_time_signature,
    key_sig_width, pitch_name, prepare_notes, spell_pitch, step_to_midi,
};
use crate::SoundApp;
use crate::fonts::music;
use crate::theme::{Tokens, bold, mono, regular};
use egui::{Align2, Color32, CornerRadius, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_model::{Clip, ClipContent, ClipId, TrackId};
use soundcraft_time::TICKS_PER_QUARTER;
use std::collections::HashMap;

const INSPECTOR_W: f32 = 218.0;
const TOP_BAR_H: f32 = 28.0;
const RULER_H: f32 = 22.0;
const DESK_BG: Color32 = Color32::from_rgb(178, 178, 172);
const PAPER_BG: Color32 = Color32::from_rgb(250, 249, 244);

const COMMON_METERS: [(u32, u32); 8] = [(4, 4), (3, 4), (2, 4), (6, 8), (5, 4), (7, 8), (12, 8), (2, 2)];

#[derive(Clone, Copy, Debug)]
struct MeterEditor {
    bar_num: i64,
    at_samples: i64,
    num: u32,
    den: u32,
}

#[derive(Clone, Copy, Debug)]
struct KeyEditor {
    bar_num: i64,
    at_samples: i64,
    key: KeySig,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum ViewMode {
    #[default]
    Linear,
    Wrapped,
    Page,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum PartBoxTab {
    #[default]
    Notes,
    Rests,
    Clefs,
    Dynamics,
    Articulations,
}

#[derive(Clone, Debug)]
struct ScoreDrag {
    note_index: usize,
    orig_pitch: u8,
    cur_pitch: u8,
}

#[derive(Clone, Debug)]
struct ScoreState {
    style: StaffStyle,
    style_auto_for: Option<ClipId>,
    view_mode: ViewMode,
    quantize: DisplayQuantize,
    interpretation: bool,
    syncopation: bool,
    no_overlap: bool,
    max_dots: u8,
    key: KeySig,
    part_tab: PartBoxTab,
    insert_dur: NoteDur,
    pencil_tool: bool,
    px_per_tick: f32,
    show_bar_numbers: bool,
    maximized: bool,
    region_open: bool,
    event_open: bool,
    part_open: bool,
    drag: Option<ScoreDrag>,
    markings: HashMap<usize, (&'static str, &'static str)>,
    meter_editor: Option<MeterEditor>,
    key_editor: Option<KeyEditor>,
    /// Last right-clicked bar `(bar_num, at_samples, cur_num, cur_den, cur_key)` for the context menu.
    ctx_bar: Option<(i64, i64, u32, u32, KeySig)>,
}

impl Default for ScoreState {
    fn default() -> Self {
        Self {
            style: StaffStyle::Grand,
            style_auto_for: None,
            view_mode: ViewMode::Linear,
            quantize: DisplayQuantize::Q16,
            interpretation: true,
            syncopation: false,
            no_overlap: true,
            max_dots: 1,
            key: KeySig(0),
            part_tab: PartBoxTab::Notes,
            insert_dur: NoteDur::default(),
            pencil_tool: false,
            px_per_tick: 0.10,
            show_bar_numbers: true,
            maximized: false,
            region_open: true,
            event_open: true,
            part_open: true,
            drag: None,
            markings: HashMap::new(),
            meter_editor: None,
            key_editor: None,
            ctx_bar: None,
        }
    }
}

/// Diatonic step of a MIDI pitch (C4 = 0) and whether it needs a sharp (C major spelling).
#[cfg(test)]
fn diatonic(pitch: u8) -> (i32, bool) {
    let (step, alt) = spell_pitch(pitch, KeySig(0));
    (step, alt > 0)
}

/// Interactive Logic-style Score Editor window.
pub fn show(app: &mut SoundApp, ctx: &egui::Context) {
    let mut open = app.ui.show_score;
    if !open {
        return;
    }
    crate::midi_editor::tick_audition(app, ctx);
    let state_id = egui::Id::unique("soundstages_score_editor_state");
    let mut st = ctx.data_mut(|d| d.get_temp::<ScoreState>(state_id).unwrap_or_default());

    let title = {
        let target = crate::midi_editor::target_clip(app);
        let s = app.engine.session();
        match target.and_then(|cid| s.find_clip(cid).map(|(tid, c)| (s.track(tid).map_or("", |t| t.name.as_str()), c.name.as_str()))) {
            Some((tr, cl)) => format!("{} — {tr} ({cl})", crate::localization::text("Score Editor")),
            None => crate::localization::text("Score Editor").to_string(),
        }
    };

    let mut win = egui::Window::new(title)
        .id(egui::Id::unique("Score Editor"))
        .open(&mut open)
        .resizable(true)
        .default_size(vec2(1100.0, 620.0))
        .min_size(vec2(640.0, 340.0))
        .max_size(ctx.content_rect().size())
        .frame(egui::Frame::window(&ctx.global_style()).inner_margin(0.0));
    if st.maximized {
        let screen = ctx.content_rect().shrink(8.0);
        win = win.fixed_pos(screen.min).fixed_size(screen.size());
    }
    win.show(ctx, |ui| {
        let target = crate::midi_editor::target_clip(app);
        let clip_info: Option<(TrackId, Clip)> = target.and_then(|cid| app.engine.session().find_clip(cid).map(|(t, c)| (t, c.clone())));

        // Auto-choose an appropriate clef the first time a clip is opened in the Score Editor.
        if let Some((_, clip)) = &clip_info
            && st.style_auto_for != Some(clip.id)
            && let ClipContent::Midi { sequence } = &clip.content
        {
            st.style_auto_for = Some(clip.id);
            if !sequence.notes.is_empty() {
                let lo = sequence.notes.iter().map(|n| n.pitch).min().unwrap_or(60);
                let hi = sequence.notes.iter().map(|n| n.pitch).max().unwrap_or(60);
                st.style = if hi < 60 {
                    StaffStyle::Bass
                } else if lo >= 57 {
                    StaffStyle::Treble
                } else {
                    StaffStyle::Grand
                };
            }
        }

        let avail = ui.available_size().max(vec2(640.0, 340.0));
        let (full, _) = ui.allocate_exact_size(avail, Sense::hover());
        let top_r = Rect::from_min_size(full.min, vec2(full.width(), TOP_BAR_H));
        let body_r = Rect::from_min_max(pos2(full.min.x, top_r.max.y), full.max);
        let insp_r = Rect::from_min_size(body_r.min, vec2(INSPECTOR_W.min(body_r.width() * 0.35), body_r.height()));
        let canvas_r = Rect::from_min_max(pos2(insp_r.max.x, body_r.min.y), body_r.max);

        draw_top_bar(app, ui, top_r, &mut st, clip_info.as_ref());
        draw_inspector(app, ui, insp_r, &mut st, clip_info.as_ref());
        draw_score_canvas(app, ui, canvas_r, &mut st, clip_info.as_ref());

        // Keyboard shortcuts for selected notes in the Score Editor (arrows + delete).
        if let Some((tid, clip)) = &clip_info {
            handle_score_keys(app, ui, &st, *tid, clip);
        }
    });

    draw_meter_editor_popup(app, ctx, &mut st);
    draw_key_editor_popup(app, ctx, &mut st);
    ctx.data_mut(|d| d.insert_temp(state_id, st));
    app.ui.show_score = open;
}

/// Handle Up/Down (semitone / octave pitch move), Left/Right (grid nudge), and Delete for selected notes.
fn handle_score_keys(app: &mut SoundApp, ui: &Ui, st: &ScoreState, track: TrackId, clip: &Clip) {
    if app.midi.selected.is_empty() || crate::framework::widget_has_keyboard(ui.ctx()) {
        return;
    }
    let ClipContent::Midi { sequence } = &clip.content else { return };
    let (up, down, left, right, shift, del) = ui.ctx().input(|i| {
        let plain = !i.modifiers.command && !i.modifiers.ctrl && !i.modifiers.alt;
        (
            plain && i.key_pressed(egui::Key::ArrowUp),
            plain && i.key_pressed(egui::Key::ArrowDown),
            plain && !i.modifiers.shift && i.key_pressed(egui::Key::ArrowLeft),
            plain && !i.modifiers.shift && i.key_pressed(egui::Key::ArrowRight),
            i.modifiers.shift,
            i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
        )
    });
    if del {
        let _ = app.run("midi.note_delete", json!({"clip": clip.id.0, "indices": app.midi.selected}));
        app.midi.selected.clear();
        return;
    }
    let semi = if up {
        1
    } else if down {
        -1
    } else {
        0
    } * if shift { 12 } else { 1 };
    let step_ticks = if st.quantize == DisplayQuantize::Off { TICKS_PER_QUARTER / 4 } else { st.quantize.ticks().max(1) };
    let ticks = if right {
        step_ticks
    } else if left {
        -step_ticks
    } else {
        0
    };
    if semi != 0 || ticks != 0 {
        let preview = if semi != 0 {
            app.midi.selected.first().and_then(|&i| sequence.notes.get(i)).map(|n| ((i32::from(n.pitch) + semi).clamp(0, 127) as u8, n.velocity))
        } else {
            None
        };
        let moved = app.run("midi.notes_move", json!({"clip": clip.id.0, "indices": app.midi.selected, "ticks": ticks, "semitones": semi}));
        app.midi.selected = moved.ok().and_then(|v| serde_json::from_value(v["indices"].clone()).ok()).unwrap_or_default();
        if let Some((pitch, vel)) = preview {
            crate::midi_editor::audition_note(app, track, pitch, vel);
        }
    }
}

/// Floating Key Signature popup opened by double-clicking any key signature or choosing Key Change…
fn draw_key_editor_popup(app: &mut SoundApp, ctx: &egui::Context, st: &mut ScoreState) {
    let Some(mut ed) = st.key_editor else { return };
    let mut keep = true;
    let mut apply = false;
    let mut cancel = false;
    egui::Window::new(format!("Key Signature — Bar {}", ed.bar_num))
        .id(egui::Id::unique("score_key_editor_popup"))
        .collapsible(false)
        .resizable(false)
        .open(&mut keep)
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                for k in KeySig::ALL {
                    if ui.selectable_label(ed.key == k, k.label()).clicked() {
                        ed.key = k;
                        apply = true;
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Apply").clicked() {
                    apply = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });
    if apply {
        let _ = app.run("event.add_key_change", json!({"key": ed.key.canonical(), "at": ed.at_samples}));
        if ed.at_samples == 0 {
            st.key = ed.key;
        }
        st.key_editor = None;
    } else if keep && !cancel {
        st.key_editor = Some(ed);
    } else {
        st.key_editor = None;
    }
}

/// Floating Time Signature popup opened by double-clicking any time signature or choosing Custom…
fn draw_meter_editor_popup(app: &mut SoundApp, ctx: &egui::Context, st: &mut ScoreState) {
    let Some(mut ed) = st.meter_editor else { return };
    let mut keep = true;
    let mut apply = false;
    let mut cancel = false;
    egui::Window::new(format!("Time Signature — Bar {}", ed.bar_num))
        .id(egui::Id::unique("score_meter_editor_popup"))
        .collapsible(false)
        .resizable(false)
        .open(&mut keep)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Beats:");
                ui.add(egui::DragValue::new(&mut ed.num).range(1..=32).speed(0.1));
                ui.label("/");
                egui::ComboBox::from_id_salt("score_meter_den").width(52.0).selected_text(ed.den.to_string()).show_ui(ui, |ui| {
                    for d in [2u32, 4, 8, 16] {
                        ui.selectable_value(&mut ed.den, d, d.to_string());
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for (n, d) in COMMON_METERS {
                    if ui.small_button(format!("{n}/{d}")).clicked() {
                        ed.num = n;
                        ed.den = d;
                        apply = true;
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Apply").clicked() {
                    apply = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });
    if apply {
        let _ = app.run("event.meter", json!({"numerator": ed.num, "denominator": ed.den, "at": ed.at_samples}));
        st.meter_editor = None;
    } else if keep && !cancel {
        st.meter_editor = Some(ed);
    } else {
        st.meter_editor = None;
    }
}

/// Top Logic-style local toolbar: menus, Linear/Wrapped/Page modes, Pointer/Pencil tools, Zoom.
fn draw_top_bar(app: &mut SoundApp, ui: &mut Ui, bar: Rect, st: &mut ScoreState, clip_info: Option<&(TrackId, Clip)>) {
    let t = Tokens::current();
    ui.painter().rect_filled(bar, 0.0, t.panel_bg2);
    ui.painter().line_segment([pos2(bar.min.x, bar.max.y - 0.5), pos2(bar.max.x, bar.max.y - 0.5)], Stroke::new(1.0, t.border));

    let mut child =
        ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(8.0, 3.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    child.spacing_mut().item_spacing.x = 5.0;

    // Menus: Layout, Edit, Functions, View.
    menu_pill(&mut child, "Layout", |ui| {
        for style in StaffStyle::ALL {
            if ui.selectable_label(st.style == style, style.label()).clicked() {
                st.style = style;
                ui.close();
            }
        }
        ui.separator();
        if ui.button("Export Score SVG…").clicked() {
            let _ = app.dialogs.open_for_command(&app.engine, "file.print_score");
            ui.close();
        }
        if ui.button("Export MusicXML…").clicked() {
            let _ = app.dialogs.open_for_command(&app.engine, "file.export_sibelius");
            ui.close();
        }
    });
    menu_pill(&mut child, "Edit", |ui| {
        if ui.button("Undo").clicked() {
            let _ = app.run("edit.undo", json!({}));
            ui.close();
        }
        if ui.button("Redo").clicked() {
            let _ = app.run("edit.redo", json!({}));
            ui.close();
        }
        ui.separator();
        if let Some((_, clip)) = clip_info
            && let ClipContent::Midi { sequence } = &clip.content
        {
            if ui.button("Select All Notes").clicked() {
                app.midi.selected = (0..sequence.notes.len()).collect();
                ui.close();
            }
            if ui.button("Delete Selected Notes").clicked() && !app.midi.selected.is_empty() {
                let _ = app.run("midi.note_delete", json!({"clip": clip.id.0, "indices": app.midi.selected}));
                app.midi.selected.clear();
                ui.close();
            }
        }
    });
    menu_pill(&mut child, "Functions", |ui| {
        if let Some((_, clip)) = clip_info {
            if ui.button("Quantize Notes to Display Grid").clicked() && st.quantize != DisplayQuantize::Off {
                let _ = app.run("event.quantize", json!({"clips": [clip.id.0], "grid": st.quantize.ticks()}));
                ui.close();
            }
            if ui.button("Transpose +1 Octave").clicked() {
                let _ = app.run("event.transpose", json!({"clips": [clip.id.0], "semitones": 12}));
                ui.close();
            }
            ui.separator();
            if ui.button("AI Composer…").clicked() {
                app.ui.show_composer = true;
                ui.close();
            }
            if ui.button("AI Conductor…").clicked() {
                app.ui.show_conductor = true;
                ui.close();
            }
            if ui.button("Transpose -1 Octave").clicked() {
                let _ = app.run("event.transpose", json!({"clips": [clip.id.0], "semitones": -12}));
                ui.close();
            }
        }
    });
    menu_pill(&mut child, "View", |ui| {
        if ui.selectable_label(st.show_bar_numbers, "Bar Numbers").clicked() {
            st.show_bar_numbers = !st.show_bar_numbers;
            ui.close();
        }
    });

    child.add_space(6.0);
    // View mode segmented buttons (Linear / Wrapped / Page).
    let purple = Color32::from_rgb(138, 86, 206);
    for (mode, lbl, tip) in [
        (ViewMode::Linear, "Linear", "Linear single-system scrolling view"),
        (ViewMode::Wrapped, "Wrapped", "Wrapped multi-line score view"),
        (ViewMode::Page, "Page", "Page sheet preview"),
    ] {
        let active = st.view_mode == mode;
        if seg_btn(&mut child, lbl, active, purple, tip).clicked() {
            st.view_mode = mode;
        }
    }

    child.add_space(6.0);
    // Pointer vs Pencil tool buttons.
    if seg_btn(&mut child, "Select", !st.pencil_tool, t.accent, "Pointer Tool — click notes to select, drag vertically to change pitch").clicked() {
        st.pencil_tool = false;
    }
    if seg_btn(&mut child, "Pencil", st.pencil_tool, t.accent, "Pencil Tool — click on the staff to insert notes").clicked() {
        st.pencil_tool = true;
    }

    // Right-aligned Full-Size toggle + Zoom slider.
    child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let lbl = if st.maximized { "Restore" } else { "Full Size" };
        if seg_btn(ui, lbl, st.maximized, t.accent, "Expand or restore the Score Editor window").clicked() {
            st.maximized = !st.maximized;
        }
        ui.add(egui::Slider::new(&mut st.px_per_tick, 0.04..=0.22).show_value(false).custom_formatter(|v, _| format!("{:.0}%", v * 1000.0)));
        ui.label(egui::RichText::new("Zoom").small().color(t.text_dim));
    });
}

fn menu_pill(ui: &mut Ui, label: &str, body: impl FnOnce(&mut Ui)) {
    let t = Tokens::current();
    let w = ui.painter().layout_no_wrap(label.to_string(), regular(11.0), t.text).size().x + 18.0;
    let (r, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::click());
    let fill = if resp.hovered() { t.button_hi } else { t.button };
    ui.painter().rect(r, CornerRadius::same(3), fill, Stroke::new(1.0, t.button_border), StrokeKind::Inside);
    ui.painter().text(pos2(r.min.x + 6.0, r.center().y), Align2::LEFT_CENTER, label, regular(11.0), t.text);
    crate::icons::draw(ui.painter(), Rect::from_center_size(pos2(r.max.x - 7.0, r.center().y), vec2(7.0, 7.0)), "triangle_down", t.text_dim);
    egui::Popup::menu(&resp).show(body);
}

fn seg_btn(ui: &mut Ui, label: &str, active: bool, active_fill: Color32, tip: &str) -> egui::Response {
    let t = Tokens::current();
    let w = ui.painter().layout_no_wrap(label.to_string(), regular(10.5), t.text).size().x + 14.0;
    let (r, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::click());
    let fill = if active {
        active_fill
    } else if resp.hovered() {
        t.button_hi
    } else {
        t.button
    };
    ui.painter().rect(r, CornerRadius::same(3), fill, Stroke::new(1.0, t.button_border), StrokeKind::Inside);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, label, regular(10.5), if active { Color32::WHITE } else { t.text });
    resp.on_hover_text(tip)
}

/// Left Score Inspector: Filter header + Region / Event / Part Box collapsible accordions.
fn draw_inspector(app: &mut SoundApp, ui: &mut Ui, rect: Rect, st: &mut ScoreState, clip_info: Option<&(TrackId, Clip)>) {
    let t = Tokens::current();
    ui.painter().rect_filled(rect, 0.0, t.panel_bg);
    ui.painter().line_segment([pos2(rect.max.x - 0.5, rect.min.y), pos2(rect.max.x - 0.5, rect.max.y)], Stroke::new(1.0, t.border));

    let inner = rect.with_max_x(rect.max.x - 1.0);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
    egui::ScrollArea::vertical().id_salt("score_insp_scroll").show(&mut child, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        // Filter header bar.
        let (fr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        ui.painter().rect_filled(fr, 0.0, t.panel_bg2);
        let filter_txt = clip_info
            .and_then(|(tid, _)| app.engine.session().track(*tid).map(|tr| format!("Filter: {}", tr.name)))
            .unwrap_or_else(|| "Filter: All Instruments".to_string());
        ui.painter().text(pos2(fr.min.x + 8.0, fr.center().y), Align2::LEFT_CENTER, filter_txt, bold(11.0), t.header_text);
        ui.painter().line_segment([pos2(fr.min.x, fr.max.y - 0.5), pos2(fr.max.x, fr.max.y - 0.5)], Stroke::new(1.0, t.border));

        // 1. Region accordion.
        let reg_sum = clip_info.map_or("No Region", |(_, c)| c.name.as_str());
        if accordion_bar(ui, "Region:", reg_sum, &mut st.region_open) {
            region_section(app, ui, st, clip_info);
        }

        // 2. Event accordion.
        let sel_count = app.midi.selected.len();
        let ev_sum = match sel_count {
            0 => "No Note selected".to_string(),
            1 => "1 Note selected".to_string(),
            n => format!("{n} Notes selected"),
        };
        if accordion_bar(ui, "Event:", &ev_sum, &mut st.event_open) {
            event_section(app, ui, st, clip_info);
        }

        // 3. Part Box accordion.
        if accordion_bar(ui, "Part Box:", "Customized", &mut st.part_open) {
            part_box_section(app, ui, st);
        }
    });
}

fn accordion_bar(ui: &mut Ui, title: &str, summary: &str, open: &mut bool) -> bool {
    let t = Tokens::current();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    ui.painter().rect_filled(r, 0.0, if resp.hovered() { t.button } else { t.panel_bg2 });
    ui.painter().line_segment([pos2(r.min.x, r.max.y - 0.5), pos2(r.max.x, r.max.y - 0.5)], Stroke::new(1.0, t.border));
    let cx = r.min.x + 11.0;
    let cy = r.center().y;
    let tri = if *open {
        vec![pos2(cx - 3.5, cy - 2.0), pos2(cx + 3.5, cy - 2.0), pos2(cx, cy + 3.0)]
    } else {
        vec![pos2(cx - 2.0, cy - 3.5), pos2(cx + 3.0, cy), pos2(cx - 2.0, cy + 3.5)]
    };
    ui.painter().add(Shape::convex_polygon(tri, t.text_dim, Stroke::NONE));
    ui.painter().text(pos2(r.min.x + 20.0, cy), Align2::LEFT_CENTER, title, bold(10.5), t.header_text);
    ui.painter().with_clip_rect(r.shrink2(vec2(6.0, 0.0))).text(pos2(r.max.x - 6.0, cy), Align2::RIGHT_CENTER, summary, regular(10.0), t.text_dim);
    if resp.clicked() {
        *open = !*open;
    }
    *open
}

fn region_section(app: &mut SoundApp, ui: &mut Ui, st: &mut ScoreState, clip_info: Option<&(TrackId, Clip)>) {
    let t = Tokens::current();
    egui::Frame::NONE.fill(t.strip_section).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        egui::Grid::new("score_region_grid").num_columns(2).spacing(vec2(8.0, 4.0)).show(ui, |ui| {
            ui.label(egui::RichText::new("Style:").small().color(t.text_dim));
            egui::ComboBox::from_id_salt("score_style_cb").width(114.0).selected_text(st.style.label()).show_ui(ui, |ui| {
                for style in StaffStyle::ALL {
                    ui.selectable_value(&mut st.style, style, style.label());
                }
            });
            ui.end_row();

            ui.label(egui::RichText::new("Quantize:").small().color(t.text_dim));
            egui::ComboBox::from_id_salt("score_quant_cb").width(114.0).selected_text(st.quantize.label()).show_ui(ui, |ui| {
                for q in DisplayQuantize::ALL {
                    ui.selectable_value(&mut st.quantize, q, q.label());
                }
            });
            ui.end_row();

            ui.label(egui::RichText::new("Key:").small().color(t.text_dim));
            let prev_key = st.key;
            egui::ComboBox::from_id_salt("score_key_cb").width(114.0).selected_text(st.key.label()).show_ui(ui, |ui| {
                for k in KeySig::ALL {
                    ui.selectable_value(&mut st.key, k, k.label());
                }
            });
            if st.key != prev_key {
                let at = clip_info.map_or(0, |(_, c)| c.start);
                let _ = app.run("event.add_key_change", json!({"key": st.key.canonical(), "at": at}));
            }
            ui.end_row();

            ui.label(egui::RichText::new("Interpretation:").small().color(t.text_dim));
            ui.checkbox(&mut st.interpretation, "");
            ui.end_row();

            ui.label(egui::RichText::new("Syncopation:").small().color(t.text_dim));
            ui.checkbox(&mut st.syncopation, "");
            ui.end_row();

            ui.label(egui::RichText::new("No Overlap:").small().color(t.text_dim));
            ui.checkbox(&mut st.no_overlap, "");
            ui.end_row();

            ui.label(egui::RichText::new("Max. Dots:").small().color(t.text_dim));
            let mut dots = st.max_dots;
            ui.add(egui::DragValue::new(&mut dots).range(0..=2).speed(0.1));
            st.max_dots = dots;
            ui.end_row();
        });
    });
}

fn event_section(app: &mut SoundApp, ui: &mut Ui, st: &ScoreState, clip_info: Option<&(TrackId, Clip)>) {
    let t = Tokens::current();
    egui::Frame::NONE.fill(t.strip_section).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let Some((tid, clip)) = clip_info else {
            ui.label(egui::RichText::new("Select a MIDI clip").small().color(t.text_dim));
            return;
        };
        let ClipContent::Midi { sequence } = &clip.content else { return };
        let Some(&idx) = app.midi.selected.first() else {
            ui.label(egui::RichText::new("Click a note on the score to inspect").small().color(t.text_dim));
            return;
        };
        let Some(note) = sequence.notes.get(idx) else { return };
        egui::Grid::new("score_event_grid").num_columns(2).spacing(vec2(8.0, 4.0)).show(ui, |ui| {
            ui.label(egui::RichText::new("MIDI Channel:").small().color(t.text_dim));
            ui.label(egui::RichText::new(format!("{}", note.channel + 1)).font(mono(10.5)).color(t.text));
            ui.end_row();

            ui.label(egui::RichText::new("Pitch:").small().color(t.text_dim));
            let mut pitch = i32::from(note.pitch);
            let resp = ui.add(
                egui::DragValue::new(&mut pitch)
                    .range(0..=127)
                    .speed(0.25)
                    .custom_formatter(|v, _| pitch_name(v.round().clamp(0.0, 127.0) as u8, st.key)),
            );
            if resp.changed() {
                let _ = app.engine.execute_merged("midi.note_edit", &json!({"clip": clip.id.0, "index": idx, "pitch": pitch}), "sc_pitch");
                crate::midi_editor::audition_note(app, *tid, pitch.clamp(0, 127) as u8, note.velocity);
            }
            if resp.drag_stopped() || resp.lost_focus() {
                app.engine.end_merge();
            }
            ui.end_row();

            ui.label(egui::RichText::new("Velocity:").small().color(t.text_dim));
            let mut vel = i32::from(note.velocity);
            let vresp = ui.add(egui::DragValue::new(&mut vel).range(1..=127).speed(0.5));
            if vresp.changed() {
                let _ = app.engine.execute_merged("midi.note_edit", &json!({"clip": clip.id.0, "index": idx, "velocity": vel}), "sc_vel");
            }
            if vresp.drag_stopped() || vresp.lost_focus() {
                app.engine.end_merge();
            }
            ui.end_row();

            ui.label(egui::RichText::new("Length:").small().color(t.text_dim));
            let beats = note.length / TICKS_PER_QUARTER;
            let rem = note.length % TICKS_PER_QUARTER;
            ui.label(egui::RichText::new(format!("0  {beats}  {:03}", rem)).font(mono(10.5)).color(t.text));
            ui.end_row();
        });
    });
}

fn part_box_section(app: &mut SoundApp, ui: &mut Ui, st: &mut ScoreState) {
    let t = Tokens::current();
    egui::Frame::NONE.fill(t.strip_section).inner_margin(egui::Margin::symmetric(6, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        // Category icon row (Notes, Rests, Clefs, Dynamics, Articulations).
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for (tab, glyph, use_music, tip) in [
                (PartBoxTab::Notes, "\u{0141}", true, "Notes (Insert Duration)"),
                (PartBoxTab::Rests, "Rest", false, "Rests"),
                (PartBoxTab::Clefs, "\u{00D0}", true, "Clefs & Staff Styles"),
                (PartBoxTab::Dynamics, "fp", false, "Dynamics"),
                (PartBoxTab::Articulations, "> .", false, "Articulations"),
            ] {
                let active = st.part_tab == tab;
                let (r, resp) = ui.allocate_exact_size(vec2(38.0, 22.0), Sense::click());
                let fill = if active {
                    t.accent
                } else if resp.hovered() {
                    t.button_hi
                } else {
                    t.button
                };
                ui.painter().rect(r, CornerRadius::same(2), fill, Stroke::new(1.0, t.button_border), StrokeKind::Inside);
                let fg = if active { Color32::WHITE } else { t.text };
                if use_music {
                    let sz = 44.0;
                    let y_off = if tab == PartBoxTab::Clefs { 0.37 * sz } else { 0.48 * sz };
                    ui.painter().with_clip_rect(r).text(pos2(r.center().x - 4.0, r.center().y - y_off), Align2::LEFT_TOP, glyph, music(sz), fg);
                } else {
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, glyph, bold(10.0), fg);
                }
                if resp.on_hover_text(tip).clicked() {
                    st.part_tab = tab;
                }
            }
        });
        ui.add_space(6.0);
        match st.part_tab {
            PartBoxTab::Notes => {
                // Row 1: Plain notes; Row 2: Dotted notes; Row 3: Triplet notes.
                for (row_idx, (dotted, triplet, tag)) in [(false, false, ""), (true, false, "."), (false, true, "3")].into_iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        let items: [(u8, &str, &str); 6] = [
                            (1, "\u{0161}", "Whole"),
                            (2, "\u{0160}", "Half"),
                            (4, "\u{0141}", "Quarter"),
                            (8, "\u{00DD}", "Eighth"),
                            (16, "1/16", "Sixteenth"),
                            (32, "1/32", "Thirty-Second"),
                        ];
                        for (base, glyph, name) in items {
                            let dur = NoteDur { base, dotted, triplet };
                            let sel = st.insert_dur == dur;
                            let (r, resp) = ui.allocate_exact_size(vec2(31.0, 28.0), Sense::click());
                            let fill = if sel {
                                t.accent
                            } else if resp.hovered() {
                                t.button_hi
                            } else {
                                t.panel_bg
                            };
                            ui.painter().rect(r, CornerRadius::same(2), fill, Stroke::new(1.0, t.border), StrokeKind::Inside);
                            let fg = if sel { Color32::WHITE } else { t.text };
                            if base <= 8 {
                                let sz = 54.0;
                                let y_off = if base == 1 { LASSUS_BASELINE * sz } else { 0.47 * sz };
                                let x_off = if base == 1 { 5.0 } else { 4.0 };
                                ui.painter().with_clip_rect(r).text(
                                    pos2(r.center().x - x_off - if tag.is_empty() { 0.0 } else { 2.0 }, r.center().y - y_off),
                                    Align2::LEFT_TOP,
                                    glyph,
                                    music(sz),
                                    fg,
                                );
                            } else {
                                ui.painter().text(pos2(r.center().x, r.center().y), Align2::CENTER_CENTER, glyph, bold(9.5), fg);
                            }
                            if !tag.is_empty() {
                                ui.painter().text(pos2(r.max.x - 4.0, r.min.y + 7.0), Align2::RIGHT_CENTER, tag, bold(9.5), fg);
                            }
                            let _ = row_idx;
                            if resp
                                .on_hover_text(format!(
                                    "{name} note{}{}",
                                    if dotted { " (dotted)" } else { "" },
                                    if triplet { " (triplet)" } else { "" }
                                ))
                                .clicked()
                            {
                                st.insert_dur = dur;
                                st.pencil_tool = true;
                            }
                        }
                    });
                    ui.add_space(3.0);
                }
            }
            PartBoxTab::Rests => {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (base, name) in [(1, "Whole Rest"), (2, "Half Rest"), (4, "Quarter Rest"), (8, "Eighth Rest"), (16, "16th Rest")] {
                        let (r, resp) = ui.allocate_exact_size(vec2(37.0, 32.0), Sense::click());
                        ui.painter().rect(r, CornerRadius::same(2), t.panel_bg, Stroke::new(1.0, t.border), StrokeKind::Inside);
                        draw_rest(ui.painter(), NoteDur { base, dotted: false, triplet: false }, r.center().x, r.center().y, t.text);
                        resp.on_hover_text(format!("{name} (auto-filled in empty beats)"));
                    }
                });
            }
            PartBoxTab::Clefs => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    for style in StaffStyle::ALL {
                        let sel = st.style == style;
                        if seg_btn(ui, style.label(), sel, t.accent, "Switch staff clef style").clicked() {
                            st.style = style;
                        }
                    }
                });
            }
            PartBoxTab::Dynamics => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    for d in ["pp", "p", "mp", "mf", "f", "ff", "sfz", "Clear"] {
                        if seg_btn(ui, d, false, t.accent, "Apply dynamic marking to selected notes").clicked() {
                            let val = if d == "Clear" { "" } else { d };
                            for &idx in &app.midi.selected {
                                st.markings.entry(idx).or_insert(("", "")).0 = val;
                            }
                        }
                    }
                });
            }
            PartBoxTab::Articulations => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    for (sym, tip) in [(".", "Staccato"), (">", "Accent"), ("-", "Tenuto"), ("^", "Marcato"), ("Clear", "Clear articulation")] {
                        if seg_btn(ui, sym, false, t.accent, tip).clicked() {
                            let val = if sym == "Clear" { "" } else { sym };
                            for &idx in &app.midi.selected {
                                st.markings.entry(idx).or_insert(("", "")).1 = val;
                            }
                        }
                    }
                });
            }
        }
    });
}

/// Main Score Canvas: dark ruler + warm gray desk + rounded white sheet + notation + interaction.
fn draw_score_canvas(app: &mut SoundApp, ui: &mut Ui, rect: Rect, st: &mut ScoreState, clip_info: Option<&(TrackId, Clip)>) {
    let t = Tokens::current();
    let ruler_r = Rect::from_min_size(rect.min, vec2(rect.width(), RULER_H));
    let desk_r = Rect::from_min_max(pos2(rect.min.x, ruler_r.max.y), rect.max);

    ui.painter().rect_filled(ruler_r, 0.0, Color32::from_rgb(44, 45, 48));
    ui.painter().rect_filled(desk_r, 0.0, DESK_BG);
    ui.painter().line_segment([pos2(ruler_r.min.x, ruler_r.max.y - 0.5), pos2(ruler_r.max.x, ruler_r.max.y - 0.5)], Stroke::new(1.0, t.border));

    let Some((tid, clip)) = clip_info else {
        ui.painter().text(
            desk_r.center(),
            Align2::CENTER_CENTER,
            crate::localization::text("Select a MIDI clip or MIDI track to view its score."),
            regular(13.0),
            Color32::from_rgb(70, 70, 72),
        );
        return;
    };
    let ClipContent::Midi { sequence } = &clip.content else { return };

    let s = app.engine.session_arc();
    let base_tick = s.tempo.samples_to_ticks(clip.start, s.sample_rate);
    let end_tick = s.tempo.samples_to_ticks(clip.end(), s.sample_rate);
    let meter0 = s.tempo.meter_at_tick(base_tick);
    let tpb0 = meter0.ticks_per_bar().max(TICKS_PER_QUARTER);
    let min_ticks = (end_tick - base_tick).max(tpb0 * 4);

    // Resolve session key signature changes in tick order.
    let key_changes: Vec<(i64, KeySig)> =
        s.key_signatures.iter().map(|(at, name)| (s.tempo.samples_to_ticks(*at, s.sample_rate), KeySig::parse(name))).collect();
    let opening_key = key_changes.iter().rev().find(|(t, _)| *t <= base_tick).map_or(st.key, |(_, k)| *k);
    st.key = opening_key;

    // Dynamic clef + key-sig + time-sig margin so symbols always have clean breathing room.
    let key_w = key_sig_width(opening_key);
    let clef_margin_w = (26.0 + 30.0 + key_w + 18.0 + 28.0).max(106.0);

    // Sheet geometry with variable-meter/key bar layout and barline padding.
    let sheet_h: f32 = if st.style == StaffStyle::Grand { 210.0 } else { 140.0 };
    let probe_layout = BarLayout::build(&s.tempo, &key_changes, opening_key, base_tick, min_ticks, 0.0, st.px_per_tick);
    let content_w = (probe_layout.total_right() + 24.0).max(desk_r.width() - clef_margin_w - 28.0);
    let full_w = clef_margin_w + content_w + 24.0;
    let total_h = (sheet_h + 60.0).max(desk_r.height() - 4.0);

    // Draw horizontal scrollable area containing both the ruler and the score sheet so they stay locked in X!
    let mut area_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
    egui::ScrollArea::both().id_salt("score_canvas_scroll").show(&mut area_ui, |ui| {
        let (alloc, resp) = ui.allocate_exact_size(vec2(full_w, RULER_H + total_h), Sense::click_and_drag());
        let p = ui.painter_at(alloc);

        let local_ruler = Rect::from_min_size(alloc.min, vec2(alloc.width(), RULER_H));
        let local_desk = Rect::from_min_max(pos2(alloc.min.x, local_ruler.max.y), alloc.max);
        p.rect_filled(local_ruler, 0.0, Color32::from_rgb(44, 45, 48));
        p.rect_filled(local_desk, 0.0, DESK_BG);

        // Score sheet (white rounded card, matching Logic Pro screenshot).
        let sheet_top = local_desk.min.y + if st.view_mode == ViewMode::Page { 24.0 } else { 8.0 };
        let sheet_r = Rect::from_min_size(pos2(alloc.min.x + clef_margin_w, sheet_top), vec2(content_w, sheet_h));
        let ref_y = sheet_r.center().y;

        // Left clef / key-sig / time-sig margin strip with clean spacing.
        let clef_box = Rect::from_min_size(pos2(alloc.min.x + 8.0, sheet_top), vec2(clef_margin_w - 14.0, sheet_h));
        for &line in st.style.staff_lines() {
            let y = st.style.y_of(ref_y, line);
            p.line_segment([pos2(clef_box.min.x + 4.0, y), pos2(clef_box.max.x + 4.0, y)], Stroke::new(1.0, INK));
        }
        let (top_l, bot_l) = st.style.barline_span(ref_y);
        p.line_segment([pos2(clef_box.min.x + 4.0, top_l), pos2(clef_box.min.x + 4.0, bot_l)], Stroke::new(1.6, INK));
        let clef_x = clef_box.min.x + 24.0;
        let key_x = clef_x + 28.0;
        draw_clef(&p, st.style, clef_x, ref_y, INK);
        let drawn_key_w = draw_key_signature(&p, st.style, opening_key, key_x, ref_y, INK);
        let ts_x = (key_x + drawn_key_w + 14.0).min(clef_box.max.x - 12.0);
        draw_time_signature(&p, st.style, meter0.numerator, meter0.denominator, ts_x, ref_y, INK);
        let start_key_rect = Rect::from_min_max(pos2(key_x - 6.0, top_l - 6.0), pos2((key_x + drawn_key_w.max(12.0)).min(ts_x - 10.0), bot_l + 6.0));
        let start_ts_rect = Rect::from_min_max(pos2(ts_x - 14.0, top_l - 6.0), pos2(ts_x + 14.0, bot_l + 6.0));

        // Crisp white rounded sheet shadow + body.
        p.rect_filled(sheet_r.translate(vec2(0.0, 2.0)), CornerRadius::same(6), Color32::from_black_alpha(32));
        p.rect_filled(sheet_r, CornerRadius::same(6), PAPER_BG);
        if st.view_mode == ViewMode::Page {
            let tr_name = s.track(*tid).map_or("", |tr| tr.name.as_str());
            p.text(pos2(sheet_r.center().x, sheet_r.min.y + 14.0), Align2::CENTER_CENTER, format!("{tr_name} — {}", clip.name), bold(13.0), INK);
        }

        let layout = BarLayout::build(&s.tempo, &key_changes, opening_key, base_tick, min_ticks, sheet_r.min.x + 8.0, st.px_per_tick);
        let music_right = layout.total_right().min(sheet_r.max.x - 10.0);

        // Staff lines across the sheet.
        for &line in st.style.staff_lines() {
            let y = st.style.y_of(ref_y, line);
            p.line_segment([pos2(layout.left, y), pos2(music_right, y)], Stroke::new(1.0, INK));
        }
        // Left initial barline on sheet.
        p.line_segment([pos2(layout.left, top_l), pos2(layout.left, bot_l)], Stroke::new(1.2, INK));

        // Prepare engraved notes (inset cleanly past each barline, spelled in each bar's active key).
        let opts = EngraveOpts {
            style: st.style,
            key: opening_key,
            quantize: st.quantize,
            interpretation: st.interpretation,
            no_overlap: st.no_overlap,
            max_dots: st.max_dots,
            ticks_per_bar: tpb0,
        };
        let mut engraved = prepare_notes(&sequence.notes, &app.midi.selected, opts, &layout, ref_y);
        // Apply live vertical drag pitch preview.
        if let Some(drag) = &st.drag
            && let Some(n) = engraved.iter_mut().find(|n| n.index == drag.note_index)
        {
            let bar_key = layout.key_at_tick(n.start, opening_key);
            let (step, _) = spell_pitch(drag.cur_pitch, bar_key);
            n.step = step;
            n.y = st.style.y_of(ref_y, step);
            n.selected = true;
        }

        // Split treble/bass notes on Grand Staff so rests never collide with notes on the opposite staff.
        let treble_notes: Vec<EngravedNote> =
            if st.style == StaffStyle::Grand { engraved.iter().copied().filter(|n| n.step >= 0).collect() } else { Vec::new() };
        let bass_notes: Vec<EngravedNote> =
            if st.style == StaffStyle::Grand { engraved.iter().copied().filter(|n| n.step < 0).collect() } else { Vec::new() };

        // Ruler bar/beat ticks, barlines, mid-score key & time signatures, bar numbers, and automatic measure rests.
        let first_bar_num = layout.bars.first().map_or(1, |b| b.bar_num);
        let mut meter_rects: Vec<(Rect, i64, i64, u32, u32)> = vec![(start_ts_rect, first_bar_num, clip.start, meter0.numerator, meter0.denominator)];
        let mut key_rects: Vec<(Rect, i64, i64, KeySig)> = vec![(start_key_rect, first_bar_num, clip.start, opening_key)];
        let bar_count = layout.bars.len();
        for (idx, bar) in layout.bars.iter().enumerate() {
            let bx = bar.x_barline;
            p.line_segment([pos2(bx, local_ruler.min.y), pos2(bx, local_ruler.max.y)], Stroke::new(1.0, Color32::from_rgb(95, 96, 102)));
            p.text(
                pos2(bx + 4.0, local_ruler.min.y + 3.0),
                Align2::LEFT_TOP,
                bar.bar_num.to_string(),
                regular(10.0),
                Color32::from_rgb(205, 206, 212),
            );
            // Beat sub-ticks in ruler.
            let beats_per_bar = (bar.len_ticks / TICKS_PER_QUARTER).max(1);
            for beat in 1..beats_per_bar {
                let sub_x = layout.x_of_tick(bar.start_tick + beat * TICKS_PER_QUARTER);
                p.line_segment(
                    [pos2(sub_x, local_ruler.max.y - 7.0), pos2(sub_x, local_ruler.max.y)],
                    Stroke::new(1.0, Color32::from_rgb(80, 82, 86)),
                );
            }
            if st.show_bar_numbers && (idx == 0 || bar.bar_num % 4 == 1) {
                let bar_cx = (bar.x_content + bar.x_end) * 0.5;
                draw_bar_number(&p, bar_cx, top_l, bar.bar_num);
            }
            // Barline on staff (double barline before a mid-score key change!).
            if idx > 0 {
                if bar.show_key {
                    p.line_segment([pos2(bx - 3.5, top_l), pos2(bx - 3.5, bot_l)], Stroke::new(1.0, INK));
                }
                p.line_segment([pos2(bx, top_l), pos2(bx, bot_l)], Stroke::new(1.0, INK));
            }
            let at_s = s.tempo.tick_to_samples(base_tick + bar.start_tick, s.sample_rate);
            let mut cursor_x = bx + 11.0;
            // Mid-score Key Signature change drawn right after the double barline.
            if bar.show_key {
                let kw = if bar.key.0 != 0 {
                    draw_key_signature(&p, st.style, bar.key, cursor_x, ref_y, INK)
                } else {
                    let nat_y = match st.style {
                        StaffStyle::Grand => {
                            draw_accidental(&p, Accidental::Natural, cursor_x + 4.0, st.style.y_of(ref_y, 6), INK);
                            st.style.y_of(ref_y, -6)
                        }
                        _ => ref_y,
                    };
                    draw_accidental(&p, Accidental::Natural, cursor_x + 4.0, nat_y, INK);
                    18.0
                };
                key_rects.push((Rect::from_min_max(pos2(cursor_x - 4.0, top_l - 6.0), pos2(cursor_x + kw, bot_l + 6.0)), bar.bar_num, at_s, bar.key));
                cursor_x += kw + 6.0;
            }
            // Mid-score Time Signature change drawn after the barline (or after key signature).
            if bar.show_meter {
                let mtx = cursor_x + 7.0;
                draw_time_signature(&p, st.style, bar.num, bar.den, mtx, ref_y, INK);
                meter_rects.push((
                    Rect::from_min_max(pos2(mtx - 12.0, top_l - 6.0), pos2(mtx + 12.0, bot_l + 6.0)),
                    bar.bar_num,
                    at_s,
                    bar.num,
                    bar.den,
                ));
            }
            if st.style == StaffStyle::Grand {
                draw_measure_rests(&p, &treble_notes, bar, &layout, st.style.y_of(ref_y, 6), INK);
                draw_measure_rests(&p, &bass_notes, bar, &layout, st.style.y_of(ref_y, -6), INK);
            } else {
                draw_measure_rests(&p, &engraved, bar, &layout, ref_y, INK);
            }
            // Final closing barline.
            if idx + 1 == bar_count {
                p.line_segment([pos2(bar.x_end, top_l), pos2(bar.x_end, bot_l)], Stroke::new(2.4, INK));
                p.line_segment(
                    [pos2(bar.x_end, local_ruler.min.y), pos2(bar.x_end, local_ruler.max.y)],
                    Stroke::new(1.0, Color32::from_rgb(95, 96, 102)),
                );
            }
        }

        // Draw all notes, accidentals, ledger lines, stems, beams, and markings.
        draw_notes_and_beams(&p, &engraved, st.style, ref_y, &st.markings);

        // Green playhead handle & vertical line (matching Logic Pro screenshot).
        let play_samples = app.position();
        let play_tick = s.tempo.samples_to_ticks(play_samples, s.sample_rate) - base_tick;
        let total_ticks = layout.total_ticks();
        if play_tick >= -tpb0 && play_tick <= total_ticks + tpb0 {
            let px = layout.x_of_tick(play_tick);
            if px >= alloc.min.x && px <= alloc.max.x {
                let ph_col = SELECT_GREEN;
                let head = vec![
                    pos2(px - 6.0, local_ruler.max.y - 12.0),
                    pos2(px + 6.0, local_ruler.max.y - 12.0),
                    pos2(px + 6.0, local_ruler.max.y - 5.0),
                    pos2(px, local_ruler.max.y + 1.0),
                    pos2(px - 6.0, local_ruler.max.y - 5.0),
                ];
                p.add(Shape::convex_polygon(head, ph_col, Stroke::NONE));
                p.line_segment([pos2(px, local_ruler.max.y), pos2(px, alloc.max.y)], Stroke::new(1.5, ph_col));
            }
        }

        // Remember right-clicked bar for the context menu.
        if resp.secondary_clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            if let Some(&(_, bnum, at_s, num, den)) = meter_rects.iter().find(|(r, ..)| r.contains(pos)) {
                let k = layout.bars.iter().find(|b| b.bar_num == bnum).map_or(opening_key, |b| b.key);
                st.ctx_bar = Some((bnum, at_s, num, den, k));
            } else if let Some(&(_, bnum, at_s, k)) = key_rects.iter().find(|(r, ..)| r.contains(pos)) {
                let (num, den) = layout.bars.iter().find(|b| b.bar_num == bnum).map_or((meter0.numerator, meter0.denominator), |b| (b.num, b.den));
                st.ctx_bar = Some((bnum, at_s, num, den, k));
            } else if let Some(bar) = layout.bar_at_x(pos.x) {
                let at_s = s.tempo.tick_to_samples(base_tick + bar.start_tick, s.sample_rate);
                st.ctx_bar = Some((bar.bar_num, at_s, bar.num, bar.den, bar.key));
            }
        }
        resp.context_menu(|ui| score_context_menu(app, ui, st));

        // Pointer interaction on ruler, time/key signatures, and score sheet.
        let geom = ScoreCanvasGeom {
            ruler_r: local_ruler,
            sheet_r,
            layout: &layout,
            ref_y,
            base_tick,
            track_id: *tid,
            meter_rects: &meter_rects,
            key_rects: &key_rects,
        };
        handle_score_pointer(app, ui, st, &resp, geom, clip, &engraved);
    });
}

fn score_context_menu(app: &mut SoundApp, ui: &mut Ui, st: &mut ScoreState) {
    let Some((bar_num, at_samples, cur_num, cur_den, cur_key)) = st.ctx_bar else { return };
    ui.label(egui::RichText::new(format!("Bar {bar_num} ({cur_num}/{cur_den} · {})", cur_key.label())).strong());
    ui.separator();
    ui.menu_button(format!("Time Signature at Bar {bar_num}"), |ui| {
        for (n, d) in COMMON_METERS {
            if ui.selectable_label(cur_num == n && cur_den == d, format!("{n}/{d}")).clicked() {
                let _ = app.run("event.meter", json!({"numerator": n, "denominator": d, "at": at_samples}));
                ui.close();
            }
        }
        ui.separator();
        if ui.button("Custom Time Signature…").clicked() {
            st.meter_editor = Some(MeterEditor { bar_num, at_samples, num: cur_num, den: cur_den });
            ui.close();
        }
    });
    ui.menu_button(format!("Key Signature at Bar {bar_num}"), |ui| {
        for k in KeySig::ALL {
            if ui.selectable_label(cur_key == k, k.label()).clicked() {
                let _ = app.run("event.add_key_change", json!({"key": k.canonical(), "at": at_samples}));
                ui.close();
            }
        }
    });
}

#[derive(Clone, Copy)]
struct ScoreCanvasGeom<'a> {
    ruler_r: Rect,
    sheet_r: Rect,
    layout: &'a BarLayout,
    ref_y: f32,
    base_tick: i64,
    track_id: TrackId,
    meter_rects: &'a [(Rect, i64, i64, u32, u32)],
    key_rects: &'a [(Rect, i64, i64, KeySig)],
}

fn handle_score_pointer(
    app: &mut SoundApp,
    ui: &Ui,
    st: &mut ScoreState,
    resp: &egui::Response,
    geom: ScoreCanvasGeom<'_>,
    clip: &Clip,
    engraved: &[EngravedNote],
) {
    let ScoreCanvasGeom { ruler_r, sheet_r, layout, ref_y, base_tick, track_id, meter_rects, key_rects } = geom;
    let Some(pos) = resp.interact_pointer_pos() else {
        st.drag = None;
        return;
    };
    let s = app.engine.session_arc();

    // Double-clicking any Time Signature or Key Signature opens its editor popup.
    if resp.double_clicked() {
        if let Some(&(_, bar_num, at_samples, num, den)) = meter_rects.iter().find(|(r, ..)| r.contains(pos)) {
            st.meter_editor = Some(MeterEditor { bar_num, at_samples, num, den });
            return;
        }
        if let Some(&(_, bar_num, at_samples, key)) = key_rects.iter().find(|(r, ..)| r.contains(pos)) {
            st.key_editor = Some(KeyEditor { bar_num, at_samples, key });
            return;
        }
    }

    // Clicking the ruler relocates the playhead.
    if (resp.clicked() || resp.dragged()) && ruler_r.contains(pos) {
        let tick = layout.tick_of_x(pos.x);
        let samples = s.tempo.tick_to_samples((base_tick + tick).max(0), s.sample_rate);
        let _ = app.run("transport.locate", json!({"at": samples}));
        return;
    }

    if !sheet_r.contains(pos) && st.drag.is_none() {
        return;
    }

    let hit_note = engraved
        .iter()
        .filter(|n| (n.x - pos.x).abs() <= 9.0 && (n.y - pos.y).abs() <= 8.0)
        .min_by(|a, b| ((a.x - pos.x).hypot(a.y - pos.y)).total_cmp(&((b.x - pos.x).hypot(b.y - pos.y))));

    let insert_mode = st.pencil_tool || ui.input(|i| i.modifiers.alt);
    if resp.clicked() {
        if let Some(n) = hit_note
            && !insert_mode
        {
            if ui.input(|i| i.modifiers.shift) {
                if !app.midi.selected.contains(&n.index) {
                    app.midi.selected.push(n.index);
                }
            } else {
                app.midi.selected = vec![n.index];
            }
            let vel = match &clip.content {
                ClipContent::Midi { sequence } => sequence.notes.get(n.index).map_or(96, |x| x.velocity),
                _ => 96,
            };
            crate::midi_editor::audition_note(app, track_id, n.pitch, vel);
        } else if insert_mode && sheet_r.contains(pos) {
            let raw_tick = layout.tick_of_x(pos.x).max(0);
            let q = st.quantize.ticks().max(1);
            let snapped = if st.quantize == DisplayQuantize::Off { raw_tick } else { (raw_tick / q) * q };
            let step = st.style.step_of_y(ref_y, pos.y);
            let bar_key = layout.key_at_tick(snapped, st.key);
            let pitch = step_to_midi(step, bar_key);
            let len = st.insert_dur.ticks().max(1);
            let _ = app.run("midi.note_add", json!({"clip": clip.id.0, "pitch": pitch, "start_ticks": snapped, "length_ticks": len, "velocity": 96}));
            crate::midi_editor::audition_note(app, track_id, pitch, 96);
        } else if !insert_mode {
            app.midi.selected.clear();
        }
    }

    if resp.drag_started()
        && !insert_mode
        && let Some(n) = hit_note
    {
        app.midi.selected = vec![n.index];
        st.drag = Some(ScoreDrag { note_index: n.index, orig_pitch: n.pitch, cur_pitch: n.pitch });
        crate::midi_editor::audition_note(app, track_id, n.pitch, 96);
    }
    if resp.dragged()
        && let Some(drag) = &mut st.drag
    {
        let step = st.style.step_of_y(ref_y, pos.y);
        let drag_tick = engraved.iter().find(|n| n.index == drag.note_index).map_or(0, |n| n.start);
        let bar_key = layout.key_at_tick(drag_tick, st.key);
        let next_pitch = step_to_midi(step, bar_key);
        if next_pitch != drag.cur_pitch {
            drag.cur_pitch = next_pitch;
            crate::midi_editor::audition_note(app, track_id, next_pitch, 96);
        }
    }
    if resp.drag_stopped()
        && let Some(drag) = st.drag.take()
        && drag.cur_pitch != drag.orig_pitch
    {
        let _ = app.run("midi.note_edit", json!({"clip": clip.id.0, "index": drag.note_index, "pitch": drag.cur_pitch}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diatonic_steps() {
        assert_eq!(super::diatonic(60), (0, false));
        assert_eq!(super::diatonic(61), (0, true));
        assert_eq!(super::diatonic(72), (7, false));
        assert_eq!(super::diatonic(48), (-7, false));
        assert_eq!(super::diatonic(64), (2, false));
    }

    #[test]
    fn note_duration_classification_handles_whole_to_sixteenth_and_dots() {
        assert_eq!(NoteDur::from_ticks(TICKS_PER_QUARTER * 4, 1).base, 1);
        assert_eq!(NoteDur::from_ticks(TICKS_PER_QUARTER * 2, 1).base, 2);
        assert_eq!(NoteDur::from_ticks(TICKS_PER_QUARTER, 1).base, 4);
        assert_eq!(NoteDur::from_ticks(TICKS_PER_QUARTER / 2, 1).base, 8);
        assert_eq!(NoteDur::from_ticks(TICKS_PER_QUARTER / 4, 1).base, 16);
        let dotted_half = NoteDur::from_ticks(TICKS_PER_QUARTER * 3, 1);
        assert_eq!((dotted_half.base, dotted_half.dotted), (2, true));
    }

    #[test]
    fn bass_staff_step_round_trips() {
        let style = StaffStyle::Bass;
        let ref_y = 100.0;
        for step in -12..=2 {
            let y = style.y_of(ref_y, step);
            assert_eq!(style.step_of_y(ref_y, y), step);
        }
    }
}
