//! The main window Top Control Bar: view toggles, transport, recessed LCD readout,
//! metronome/count-in, quick edit/tool popover, and right-side drawer toggles.

use crate::state::MainWindow;
use crate::theme::{Tokens, bold, mono, regular};
use crate::widgets::{icon_button, key};
use crate::{SoundApp, icons};
use egui::{Align2, Color32, CornerRadius, Painter, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_engine::edit::{SHUFFLE_LOCK, SNAP_TO_GRID};
use soundcraft_model::{EditMode, EditState, Session, Tool};
use soundcraft_time::{FeetFramesValue, GridScale, GridValue, NoteValue, TimeFormat, TimecodeValue, format_length};

/// Height of the Logic-style Top Control Bar.
pub const HEIGHT: f32 = 54.0;

const BAR_BTN_H: f32 = 28.0;
const LCD_H: f32 = 38.0;

/// Draw the full Top Control Bar.
pub fn show(app: &mut SoundApp, ui: &mut Ui) {
    let t = Tokens::current();
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, t.toolbar_bg);
    ui.painter().line_segment([pos2(full.min.x, full.min.y), pos2(full.max.x, full.min.y)], Stroke::new(1.0, t.border_light));
    ui.painter().line_segment([pos2(full.min.x, full.max.y - 0.5), pos2(full.max.x, full.max.y - 0.5)], Stroke::new(1.0, t.border));

    ui.add_space(7.0);
    let avail_w = full.width();
    let gap = if avail_w >= 1240.0 {
        6.0
    } else if avail_w >= 1000.0 {
        4.0
    } else {
        2.0
    };
    let btn_w = if avail_w < 960.0 { 24.0 } else { 28.0 };
    ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
    egui::ScrollArea::horizontal()
        .id_salt("edit_toolbar_scroll")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(if avail_w < 1000.0 { 4.0 } else { 10.0 });
                ui.spacing_mut().item_spacing.x = gap;
                left_view_toggles(app, ui, btn_w);
                ui.add_space(gap);
                transport_controls(app, ui, btn_w);
                ui.add_space(gap);
                lcd_display(app, ui, avail_w);
                ui.add_space(gap);
                utility_controls(app, ui, btn_w);
                ui.add_space(gap);
                right_drawer_toggles(app, ui, btn_w);
                ui.add_space(if avail_w < 1000.0 { 4.0 } else { 10.0 });
            });
        });
}

/// Draw a sleek dark control-bar button with optional active fill color.
fn bar_button(ui: &mut Ui, size: egui::Vec2, icon: &str, active: bool, active_fill: Color32, icon_color: Color32, tip: &str) -> egui::Response {
    let t = Tokens::current();
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if active {
        active_fill
    } else if resp.is_pointer_button_down_on() {
        t.toolbar_group
    } else if resp.hovered() {
        t.button_hi
    } else {
        t.button
    };
    let stroke_color = if active { active_fill.gamma_multiply(0.75) } else { t.button_border };
    ui.painter().rect(r, CornerRadius::same(4), fill, Stroke::new(1.0, stroke_color), StrokeKind::Inside);
    icons::draw(ui.painter(), r.shrink2(vec2(6.0, 5.0)), icon, icon_color);
    let label = crate::localization::text(tip);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
    resp.on_hover_text(label)
}

/// Draw a segmented pill group container behind a cluster of control-bar buttons.
fn button_cluster(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let t = Tokens::current();
    egui::Frame::NONE
        .fill(t.toolbar_group)
        .stroke(Stroke::new(1.0, t.group_border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(3, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                add(ui);
            });
        });
}

/// Left view toggles: Library/Workspace, Inspector, Mixer, Editors, Overview, Score Editor.
fn left_view_toggles(app: &mut SoundApp, ui: &mut Ui, btn_w: f32) {
    let t = Tokens::current();
    let in_mix = app.ui.window == MainWindow::Mix;
    let mix_on = in_mix || app.ui.show_bottom_mixer || app.ui.mix_separate;
    button_cluster(ui, |ui| {
        if in_mix
            && crate::widgets::text_toggle(
                ui,
                vec2(54.0, BAR_BTN_H),
                "Tracks",
                false,
                t.accent,
                crate::localization::text("Return to Main Tracks & Editor (Cmd+=)"),
            )
            .clicked()
        {
            let _ = app.run("window.edit", json!({}));
        }
        let items = [
            ("library", app.ui.show_workspace, "window.workspace", "Library / Workspace Browser (Alt+I)"),
            ("inspector", app.ui.show_inspector, "window.inspector", "Inspector & Dual Channel Strips"),
            ("mixer", mix_on, "window.bottom_mixer", "Mixer (toggles lower Mixer pane)"),
            ("editor", app.ui.show_midi_editor && !in_mix, "window.midi_editor", "Editors / Piano Roll"),
            ("wave", app.ui.show_universe, "window.universe", "Session Overview (Alt+7)"),
            ("score", app.ui.show_score, "window.score", "Score Editor (Cmd+Ctrl+=)"),
        ];
        for (icon, on, cmd, tip) in items {
            let fg = if on { Color32::WHITE } else { t.text };
            if bar_button(ui, vec2(btn_w, BAR_BTN_H), icon, on, t.accent, fg, tip).clicked() {
                if cmd == "window.bottom_mixer" && in_mix {
                    let _ = app.run("window.edit", json!({}));
                } else if cmd == "window.midi_editor" {
                    app.ui.show_bottom_mixer = false;
                    if in_mix {
                        let _ = app.run("window.edit", json!({}));
                        app.ui.show_midi_editor = true;
                    } else {
                        let _ = app.run(cmd, json!({}));
                    }
                } else {
                    let _ = app.run(cmd, json!({}));
                }
            }
        }
    });
}

/// Transport cluster: Rewind, Fast Forward, Return to Zero, Stop, Play (green), Record (red), Cycle (yellow).
fn transport_controls(app: &mut SoundApp, ui: &mut Ui, btn_w: f32) {
    let t = Tokens::current();
    let playing = app.is_playing();
    let recording = app.engine.transport.recording;
    let looped = app.engine.session().edit.loop_playback;
    let nav_w = (btn_w - 2.0).max(22.0);
    let main_w = btn_w + 2.0;

    button_cluster(ui, |ui| {
        for (icon, cmd, tip) in [
            ("rewind", "transport.rewind", "Rewind"),
            ("ffwd", "transport.fast_forward", "Fast Forward"),
            ("rtz", "transport.rtz", "Return to Zero (Home)"),
        ] {
            if bar_button(ui, vec2(nav_w, BAR_BTN_H), icon, false, t.accent, t.text, tip).clicked() {
                let _ = app.run(cmd, json!({}));
            }
        }
        let stop_fg = if playing { t.text } else { Color32::WHITE };
        if bar_button(ui, vec2(btn_w, BAR_BTN_H), "stop", false, t.accent, stop_fg, "Stop (Space)").clicked() {
            let _ = app.run("transport.stop", json!({}));
        }
        let play_fg = if playing { Color32::WHITE } else { t.transport_play_on };
        if bar_button(ui, vec2(main_w, BAR_BTN_H), "play", playing, t.transport_play_on, play_fg, "Play (Space)").clicked() {
            let _ = app.run("transport.play", json!({}));
        }
        let rec_fg = if recording { Color32::WHITE } else { t.rec };
        let rec_resp = bar_button(ui, vec2(main_w, BAR_BTN_H), "record", recording, t.rec, rec_fg, "Record (F12 or Cmd+Space)");
        if let Some(why) = app.record_hint() {
            let below = Rect::from_min_max(rec_resp.rect.min, pos2(rec_resp.rect.max.x, rec_resp.rect.max.y + 4.0));
            egui::Tooltip::always_open(ui.ctx().clone(), rec_resp.layer_id, rec_resp.id, below).show(|ui| ui.label(why));
        }
        if rec_resp.clicked() {
            let _ = app.run("transport.record", json!({}));
        }
        let cycle_fg = if looped { t.text_dark } else { t.text };
        if bar_button(ui, vec2(btn_w, BAR_BTN_H), "loop", looped, t.transport_cycle_on, cycle_fg, "Cycle / Loop Playback (Cmd+Shift+L)").clicked() {
            let _ = app.run("options.loop_playback", json!({}));
            app.sync_live_loop();
        }
    });
}

/// Center recessed dark LCD readout: responsively compacts on narrower windows so top icons stay visible.
fn lcd_display(app: &mut SoundApp, ui: &mut Ui, avail_w: f32) {
    let t = Tokens::current();
    if avail_w >= 1240.0 {
        let (r, _) = ui.allocate_exact_size(vec2(520.0, LCD_H), Sense::hover());
        ui.painter().rect(r, CornerRadius::same(5), t.lcd_bg, Stroke::new(1.0, t.lcd_border), StrokeKind::Inside);

        let x0 = r.min.x;
        let x_pos_end = x0 + 144.0;
        let x_sel_end = x_pos_end + 112.0;
        let x_bpm_end = x_sel_end + 84.0;
        let x_sig_end = x_bpm_end + 82.0;
        let x_stat_end = r.max.x - 24.0;

        for x in [x_pos_end, x_sel_end, x_bpm_end, x_sig_end, x_stat_end] {
            ui.painter().line_segment([pos2(x, r.min.y + 4.0), pos2(x, r.max.y - 4.0)], Stroke::new(1.0, t.lcd_divider));
        }

        lcd_position(app, ui, Rect::from_min_max(pos2(x0, r.min.y), pos2(x_pos_end, r.max.y)));
        lcd_selection(app, ui, Rect::from_min_max(pos2(x_pos_end, r.min.y), pos2(x_sel_end, r.max.y)));
        lcd_tempo(app, ui, Rect::from_min_max(pos2(x_sel_end, r.min.y), pos2(x_bpm_end, r.max.y)));
        lcd_meter_grid(app, ui, Rect::from_min_max(pos2(x_bpm_end, r.min.y), pos2(x_sig_end, r.max.y)));
        lcd_status(app, ui, Rect::from_min_max(pos2(x_sig_end, r.min.y), pos2(x_stat_end, r.max.y)));
        lcd_output_meter(app, ui, Rect::from_min_max(pos2(x_stat_end + 2.0, r.min.y + 4.0), pos2(r.max.x - 4.0, r.max.y - 4.0)));
    } else if avail_w >= 1000.0 {
        let (r, _) = ui.allocate_exact_size(vec2(342.0, LCD_H), Sense::hover());
        ui.painter().rect(r, CornerRadius::same(5), t.lcd_bg, Stroke::new(1.0, t.lcd_border), StrokeKind::Inside);

        let x0 = r.min.x;
        let x_pos_end = x0 + 134.0;
        let x_bpm_end = x_pos_end + 74.0;
        let x_sig_end = x_bpm_end + 72.0;
        let x_stat_end = r.max.x - 22.0;

        for x in [x_pos_end, x_bpm_end, x_sig_end, x_stat_end] {
            ui.painter().line_segment([pos2(x, r.min.y + 4.0), pos2(x, r.max.y - 4.0)], Stroke::new(1.0, t.lcd_divider));
        }

        lcd_position(app, ui, Rect::from_min_max(pos2(x0, r.min.y), pos2(x_pos_end, r.max.y)));
        lcd_tempo(app, ui, Rect::from_min_max(pos2(x_pos_end, r.min.y), pos2(x_bpm_end, r.max.y)));
        lcd_meter_grid(app, ui, Rect::from_min_max(pos2(x_bpm_end, r.min.y), pos2(x_sig_end, r.max.y)));
        lcd_status(app, ui, Rect::from_min_max(pos2(x_sig_end, r.min.y), pos2(x_stat_end, r.max.y)));
        lcd_output_meter(app, ui, Rect::from_min_max(pos2(x_stat_end + 2.0, r.min.y + 4.0), pos2(r.max.x - 4.0, r.max.y - 4.0)));
    } else {
        let (r, _) = ui.allocate_exact_size(vec2(246.0, LCD_H), Sense::hover());
        ui.painter().rect(r, CornerRadius::same(5), t.lcd_bg, Stroke::new(1.0, t.lcd_border), StrokeKind::Inside);

        let x0 = r.min.x;
        let x_pos_end = x0 + 124.0;
        let x_bpm_end = x_pos_end + 66.0;

        for x in [x_pos_end, x_bpm_end] {
            ui.painter().line_segment([pos2(x, r.min.y + 4.0), pos2(x, r.max.y - 4.0)], Stroke::new(1.0, t.lcd_divider));
        }

        lcd_position(app, ui, Rect::from_min_max(pos2(x0, r.min.y), pos2(x_pos_end, r.max.y)));
        lcd_tempo(app, ui, Rect::from_min_max(pos2(x_pos_end, r.min.y), pos2(x_bpm_end, r.max.y)));
        lcd_meter_grid(app, ui, Rect::from_min_max(pos2(x_bpm_end, r.min.y), pos2(r.max.x, r.max.y)));
    }
}

/// LCD section 1: Main & Sub position counters with format menus.
fn lcd_position(app: &mut SoundApp, ui: &mut Ui, rect: Rect) {
    let t = Tokens::current();
    let (main_fmt, sub_fmt) = {
        let s = app.engine.session();
        (s.edit.main_counter, s.edit.sub_counter.unwrap_or(TimeFormat::Samples))
    };
    let pos = app.position();
    let top_r = Rect::from_min_max(pos2(rect.min.x + 4.0, rect.min.y + 2.0), pos2(rect.max.x - 4.0, rect.min.y + 22.0));
    ui.painter().text(pos2(top_r.max.x - 12.0, top_r.center().y), Align2::RIGHT_CENTER, fmt_pos(app, pos, main_fmt), mono(15.5), t.lcd_text);
    icons::draw(ui.painter(), Rect::from_center_size(pos2(top_r.max.x - 5.0, top_r.center().y), vec2(8.0, 8.0)), "triangle_down", t.lcd_text_dim);
    let main_resp = ui.interact(top_r, ui.scope_id().with("main_counter"), Sense::click());
    format_menu(app, &main_resp, main_fmt, "view.main_counter");

    let bot_r = Rect::from_min_max(pos2(rect.min.x + 4.0, rect.min.y + 22.0), pos2(rect.max.x - 4.0, rect.max.y - 2.0));
    ui.painter().text(pos2(bot_r.max.x - 12.0, bot_r.center().y), Align2::RIGHT_CENTER, fmt_pos(app, pos, sub_fmt), mono(10.5), t.lcd_text_dim);
    icons::draw(ui.painter(), Rect::from_center_size(pos2(bot_r.max.x - 5.0, bot_r.center().y), vec2(7.0, 7.0)), "triangle_down", t.lcd_text_dim);
    let sub_resp = ui.interact(bot_r, ui.scope_id().with("sub_counter"), Sense::click());
    format_menu(app, &sub_resp, sub_fmt, "view.sub_counter");
}

/// LCD section 2: Selection start and length.
fn lcd_selection(app: &mut SoundApp, ui: &mut Ui, rect: Rect) {
    let t = Tokens::current();
    let (main_fmt, sel, sr, tempo, fr) = {
        let s = app.engine.session();
        (s.edit.main_counter, s.edit.selection, s.sample_rate, s.tempo.clone(), s.frame_rate)
    };
    let start_txt = fmt_pos(app, sel.start, main_fmt);
    let len_txt = format_length(sel.start, sel.len(), main_fmt, sr, &tempo, fr);
    ui.painter().text(pos2(rect.min.x + 6.0, rect.min.y + 11.0), Align2::LEFT_CENTER, crate::localization::text("Sel"), regular(9.5), t.lcd_text_dim);
    ui.painter().text(pos2(rect.max.x - 6.0, rect.min.y + 11.0), Align2::RIGHT_CENTER, start_txt, mono(11.0), t.lcd_text);
    ui.painter().text(pos2(rect.min.x + 6.0, rect.min.y + 27.0), Align2::LEFT_CENTER, crate::localization::text("Len"), regular(9.5), t.lcd_text_dim);
    ui.painter().text(pos2(rect.max.x - 6.0, rect.min.y + 27.0), Align2::RIGHT_CENTER, len_txt, mono(10.5), t.lcd_text_dim);
}

/// LCD section 3: Interactive Tempo (4 decimals) and caption.
fn lcd_tempo(app: &mut SoundApp, ui: &mut Ui, rect: Rect) {
    let t = Tokens::current();
    let bpm = {
        let s = app.engine.session();
        let tick = s.tempo.samples_to_ticks(app.position(), s.sample_rate);
        s.tempo.tempo_at_tick(tick)
    };
    tempo_value(app, ui, rect.max.x - 6.0, rect.min.y + 12.0, bpm);
    ui.painter().text(
        pos2(rect.center().x, rect.min.y + 28.0),
        Align2::CENTER_CENTER,
        crate::localization::text("Keep Tempo"),
        regular(9.5),
        t.lcd_text_dim,
    );
}

/// LCD section 4: Time signature and clickable Grid division menu.
fn lcd_meter_grid(app: &mut SoundApp, ui: &mut Ui, rect: Rect) {
    let t = Tokens::current();
    let (meter, grid, grid_follow, clips_markers, grid_label) = {
        let s = app.engine.session();
        let tick = s.tempo.samples_to_ticks(app.position(), s.sample_rate);
        let m = s.tempo.meter_at_tick(tick);
        let label = if s.edit.grid_clips_markers { GridScale::ClipsMarkers.label().to_string() } else { compact_grid_label(s, s.edit.grid) };
        (format!("{}/{}", m.numerator, m.denominator), s.edit.grid, s.edit.grid_follow_main, s.edit.grid_clips_markers, label)
    };
    ui.painter().text(pos2(rect.center().x, rect.min.y + 11.0), Align2::CENTER_CENTER, meter, mono(13.0), t.lcd_text);

    let grid_r = Rect::from_min_max(pos2(rect.min.x + 3.0, rect.min.y + 20.0), pos2(rect.max.x - 3.0, rect.max.y - 2.0));
    ui.painter().text(
        pos2(grid_r.max.x - 10.0, grid_r.center().y),
        Align2::RIGHT_CENTER,
        crate::localization::text(&grid_label),
        mono(10.0),
        t.lcd_text_dim,
    );
    icons::draw(ui.painter(), Rect::from_center_size(pos2(grid_r.max.x - 4.0, grid_r.center().y), vec2(7.0, 7.0)), "triangle_down", t.lcd_text_dim);
    let gresp = ui.interact(grid_r, ui.scope_id().with("grid_value"), Sense::click());
    value_menu(app, &gresp, "view.grid", grid, grid_follow, clips_markers, true);
}

/// LCD section 5: Session save state and audio engine status.
fn lcd_status(app: &mut SoundApp, ui: &mut Ui, rect: Rect) {
    let t = Tokens::current();
    let st = if app.engine.is_dirty() { "Modified" } else { "Saved" };
    let dev = app.player.as_ref().map_or("No Audio", |p| if p.silent { "Silent Clock" } else { "Audio On" });
    ui.painter().text(pos2(rect.min.x + 6.0, rect.min.y + 11.0), Align2::LEFT_CENTER, crate::localization::text(st), regular(10.0), t.lcd_text);
    ui.painter().text(pos2(rect.min.x + 6.0, rect.min.y + 27.0), Align2::LEFT_CENTER, crate::localization::text(dev), regular(9.5), t.lcd_text_dim);
}

/// LCD section 6: Compact stereo main-output meter inside the right edge of the LCD.
fn lcd_output_meter(app: &mut SoundApp, ui: &mut Ui, rect: Rect) {
    let m = app.main_meter;
    let w = ((rect.width() - 2.0) * 0.5).max(3.0);
    for c in 0..2 {
        let rr = Rect::from_min_size(pos2(rect.min.x + c as f32 * (w + 2.0), rect.min.y), vec2(w, rect.height()));
        crate::widgets::meter(ui, rr, m.level[c], m.hold[c], m.clip);
    }
}

/// Right-center utility toggles: Count-In, Metronome/Click, and Quick Edit/Tools popover.
fn utility_controls(app: &mut SoundApp, ui: &mut Ui, btn_w: f32) {
    let t = Tokens::current();
    let (countoff, click, mode, tool) = {
        let e = &app.engine.session().edit;
        (e.countoff, e.click, e.edit_mode, e.tool)
    };
    let count_w = if btn_w < 26.0 { 28.0 } else { 34.0 };
    button_cluster(ui, |ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(count_w, BAR_BTN_H), Sense::click());
        let fill = if countoff {
            t.transport_metro_on
        } else if resp.hovered() {
            t.button_hi
        } else {
            t.button
        };
        ui.painter().rect(r, CornerRadius::same(4), fill, Stroke::new(1.0, t.button_border), StrokeKind::Inside);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, "1234", bold(10.0), if countoff { Color32::WHITE } else { t.text });
        let tip = crate::localization::text("Count-In");
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, countoff, tip));
        if resp.on_hover_text(tip).clicked() {
            let _ = app.run("options.countoff", json!({}));
        }

        let click_fg = if click { Color32::WHITE } else { t.text };
        if bar_button(ui, vec2(btn_w, BAR_BTN_H), "click", click, t.transport_metro_on, click_fg, "Metronome / Click").clicked() {
            let _ = app.run("options.click", json!({}));
        }

        edit_tools_popover(app, ui, mode, tool, btn_w < 26.0);
    });
}

/// Compact pill showing active Edit Mode & Tool, opening a popover with Edit Modes, Tools, Zoom, Nudge and Options.
fn edit_tools_popover(app: &mut SoundApp, ui: &mut Ui, mode: EditMode, tool: Tool, compact: bool) {
    let t = Tokens::current();
    let mode_tag = match mode {
        EditMode::Shuffle => "SHUF",
        EditMode::Spot => "SPOT",
        EditMode::Slip => "SLIP",
        EditMode::Grid => "GRID",
        EditMode::GridRelative => "REL",
    };
    let tool_lbl = if app.ui.fade_tool { "Fade" } else { crate::localization::text(tool.label()) };
    let label = if compact { mode_tag.to_string() } else { format!("{mode_tag} · {tool_lbl}") };
    let text_w = ui.painter().layout_no_wrap(label.clone(), bold(10.5), t.text).size().x;
    let min_w = if compact { 48.0 } else { 74.0 };
    let (r, resp) = ui.allocate_exact_size(vec2((text_w + 22.0).max(min_w), BAR_BTN_H), Sense::click());
    let fill = if resp.hovered() { t.button_hi } else { t.button };
    ui.painter().rect(r, CornerRadius::same(4), fill, Stroke::new(1.0, t.button_border), StrokeKind::Inside);
    ui.painter().text(pos2(r.min.x + 8.0, r.center().y), Align2::LEFT_CENTER, &label, bold(10.5), t.text);
    icons::draw(ui.painter(), Rect::from_center_size(pos2(r.max.x - 8.0, r.center().y), vec2(8.0, 8.0)), "triangle_down", t.text_dim);
    let resp = resp.on_hover_text(crate::localization::text("Edit Modes, Tools, Zoom, Nudge & Options"));
    egui::Popup::menu(&resp).show(|ui| {
        ui.set_min_width(276.0);
        ui.spacing_mut().item_spacing.y = 6.0;
        edit_modes_popover(app, ui);
        ui.separator();
        tools_popover(app, ui);
        ui.separator();
        zoom_and_nudge_popover(app, ui);
    });
}

/// Right-side drawer toggles: Event List, Markers / Memory Locations, Clip List, Undo History.
fn right_drawer_toggles(app: &mut SoundApp, ui: &mut Ui, btn_w: f32) {
    let t = Tokens::current();
    button_cluster(ui, |ui| {
        let items = [
            ("list", app.ui.show_event_list, "window.event_list", "Event List (Alt+=)"),
            ("markers", app.ui.show_memory_locations, "window.memory_locations", "Markers & Memory Locations (Cmd+5)"),
            ("files", app.ui.show_clip_list, "window.clip_list", "Clip & File Browser"),
            ("note", app.ui.show_undo_history, "window.undo_history", "Undo History"),
        ];
        for (icon, on, cmd, tip) in items {
            let fg = if on { Color32::WHITE } else { t.text };
            if bar_button(ui, vec2(btn_w, BAR_BTN_H), icon, on, t.accent, fg, tip).clicked() {
                let _ = app.run(cmd, json!({}));
            }
        }
    });
}

struct ModeCellState {
    cur: EditMode,
    snap: bool,
    locked: bool,
}

fn edit_mode_tooltip(m: EditMode, locked: bool, cmd: &str, fkey: &str) -> String {
    match m {
        EditMode::Shuffle if locked => crate::localized_format!("Shuffle is locked ({cmd}-click to unlock)", cmd = cmd),
        EditMode::Shuffle => crate::localized_format!("Shuffle mode ({fkey}); {cmd}-click locks it out", fkey = fkey, cmd = cmd),
        EditMode::Grid => {
            crate::localized_format!("Grid mode ({fkey}; again for Relative); Shift-click: Snap to Grid in the other modes", fkey = fkey)
        }
        EditMode::Slip => crate::localized_format!("Slip mode ({fkey}); Shift-click adds Snap to Grid", fkey = fkey),
        _ => crate::localized_format!("Spot mode ({fkey}); Shift-click adds Snap to Grid", fkey = fkey),
    }
}

fn draw_mode_cell(p: &egui::Painter, cell: Rect, resp: &egui::Response, t: &Tokens, m: EditMode, state: &ModeCellState, label: &str) {
    let on = state.cur == m || (m == EditMode::Grid && state.cur == EditMode::GridRelative);
    key(p, cell, resp, if on { t.edit_mode_on(state.cur) } else { t.mode_off });
    let fg = if on { t.mode_on_text } else { t.mode_off_text };
    if m == EditMode::Grid && state.snap {
        let grid = t.edit_mode_on(if state.cur.is_grid() { state.cur } else { EditMode::Grid });
        p.rect_stroke(cell, 1.0, Stroke::new(1.5, grid), StrokeKind::Inside);
    }
    if m == EditMode::Shuffle && state.locked {
        icons::draw(p, Rect::from_center_size(cell.center(), vec2(14.0, 14.0)), "lock", fg);
    } else {
        let txt = if m == EditMode::Grid && state.cur == EditMode::GridRelative { "REL GRID" } else { label };
        p.text(cell.center(), Align2::CENTER_CENTER, crate::localization::text(txt), bold(10.0), fg);
    }
}

/// Edit-mode 2x2 grid inside the Edit & Tools popover.
fn edit_modes_popover(app: &mut SoundApp, ui: &mut Ui) {
    let t = Tokens::current();
    let ed = &app.engine.session().edit;
    let state = ModeCellState { cur: ed.edit_mode, snap: ed.flag(SNAP_TO_GRID), locked: ed.flag(SHUFFLE_LOCK) };
    let cmd = crate::shortcuts::shortcut_label("Cmd", ui.ctx().os() == egui::os::OperatingSystem::Mac);
    let modes = [
        (EditMode::Shuffle, 0, 0, "SHUFFLE", "F1"),
        (EditMode::Spot, 1, 0, "SPOT", "F3"),
        (EditMode::Slip, 0, 1, "SLIP", "F2"),
        (EditMode::Grid, 1, 1, "GRID", "F4"),
    ];
    ui.label(egui::RichText::new(crate::localization::text("Edit Mode")).small().color(t.text_dim));
    let (r, _) = ui.allocate_exact_size(vec2(264.0, 44.0), Sense::hover());
    let cw = r.width() * 0.5;
    let ch = r.height() * 0.5;
    for (m, cx, cy, label, fkey) in modes {
        let cell = Rect::from_min_size(pos2(r.min.x + cw * cx as f32, r.min.y + ch * cy as f32), vec2(cw, ch)).shrink(1.0);
        let resp = ui.interact(cell, ui.scope_id().with(("mode", label)), Sense::click());
        draw_mode_cell(ui.painter(), cell, &resp, &t, m, &state, label);
        let on = state.cur == m || (m == EditMode::Grid && state.cur == EditMode::GridRelative);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, label));
        if resp.clicked() {
            mode_click(app, m, ui.input(|i| i.modifiers));
        }
        resp.on_hover_text(edit_mode_tooltip(m, state.locked, &cmd, fkey));
    }
}

/// Shift adds Snap to Grid to Shuffle, Slip and Spot (on Grid it toggles it for the current mode);
/// Cmd/Ctrl on Shuffle toggles Shuffle Lock.
fn mode_click(app: &mut SoundApp, m: EditMode, mods: egui::Modifiers) {
    let cur = app.engine.session().edit.edit_mode;
    let _ = if m == EditMode::Shuffle && mods.command {
        app.run("edit.shuffle_lock", json!({}))
    } else if m == EditMode::Grid && mods.shift && !cur.is_grid() {
        app.run("edit.snap_to_grid", json!({}))
    } else {
        let id = match m {
            EditMode::Shuffle => "shuffle",
            EditMode::Spot => "spot",
            EditMode::Slip => "slip",
            _ => crate::shortcuts::grid_mode(app),
        };
        app.run("edit.mode", json!({"mode": id, "snap_to_grid": mods.shift}))
    };
}

/// Tools and option toggles inside the Edit & Tools popover.
fn tools_popover(app: &mut SoundApp, ui: &mut Ui) {
    let t = Tokens::current();
    let cur = app.engine.session().edit.tool;
    ui.label(egui::RichText::new(crate::localization::text("Tools & Options")).small().color(t.text_dim));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if icon_button(ui, vec2(34.0, 24.0), "zoom_toggle", app.engine.session().edit.zoom_toggle.is_some(), "Zoom Toggle (E)").clicked() {
            crate::edit_window::zoom_toggle(app);
        }
        for (tool, icon) in [
            (Tool::Zoom, "zoom"),
            (Tool::Trim, "trim"),
            (Tool::Selector, "selector"),
            (Tool::Grabber, "grabber"),
            (Tool::Scrubber, "scrubber"),
            (Tool::Pencil, "pencil"),
        ] {
            let smart_member = cur == Tool::Smart && matches!(tool, Tool::Trim | Tool::Selector | Tool::Grabber);
            let tip = format!("{}{}", crate::localization::text(tool.label()), tool.fkey().map(|k| format!(" ({k})")).unwrap_or_default());
            if icon_button(ui, vec2(34.0, 24.0), icon, cur == tool || smart_member, &tip).clicked() {
                let _ = app.run("edit.tool", json!({"tool": tool.id()}));
            }
        }
    });
    if crate::widgets::text_toggle(
        ui,
        vec2(264.0, 18.0),
        "Smart Tool",
        cur == Tool::Smart,
        t.accent,
        crate::localization::text("Smart Tool (F6+F7 / F7+F8)"),
    )
    .clicked()
    {
        let _ = app.run("edit.tool", json!({"tool": "smart"}));
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let e = app.engine.session().edit.clone();
        for (id, icon, on, tip) in option_toggles(&e) {
            if icon_button(ui, vec2(34.0, 20.0), icon, on, tip).clicked() {
                let _ = app.run(id, json!({}));
            }
        }
        let focus = e.keyboard_focus == "commands";
        if crate::widgets::text_toggle(
            ui,
            vec2(34.0, 20.0),
            "a-z",
            focus,
            t.accent,
            crate::localization::text("Commands Keyboard Focus (single-key editing)"),
        )
        .clicked()
        {
            let _ = app.run("options.keyboard_focus", json!({}));
        }
    });
}

/// Zoom presets, Grid lines toggle, and Nudge selector inside the Edit & Tools popover.
fn zoom_and_nudge_popover(app: &mut SoundApp, ui: &mut Ui) {
    let t = Tokens::current();
    let (lines, nudge, nudge_follow, nudge_label) = {
        let s = app.engine.session();
        (s.edit.grid_lines, s.edit.nudge, s.edit.nudge_follow_main, compact_grid_label(s, s.edit.nudge))
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        if icon_button(ui, vec2(26.0, 22.0), "minus", false, "Zoom out (Cmd+[)").clicked() {
            let _ = app.run("view.zoom_out", json!({}));
        }
        if icon_button(ui, vec2(26.0, 22.0), "plus", false, "Zoom in (Cmd+])").clicked() {
            let _ = app.run("view.zoom_in", json!({}));
        }
        if icon_button(ui, vec2(26.0, 22.0), "wave", false, "Waveform zoom in (Cmd+Alt+])").clicked() {
            let _ = app.run("view.waveform_zoom", json!({"factor": 2.0}));
        }
        if icon_button(ui, vec2(26.0, 22.0), "zoom", false, "Fill window with session (Alt+A)").clicked() {
            let w = ui.ctx().content_rect().width() - 420.0;
            let _ = app.run("view.zoom_fit", json!({"width_px": w}));
        }
        if crate::widgets::text_toggle(ui, vec2(54.0, 22.0), "Grid", lines, t.mode_on, crate::localization::text("Show grid lines")).clicked() {
            let _ = app.run("view.grid_lines", json!({}));
        }
        let nresp = ui.button(format!("{} {}", crate::localization::text("Nudge"), nudge_label));
        value_menu(app, &nresp, "view.nudge", nudge, nudge_follow, false, false);
    });
}

/// The Edit-window toolbar's option toggles: (command id, icon, on, tooltip).
fn option_toggles(e: &EditState) -> [(&'static str, &'static str, bool, &'static str); 6] {
    [
        ("options.tab_to_transient", "tab_transient", e.tab_to_transient, "Tab to Transient"),
        ("options.link_timeline_edit", "link", e.link_timeline_edit, "Link Timeline and Edit Selection"),
        ("options.link_track_edit", "link_track", e.link_track_edit, "Link Track and Edit Selection"),
        ("options.insertion_follows_playback", "insertion_follows", e.insertion_follows_playback, "Insertion Follows Playback"),
        ("options.mirrored_midi", "note", e.mirrored_midi, "Mirrored MIDI Editing"),
        ("options.automation_follows_edit", "wave", e.automation_follows_edit, "Automation Follows Edit"),
    ]
}

fn fmt_pos(app: &SoundApp, at: i64, f: TimeFormat) -> String {
    let s = app.engine.session();
    s.format_position(at, f)
}

/// A counter's time-format menu: picking a format runs `command` (`view.main_counter` or
/// `view.sub_counter`) with it.
fn format_menu(app: &mut SoundApp, resp: &egui::Response, current: TimeFormat, command: &str) {
    egui::Popup::menu(resp).show(|ui| {
        for f in TimeFormat::ALL {
            if ui.selectable_label(current == f, crate::localization::text(f.label())).clicked() {
                let _ = app.run(command, json!({"format": f.id()}));
            }
        }
    });
}

/// Formats a Grid/Nudge increment in the compact counter style for its time scale.
fn compact_grid_label(session: &Session, value: GridValue) -> String {
    match value {
        GridValue::Note { value, dotted, triplet } => {
            let at_tick = session.tempo.samples_to_ticks(session.edit.selection.start, session.sample_rate);
            let meter = session.tempo.meter_at_tick(at_tick);
            let mut ticks = if value == NoteValue::Bar { meter.ticks_per_bar() } else { value.ticks() };
            if dotted {
                ticks = ticks * 3 / 2;
            }
            if triplet {
                ticks = ticks * 2 / 3;
            }
            let per_bar = meter.ticks_per_bar().max(1);
            let per_beat = meter.ticks_per_beat().max(1);
            let bars = ticks / per_bar;
            let remaining = ticks % per_bar;
            format!("{bars}|{}|{:03}", remaining / per_beat, remaining % per_beat)
        }
        GridValue::Seconds(seconds) => {
            let samples = session.sample_rate.samples(seconds);
            format_length(session.edit.selection.start, samples, TimeFormat::MinSecs, session.sample_rate, &session.tempo, session.frame_rate)
        }
        GridValue::Frames(frames) => {
            let samples = session.frame_rate.samples_at_frame(frames, session.sample_rate);
            format!(
                "{}.00",
                format_length(session.edit.selection.start, samples, TimeFormat::Timecode, session.sample_rate, &session.tempo, session.frame_rate)
            )
        }
        GridValue::Timecode(value) => match value {
            TimecodeValue::Second => "00:00:01:00.00",
            TimecodeValue::FiveFrames => "00:00:00:05.00",
            TimecodeValue::Frame => "00:00:00:01.00",
            TimecodeValue::HalfFrame => "00:00:00:00.50",
            TimecodeValue::QuarterFrame => "00:00:00:00.25",
            TimecodeValue::SubFrame => "00:00:00:00.01",
        }
        .to_string(),
        GridValue::FeetFrames(value) => match value {
            FeetFramesValue::Foot => "1+00",
            FeetFramesValue::Frame => "0+01",
            FeetFramesValue::QuarterFrame => "0+00.25",
            FeetFramesValue::SubFrame => "0+00.01",
        }
        .to_string(),
        GridValue::Samples(samples) => samples.to_string(),
    }
}

/// Draws a musical duration and its optional dotted or triplet modifier.
fn draw_note_value_icon(painter: &Painter, rect: Rect, value: NoteValue, dotted: bool, triplet: bool, color: Color32) {
    let stroke = Stroke::new(1.2, color);
    let head = pos2(rect.min.x + 4.0, rect.max.y - 3.5);
    if value == NoteValue::Bar {
        painter.line_segment([pos2(rect.min.x + 2.0, rect.min.y + 2.0), pos2(rect.min.x + 2.0, rect.max.y - 2.0)], stroke);
        painter.line_segment([pos2(rect.min.x + 5.0, rect.min.y + 2.0), pos2(rect.min.x + 5.0, rect.max.y - 2.0)], stroke);
        painter.line_segment([pos2(rect.min.x + 2.0, rect.min.y + 3.0), pos2(rect.min.x + 10.0, rect.min.y + 3.0)], stroke);
    } else {
        let hollow = matches!(value, NoteValue::Whole | NoteValue::Half);
        if hollow {
            painter.circle_stroke(head, 2.2, stroke);
        } else {
            painter.circle_filled(head, 2.2, color);
        }
        if value != NoteValue::Whole {
            let stem_x = head.x + 2.0;
            painter.line_segment([pos2(stem_x, head.y), pos2(stem_x, rect.min.y + 2.0)], stroke);
            let flags = match value {
                NoteValue::Eighth => 1,
                NoteValue::Sixteenth => 2,
                NoteValue::ThirtySecond => 3,
                NoteValue::SixtyFourth => 4,
                _ => 0,
            };
            for flag in 0..flags {
                let y = rect.min.y + 2.0 + flag as f32 * 2.0;
                painter.line_segment([pos2(stem_x, y), pos2(stem_x + 4.0, y + 2.5)], stroke);
            }
        }
    }
    if dotted {
        painter.circle_filled(pos2(rect.max.x - 1.5, head.y), 1.0, color);
    }
    if triplet {
        painter.text(pos2(rect.min.x, rect.min.y), Align2::LEFT_TOP, "3", regular(7.0), color);
    }
}

/// Shows the complete Grid or Nudge increment, scale, and follow-mode menu.
fn value_menu(app: &mut SoundApp, resp: &egui::Response, cmd: &str, current: GridValue, follow_main: bool, clips_markers: bool, allow_clips: bool) {
    egui::Popup::menu(resp).show(|ui| {
        ui.set_min_width(210.0);
        match current.scale() {
            GridScale::BarsBeats => {
                let selected = match current {
                    GridValue::Note { value, .. } => value,
                    _ => NoteValue::Sixteenth,
                };
                let suffix = match current {
                    GridValue::Note { dotted: true, .. } => ".",
                    GridValue::Note { triplet: true, .. } => "t",
                    _ => "",
                };
                for value in NoteValue::ALL {
                    let id = match value {
                        NoteValue::Bar => "1 bar",
                        NoteValue::Whole => "whole",
                        NoteValue::Half => "1/2",
                        NoteValue::Quarter => "1/4",
                        NoteValue::Eighth => "1/8",
                        NoteValue::Sixteenth => "1/16",
                        NoteValue::ThirtySecond => "1/32",
                        NoteValue::SixtyFourth => "1/64",
                    };
                    menu_note_value(ui, app, cmd, selected == value, value, json!(format!("{id}{suffix}")));
                }
                ui.separator();
                let (value, dotted, triplet) = match current {
                    GridValue::Note { value, dotted, triplet } => (value, dotted, triplet),
                    _ => (NoteValue::Sixteenth, false, false),
                };
                let base = match value {
                    NoteValue::Bar => "1 bar",
                    NoteValue::Whole => "whole",
                    NoteValue::Half => "1/2",
                    NoteValue::Quarter => "1/4",
                    NoteValue::Eighth => "1/8",
                    NoteValue::Sixteenth => "1/16",
                    NoteValue::ThirtySecond => "1/32",
                    NoteValue::SixtyFourth => "1/64",
                };
                menu_modifier(ui, app, cmd, dotted, "Dotted", "·", json!(if dotted { base.to_string() } else { format!("{base}.") }));
                menu_modifier(ui, app, cmd, triplet, "Triplet", "3", json!(if triplet { base.to_string() } else { format!("{base}t") }));
            }
            GridScale::MinSecs => {
                for seconds in [1.0, 0.5, 0.1, 0.01, 0.001] {
                    let value = GridValue::Seconds(seconds);
                    menu_value(ui, app, cmd, current == value, &value.label(), json!({"seconds": seconds}));
                }
            }
            GridScale::Timecode => {
                for value in TimecodeValue::ALL {
                    let selected = current == GridValue::Timecode(value)
                        || matches!(
                            (current, value),
                            (GridValue::Frames(5), TimecodeValue::FiveFrames) | (GridValue::Frames(1), TimecodeValue::Frame)
                        );
                    menu_value(ui, app, cmd, selected, value.label(), json!({"timecode": value.id()}));
                }
            }
            GridScale::FeetFrames => {
                for value in FeetFramesValue::ALL {
                    menu_value(ui, app, cmd, current == GridValue::FeetFrames(value), value.label(), json!({"feet_frames": value.id()}));
                }
            }
            GridScale::Samples => {
                for samples in [10_000, 1_000, 100, 10, 2, 1] {
                    let value = GridValue::Samples(samples);
                    menu_value(ui, app, cmd, current == value, &value.label(), json!({"samples": samples}));
                }
            }
            GridScale::ClipsMarkers => {}
        }
        ui.separator();
        for scale in GridScale::TIME {
            let selected = !clips_markers && current.scale() == scale;
            if ui.selectable_label(selected, crate::localization::text(scale.label())).clicked() {
                let _ = app.run(cmd, json!({"format": scale.id(), "follow_main": false}));
                ui.close();
            }
        }
        if allow_clips && ui.selectable_label(clips_markers, crate::localization::text(GridScale::ClipsMarkers.label())).clicked() {
            let _ = app.run(cmd, json!({"format": GridScale::ClipsMarkers.id(), "follow_main": false}));
            ui.close();
        }
        ui.separator();
        if ui.selectable_label(follow_main, crate::localization::text("Follow Main Time Scale")).clicked() {
            let _ = app.run(cmd, json!({"follow_main": !follow_main}));
            ui.close();
        }
    });
}

/// Adds one text menu value and dispatches its command when selected.
fn menu_value(ui: &mut Ui, app: &mut SoundApp, cmd: &str, selected: bool, label: &str, value: serde_json::Value) {
    if ui.selectable_label(selected, crate::localization::text(label)).clicked() {
        let _ = app.run(cmd, json!({"value": value}));
        ui.close();
    }
}

/// Adds one musical value with its duration symbol.
fn menu_note_value(ui: &mut Ui, app: &mut SoundApp, cmd: &str, selected: bool, note: NoteValue, value: serde_json::Value) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        draw_note_value_icon(ui.painter(), rect, note, false, false, ui.visuals().text_color());
        menu_value(ui, app, cmd, selected, note.label(), value);
    });
}

/// Adds a dotted or triplet modifier with its compact symbol.
fn menu_modifier(ui: &mut Ui, app: &mut SoundApp, cmd: &str, selected: bool, label: &str, symbol: &str, value: serde_json::Value) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, symbol, regular(11.0), ui.visuals().text_color());
        menu_value(ui, app, cmd, selected, label, value);
    });
}

/// The tempo in effect at the playhead, right-aligned at `right`: drag it (Shift for fine steps),
/// or click and type.
fn tempo_value(app: &mut SoundApp, ui: &mut Ui, right: f32, y: f32, bpm: f64) {
    let t = Tokens::current();
    let w = ui.painter().layout_no_wrap(format!("{bpm:.4}"), mono(13.0), t.lcd_text).size().x;
    let rect = Rect::from_min_max(pos2(right - w - 6.0, y - 9.0), pos2(right + 2.0, y + 9.0));
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    c.style_mut().override_font_id = Some(mono(13.0));
    let v = c.visuals_mut();
    v.override_text_color = Some(t.lcd_text);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
        w.weak_bg_fill = Color32::TRANSPARENT;
        w.bg_stroke = Stroke::NONE;
    }
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, t.lcd_divider);
    let mut value = bpm;
    let resp = c
        .add_sized(rect.size(), egui::DragValue::new(&mut value).speed(0.1).range(5.0..=1000.0).fixed_decimals(4))
        .accessible_name(crate::localization::text("Tempo (BPM)"));
    if resp.changed() {
        let s = app.engine.session();
        let tick = s.tempo.samples_to_ticks(app.position(), s.sample_rate);
        let event = s.tempo.tempos().iter().rev().find(|e| e.tick <= tick).map_or(0, |e| e.tick);
        let at = s.tempo.tick_to_samples(event, s.sample_rate);
        let _ = app.engine.execute_merged("event.tempo", &json!({"bpm": value, "at": at}), "toolbar_tempo");
    }
    if resp.drag_stopped() || resp.lost_focus() {
        app.engine.end_merge();
    }
    resp.on_hover_text(crate::localization::text("Drag to change the tempo (Shift: fine steps), or click to type it"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Services;
    use egui_kittest::{Harness, kittest::Queryable};

    /// Builds a compact Grid/Nudge toolbar test harness.
    fn harness() -> Harness<'static, SoundApp> {
        let app = SoundApp::new(soundcraft_engine::Engine::default(), None, Services::default());
        let mut harness = Harness::builder().with_size(vec2(700.0, 700.0)).build_ui_state(
            |ui, app: &mut SoundApp| {
                let edit = &app.engine.session().edit;
                let (grid, grid_follow, clips, nudge, nudge_follow) =
                    (edit.grid, edit.grid_follow_main, edit.grid_clips_markers, edit.nudge, edit.nudge_follow_main);
                let grid_anchor = ui.button("Grid menu");
                value_menu(app, &grid_anchor, "view.grid", grid, grid_follow, clips, true);
                let nudge_anchor = ui.button("Nudge menu");
                value_menu(app, &nudge_anchor, "view.nudge", nudge, nudge_follow, false, false);
            },
            app,
        );
        harness.run_steps(3);
        harness
    }

    /// Opens a toolbar value menu and lets the popup settle.
    fn open(harness: &mut Harness<SoundApp>, label: &str) {
        harness.get_by_label(label).click();
        harness.run_steps(3);
    }

    /// Compact values use their corresponding counter formats and symbols.
    #[test]
    fn compact_grid_values_use_their_counter_formats() {
        let session = Session::default();
        let note = |value, dotted, triplet| GridValue::Note { value, dotted, triplet };
        assert_eq!(compact_grid_label(&session, note(NoteValue::Quarter, false, false)), "0|1|000");
        assert_eq!(compact_grid_label(&session, note(NoteValue::Eighth, false, true)), "0|0|320");
        assert_eq!(compact_grid_label(&session, GridValue::Seconds(0.001)), "0:00.001");
        assert_eq!(compact_grid_label(&session, GridValue::Timecode(TimecodeValue::Second)), "00:00:01:00.00");
        assert_eq!(compact_grid_label(&session, GridValue::Timecode(TimecodeValue::QuarterFrame)), "00:00:00:00.25");
        assert_eq!(compact_grid_label(&session, GridValue::FeetFrames(FeetFramesValue::Foot)), "1+00");
        assert_eq!(compact_grid_label(&session, GridValue::Samples(10_000)), "10000");
    }

    /// The Grid menu exposes every scale and retains its numeric value in Clips/Markers mode.
    #[test]
    fn grid_menu_exposes_each_scale_and_keeps_the_increment_in_clips_markers_mode() {
        let mut harness = harness();
        open(&mut harness, "Grid menu");
        for label in ["Bars|Beats", "Min:Secs", "Timecode", "Feet+Frames", "Samples", "Clips/Markers", "Follow Main Time Scale"] {
            let _ = harness.get_by_label(label);
        }
        for label in ["1 bar", "Whole note", "1/2 note", "1/4 note", "1/8 note", "1/16 note", "1/32 note", "1/64 note", "Dotted", "Triplet"] {
            let _ = harness.get_by_label(label);
        }

        harness.get_by_label("Timecode").click();
        harness.run_steps(3);
        open(&mut harness, "Grid menu");
        for label in ["1 second", "5 frames", "1 frame", "1/2 frame", "1/4 frame", "1 subframe"] {
            let _ = harness.get_by_label(label);
        }
        harness.get_by_label("1/4 frame").click();
        harness.run_steps(3);
        open(&mut harness, "Grid menu");
        harness.get_by_label("Clips/Markers").click();
        harness.run_steps(3);
        let edit = &harness.state().engine.session().edit;
        assert_eq!(edit.grid, GridValue::Timecode(TimecodeValue::QuarterFrame));
        assert!(edit.grid_clips_markers);
        open(&mut harness, "Grid menu");
        harness.get_by_label("1/2 frame").click();
        harness.run_steps(3);
        let edit = &harness.state().engine.session().edit;
        assert_eq!(edit.grid, GridValue::Timecode(TimecodeValue::HalfFrame));
        assert!(!edit.grid_clips_markers);
    }

    /// Selecting another musical increment preserves the active dotted or triplet modifier.
    #[test]
    fn note_menu_keeps_the_current_modifier_when_changing_value() {
        let mut harness = harness();
        harness.state_mut().run("view.grid", json!({"value": "1/8t"})).unwrap();
        harness.run_steps(3);
        open(&mut harness, "Grid menu");
        harness.get_by_label("1/16 note").click();
        harness.run_steps(3);
        assert_eq!(harness.state().engine.session().edit.grid, GridValue::Note { value: NoteValue::Sixteenth, dotted: false, triplet: true });
        open(&mut harness, "Grid menu");
        harness.get_by_label("Whole note").click();
        harness.run_steps(3);
        assert_eq!(harness.state().engine.session().edit.grid, GridValue::Note { value: NoteValue::Whole, dotted: false, triplet: true });
    }

    /// The Nudge menu exposes every numeric scale without the Grid-only Clips/Markers mode.
    #[test]
    fn nudge_menu_has_every_numeric_scale_but_no_clips_markers_mode() {
        let mut harness = harness();
        open(&mut harness, "Nudge menu");
        for label in ["Bars|Beats", "Min:Secs", "Timecode", "Feet+Frames", "Samples", "Follow Main Time Scale"] {
            let _ = harness.get_by_label(label);
        }
        assert_eq!(harness.query_all_by_label("Clips/Markers").count(), 0);
        harness.get_by_label("Samples").click();
        harness.run_steps(3);
        open(&mut harness, "Nudge menu");
        for label in ["10000 samples", "1000 samples", "100 samples", "10 samples", "2 samples", "1 sample"] {
            let _ = harness.get_by_label(label);
        }
    }

    /// #1262: the two link toggles differ only by their icon, so each option toggle needs its own.
    #[test]
    fn option_toggles_have_distinct_icons() {
        let toggles = option_toggles(&EditState::default());
        let timeline = toggles.iter().find(|t| t.0 == "options.link_timeline_edit").unwrap();
        let track = toggles.iter().find(|t| t.0 == "options.link_track_edit").unwrap();
        assert_ne!(timeline.1, track.1, "the timeline and track links need different icons");
        let mut icons: Vec<&str> = toggles.iter().map(|t| t.1).collect();
        icons.sort_unstable();
        icons.dedup();
        assert_eq!(icons.len(), toggles.len(), "every option toggle needs its own icon");
    }
}
