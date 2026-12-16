//! Logic-style Tracks Area Local Bar: `+` Add Track, local Edit / Functions / View menus,
//! Automation & Pitch/Time toggles, Tool & Snap selectors, and horizontal zoom controls.

use super::{Align2, Color32, CornerRadius, Rect, Sense, SoundApp, Stroke, StrokeKind, Tokens, Tool, Ui, json, pos2, regular, vec2};
use crate::icons;
use soundcraft_model::{AutoParam, EditMode};

/// Height of the Tracks Area Local Bar above the rulers and track headers.
pub(super) const LOCAL_BAR_H: f32 = 26.0;

/// Draw the Tracks Area Local Bar inside `bar`.
pub(super) fn show(app: &mut SoundApp, ui: &mut Ui, bar: Rect) {
    let t = Tokens::current();
    ui.painter().rect_filled(bar, 0.0, t.panel_bg2);
    ui.painter().line_segment([pos2(bar.min.x, bar.max.y - 0.5), pos2(bar.max.x, bar.max.y - 0.5)], Stroke::new(1.0, t.border));

    let mut child =
        ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(6.0, 2.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    child.spacing_mut().item_spacing.x = 4.0;

    // Left: + Add Track button.
    if local_icon_btn(&mut child, vec2(22.0, 20.0), "plus", false, t.accent, "New Track (Cmd+Shift+N)").clicked() {
        let _ = app.dialogs.open_for_command(&app.engine, "track.new");
    }

    local_divider(&mut child);
    edit_menu(app, &mut child);
    functions_menu(app, &mut child);
    view_menu(app, &mut child);
    local_divider(&mut child);
    automation_toggle(app, &mut child);
    pitch_time_toggle(app, &mut child);

    // Right-aligned controls: Fade Tool, Tool, Snap (Edit Mode), Zoom.
    child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        zoom_controls(app, ui);
        local_divider(ui);
        snap_selector(app, ui);
        tool_selector(app, ui);
        fade_tool_button(app, ui);
    });
}

fn local_divider(ui: &mut Ui) {
    let t = Tokens::current();
    let (r, _) = ui.allocate_exact_size(vec2(6.0, 16.0), Sense::hover());
    ui.painter().line_segment([pos2(r.center().x, r.min.y + 1.0), pos2(r.center().x, r.max.y - 1.0)], Stroke::new(1.0, t.border_light));
}

fn local_icon_btn(ui: &mut Ui, size: egui::Vec2, icon: &str, active: bool, active_fill: Color32, tip: &str) -> egui::Response {
    let t = Tokens::current();
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if active {
        active_fill
    } else if resp.hovered() {
        t.button_hi
    } else {
        t.button
    };
    ui.painter().rect(r, CornerRadius::same(3), fill, Stroke::new(1.0, t.button_border), StrokeKind::Inside);
    let fg = if active { Color32::WHITE } else { t.text };
    icons::draw(ui.painter(), r.shrink(4.0), icon, fg);
    let label = crate::localization::text(tip);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
    resp.on_hover_text(label)
}

fn local_menu_pill(ui: &mut Ui, label: &str) -> egui::Response {
    let t = Tokens::current();
    let txt = crate::localization::text(label);
    let w = ui.painter().layout_no_wrap(txt.to_string(), regular(10.5), t.text).size().x + 18.0;
    let (r, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::click());
    let fill = if resp.hovered() { t.button_hi } else { Color32::TRANSPARENT };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect(r, CornerRadius::same(3), fill, Stroke::new(1.0, t.border_light), StrokeKind::Inside);
    }
    ui.painter().text(pos2(r.min.x + 5.0, r.center().y), Align2::LEFT_CENTER, txt, regular(10.5), t.text);
    icons::draw(ui.painter(), Rect::from_center_size(pos2(r.max.x - 6.0, r.center().y), vec2(7.0, 7.0)), "triangle_down", t.text_dim);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, txt));
    resp
}

fn edit_menu(app: &mut SoundApp, ui: &mut Ui) {
    let resp = local_menu_pill(ui, "Edit");
    egui::Popup::menu(&resp).show(|ui| {
        for (label, cmd) in [
            ("Undo", "edit.undo"),
            ("Redo", "edit.redo"),
            ("Cut", "edit.cut"),
            ("Copy", "edit.copy"),
            ("Paste", "edit.paste"),
            ("Split at Playhead", "edit.separate"),
            ("Duplicate", "edit.duplicate"),
            ("Delete", "edit.clear"),
        ] {
            if ui.button(crate::localization::text(label)).clicked() {
                let _ = app.run(cmd, json!({}));
                ui.close();
            }
        }
    });
}

fn functions_menu(app: &mut SoundApp, ui: &mut Ui) {
    let resp = local_menu_pill(ui, "Functions");
    egui::Popup::menu(&resp).show(|ui| {
        if ui.button(crate::localization::text("Consolidate Clips")).clicked() {
            let _ = app.run("edit.consolidate", json!({}));
            ui.close();
        }
        if ui.button(crate::localization::text("Strip Silence…")).clicked() {
            crate::menus::invoke_menu(app, "edit.strip_silence", "Edit > Strip Silence");
            ui.close();
        }
        for (label, cmd) in [("Select All", "edit.select_all"), ("Deselect All", "edit.select_none")] {
            if ui.button(crate::localization::text(label)).clicked() {
                let _ = app.run(cmd, json!({}));
                ui.close();
            }
        }
    });
}

fn view_menu(app: &mut SoundApp, ui: &mut Ui) {
    let resp = local_menu_pill(ui, "View");
    let grid_on = app.engine.session().edit.grid_lines;
    egui::Popup::menu(&resp).show(|ui| {
        if ui.selectable_label(grid_on, crate::localization::text("Grid Lines")).clicked() {
            let _ = app.run("view.grid_lines", json!({}));
            ui.close();
        }
        ui.separator();
        for (label, pts) in [("Compact Track Height", 44.0), ("Medium Track Height", 66.0), ("Large Track Height", 98.0)] {
            if ui.button(crate::localization::text(label)).clicked() {
                let ids: Vec<u64> = app.engine.session().tracks.iter().map(|tr| tr.id.0).collect();
                let _ = app.run("track.height", json!({"tracks": ids, "height": pts}));
                ui.close();
            }
        }
    });
}

/// Toggle automation lane visibility on selected tracks (or all tracks if none selected).
fn automation_toggle(app: &mut SoundApp, ui: &mut Ui) {
    let t = Tokens::current();
    let showing = {
        let s = app.engine.session();
        let targets: Vec<_> = if s.edit.selected_tracks.is_empty() {
            s.tracks.iter().collect()
        } else {
            s.edit.selected_tracks.iter().filter_map(|id| s.track(*id)).collect()
        };
        targets.iter().any(|tr| AutoParam::parse(&tr.view).is_some())
    };
    let (r, resp) = ui.allocate_exact_size(vec2(24.0, 20.0), Sense::click());
    let fill = if showing {
        t.transport_cycle_on
    } else if resp.hovered() {
        t.button_hi
    } else {
        t.button
    };
    ui.painter().rect(r, CornerRadius::same(3), fill, Stroke::new(1.0, t.button_border), StrokeKind::Inside);
    let fg = if showing { t.text_dark } else { t.text };
    let (p0, p1, p2) = (pos2(r.min.x + 5.0, r.max.y - 5.0), pos2(r.center().x, r.min.y + 6.0), pos2(r.max.x - 5.0, r.max.y - 7.0));
    ui.painter().line_segment([p0, p1], Stroke::new(1.4, fg));
    ui.painter().line_segment([p1, p2], Stroke::new(1.4, fg));
    ui.painter().circle_filled(p0, 1.8, fg);
    ui.painter().circle_filled(p1, 1.8, fg);
    ui.painter().circle_filled(p2, 1.8, fg);
    let tip = crate::localization::text("Show / Hide Track Automation (A)");
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, showing, tip));
    if resp.on_hover_text(tip).clicked() {
        let targets: Vec<(u64, bool)> = {
            let s = app.engine.session();
            let list: Vec<_> = if s.edit.selected_tracks.is_empty() {
                s.tracks.iter().filter(|tr| tr.kind.has_playlist()).collect()
            } else {
                s.edit.selected_tracks.iter().filter_map(|id| s.track(*id)).filter(|tr| tr.kind.has_playlist()).collect()
            };
            list.into_iter().map(|tr| (tr.id.0, tr.kind.is_midi())).collect()
        };
        for (id, is_midi) in targets {
            let view = if showing { if is_midi { "notes" } else { "waveform" } } else { "volume" };
            let _ = app.run("track.view", json!({"track": id, "view": view}));
        }
    }
}

/// Quick toggle for the lower editor pane (MIDI / Pitch & Time).
fn pitch_time_toggle(app: &mut SoundApp, ui: &mut Ui) {
    let t = Tokens::current();
    let on = app.ui.show_midi_editor;
    if local_icon_btn(ui, vec2(24.0, 20.0), "wave", on, t.accent, "Toggle Pitch & Time / MIDI Editor").clicked() {
        let _ = app.run("window.midi_editor", json!({}));
    }
}

/// Dedicated Fade Tool toggle button (diagonal fade line with endpoint dots).
fn fade_tool_button(app: &mut SoundApp, ui: &mut Ui) {
    let t = Tokens::current();
    let active = app.ui.fade_tool;
    let (r, resp) = ui.allocate_exact_size(vec2(26.0, 20.0), Sense::click());
    let fill = if active {
        t.accent
    } else if resp.hovered() {
        t.button_hi
    } else {
        t.button
    };
    ui.painter().rect(r, CornerRadius::same(3), fill, Stroke::new(1.0, t.button_border), StrokeKind::Inside);
    let fg = if active { Color32::WHITE } else { t.text };
    let p0 = pos2(r.min.x + 7.0, r.min.y + 5.5);
    let p1 = pos2(r.max.x - 7.0, r.max.y - 5.5);
    ui.painter().line_segment([p0, p1], Stroke::new(1.5, fg));
    ui.painter().circle_filled(p0, 2.0, fg);
    ui.painter().circle_filled(p1, 2.0, fg);
    let tip = crate::localization::text("Fade Tool — Drag clip edge to set fade length, drag inside fade to bend curve (double-click to flatten)");
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, tip));
    if resp.on_hover_text(tip).clicked() {
        app.ui.fade_tool = !app.ui.fade_tool;
    }
}

/// Right-side Tool selector pill.
fn tool_selector(app: &mut SoundApp, ui: &mut Ui) {
    let t = Tokens::current();
    let cur = app.engine.session().edit.tool;
    let tool_name = if app.ui.fade_tool { "Fade" } else { cur.label() };
    let label = format!("{}: {}", crate::localization::text("Tool"), crate::localization::text(tool_name));
    let w = ui.painter().layout_no_wrap(label.clone(), regular(10.0), t.text).size().x + 20.0;
    let (r, resp) = ui.allocate_exact_size(vec2(w.max(76.0), 20.0), Sense::click());
    let fill = if resp.hovered() { t.button_hi } else { t.button };
    ui.painter().rect(r, CornerRadius::same(3), fill, Stroke::new(1.0, t.button_border), StrokeKind::Inside);
    ui.painter().text(pos2(r.min.x + 6.0, r.center().y), Align2::LEFT_CENTER, &label, regular(10.0), t.text);
    icons::draw(ui.painter(), Rect::from_center_size(pos2(r.max.x - 7.0, r.center().y), vec2(7.0, 7.0)), "triangle_down", t.text_dim);
    egui::Popup::menu(&resp).show(|ui| {
        for tool in [Tool::Smart, Tool::Selector, Tool::Grabber, Tool::Trim, Tool::Zoom, Tool::Scrubber, Tool::Pencil] {
            if ui.selectable_label(!app.ui.fade_tool && cur == tool, crate::localization::text(tool.label())).clicked() {
                app.ui.fade_tool = false;
                let _ = app.run("edit.tool", json!({"tool": tool.id()}));
                ui.close();
            }
        }
        ui.separator();
        if ui.selectable_label(app.ui.fade_tool, crate::localization::text("Fade")).clicked() {
            app.ui.fade_tool = true;
            ui.close();
        }
    });
}

/// Right-side Snap / Edit Mode selector pill.
fn snap_selector(app: &mut SoundApp, ui: &mut Ui) {
    let t = Tokens::current();
    let cur = app.engine.session().edit.edit_mode;
    let name = match cur {
        EditMode::Grid => "Grid",
        EditMode::GridRelative => "Rel Grid",
        EditMode::Slip => "Slip",
        EditMode::Spot => "Spot",
        EditMode::Shuffle => "Shuffle",
    };
    let label = format!("{}: {}", crate::localization::text("Snap"), crate::localization::text(name));
    let w = ui.painter().layout_no_wrap(label.clone(), regular(10.0), t.text).size().x + 20.0;
    let (r, resp) = ui.allocate_exact_size(vec2(w.max(78.0), 20.0), Sense::click());
    let fill = if resp.hovered() { t.button_hi } else { t.button };
    ui.painter().rect(r, CornerRadius::same(3), fill, Stroke::new(1.0, t.button_border), StrokeKind::Inside);
    ui.painter().text(pos2(r.min.x + 6.0, r.center().y), Align2::LEFT_CENTER, &label, regular(10.0), t.text);
    icons::draw(ui.painter(), Rect::from_center_size(pos2(r.max.x - 7.0, r.center().y), vec2(7.0, 7.0)), "triangle_down", t.text_dim);
    egui::Popup::menu(&resp).show(|ui| {
        for (mode, id, title) in [
            (EditMode::Grid, "grid", "Grid"),
            (EditMode::GridRelative, "grid_relative", "Relative Grid"),
            (EditMode::Slip, "slip", "Slip (Free)"),
            (EditMode::Spot, "spot", "Spot"),
            (EditMode::Shuffle, "shuffle", "Shuffle"),
        ] {
            if ui.selectable_label(cur == mode, crate::localization::text(title)).clicked() {
                let _ = app.run("edit.mode", json!({"mode": id}));
                ui.close();
            }
        }
    });
}

/// Compact Zoom buttons on the far right of the Local Bar.
fn zoom_controls(app: &mut SoundApp, ui: &mut Ui) {
    let t = Tokens::current();
    if local_icon_btn(ui, vec2(22.0, 20.0), "zoom", false, t.accent, "Fit Session to Window (Alt+A)").clicked() {
        let w = (ui.ctx().content_rect().width() - 460.0).max(200.0);
        let _ = app.run("view.zoom_fit", json!({"width_px": w}));
    }
    if local_icon_btn(ui, vec2(22.0, 20.0), "plus", false, t.accent, "Zoom In (Cmd+])").clicked() {
        let _ = app.run("view.zoom_in", json!({}));
    }
    if local_icon_btn(ui, vec2(22.0, 20.0), "minus", false, t.accent, "Zoom Out (Cmd+[)").clicked() {
        let _ = app.run("view.zoom_out", json!({}));
    }
}
