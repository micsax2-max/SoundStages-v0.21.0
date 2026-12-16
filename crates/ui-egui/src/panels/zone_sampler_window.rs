//! Sampler Instrument Editor & Front-Panel Controls for `ZoneSampler`.
//!
//! Lets users load multiple audio samples into zones, organize zones into groups (with shared
//! key/velocity ranges, polyphony, exclusive choke classes, and key-down/key-release triggers),
//! visually map zones over a playable keyboard, and save/open reusable `.scinst` instruments.

use crate::SoundApp;
use crate::theme::{Tokens, mono, regular};
use egui::{Align2, Color32, CornerRadius, FontId, Id, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_dsp::{GroupSpec, GroupTrigger, ZoneInstrumentSpec, ZoneSpec};
use soundcraft_model::{Insert, TrackId};
use std::path::Path;

/// Built-in multi-sample instrument plugin id.
pub const ZONE_SAMPLER: &str = "zone_sampler";

const KB_LO: u8 = 0; // C-2
const KB_HI: u8 = 127; // G8

const KS_PALETTE: [Color32; 8] = [
    Color32::from_rgb(228, 72, 72),   // Crimson Red
    Color32::from_rgb(240, 152, 48),  // Amber Orange
    Color32::from_rgb(56, 202, 128),  // Emerald Green
    Color32::from_rgb(48, 198, 236),  // Electric Cyan
    Color32::from_rgb(168, 108, 242), // Violet
    Color32::from_rgb(232, 78, 168),  // Magenta
    Color32::from_rgb(234, 204, 56),  // Gold
    Color32::from_rgb(86, 152, 246),  // Sky Blue
];

fn unique_keyswitches(spec: &ZoneInstrumentSpec) -> Vec<u8> {
    let mut keys: Vec<u8> = spec.groups.iter().filter_map(|g| g.keyswitch).collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

fn keyswitch_color(unique_ks: &[u8], key: u8) -> Color32 {
    let idx = unique_ks.iter().position(|&k| k == key).unwrap_or(0);
    KS_PALETTE[idx % KS_PALETTE.len()]
}

fn rr_base_name(name: &str) -> Option<&str> {
    let trimmed = name.trim_end_matches(|c: char| c.is_ascii_digit());
    if trimmed.len() < name.len() && trimmed.to_ascii_uppercase().ends_with("RR") { Some(trimmed) } else { None }
}

fn sync_keyswitch_to_rr_siblings(spec: &mut ZoneInstrumentSpec, group_idx: usize, ks: Option<u8>) {
    let Some(src) = spec.groups.get(group_idx) else { return };
    let chain = src.rr_chain;
    let base = rr_base_name(&src.name).map(str::to_ascii_lowercase);
    for (i, g) in spec.groups.iter_mut().enumerate() {
        if i == group_idx {
            g.keyswitch = ks;
            continue;
        }
        let same_chain = chain > 0 && g.rr_chain == chain;
        let same_name = base.as_ref().is_some_and(|b| rr_base_name(&g.name).is_some_and(|gb| gb.eq_ignore_ascii_case(b)));
        if same_chain || same_name {
            g.keyswitch = ks;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum EditorTab {
    #[default]
    Library,
    Zones,
    Groups,
    Modulation,
    Script,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum GroupFilter {
    #[default]
    All,
    Ungrouped,
    Group(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragEdge {
    Left,
    Right,
    Top,
    Bottom,
    Move { start_key: u8, start_vel: u8, orig_lo: u8, orig_hi: u8, orig_root: u8, orig_vel_lo: u8, orig_vel_hi: u8 },
}

#[derive(Debug, Clone)]
struct EditorUiState {
    tab: EditorTab,
    filter: GroupFilter,
    show_velocity: bool,
    show_controls: bool,
    selected_zone: Option<usize>,
    selected_group: Option<usize>,
    held_note: Option<u8>,
    held_vel: u8,
    active_keyswitch: Option<u8>,
    drag_edge: Option<(usize, DragEdge)>,
}

impl Default for EditorUiState {
    fn default() -> Self {
        Self {
            tab: EditorTab::Library,
            filter: GroupFilter::All,
            show_velocity: true,
            show_controls: false,
            selected_zone: None,
            selected_group: None,
            held_note: None,
            held_vel: 100,
            active_keyswitch: None,
            drag_edge: None,
        }
    }
}

fn load_ui_state(ctx: &egui::Context, tid: TrackId) -> EditorUiState {
    ctx.data(|d| d.get_temp::<EditorUiState>(Id::unique(("zs_ui", tid.0)))).unwrap_or_default()
}

fn save_ui_state(ctx: &egui::Context, tid: TrackId, st: EditorUiState) {
    ctx.data_mut(|d| d.insert_temp(Id::unique(("zs_ui", tid.0)), st));
}

fn read_spec(ins: &Insert) -> ZoneInstrumentSpec {
    ins.state_bytes().as_deref().and_then(|b| serde_json::from_slice(b).ok()).unwrap_or_default()
}

fn commit_spec(app: &mut SoundApp, tid: TrackId, spec: &ZoneInstrumentSpec) {
    if let Ok(v) = serde_json::to_value(spec) {
        let _ = app.engine.execute_merged("mix.zone_sampler_set_spec", &json!({"track": tid.0, "spec": v}), &format!("zone_sampler_spec:{}", tid.0));
    }
}

fn fmt_note(n: u8) -> String {
    soundcraft_midi::note_name(n.min(127))
}

fn is_black_key(note: u8) -> bool {
    matches!(note % 12, 1 | 3 | 6 | 8 | 10)
}

/// Renders the ZoneSampler window (either the Instrument Editor or Front-Panel Controls).
pub fn show(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, _slot: usize, ins: &Insert) {
    let mut st = load_ui_state(ui.ctx(), tid);
    let mut spec = read_spec(ins);
    let mut dirty = false;

    if let Some(sel) = st.selected_zone
        && sel >= spec.zones.len()
    {
        st.selected_zone = None;
    }
    if let Some(sel) = st.selected_group
        && sel >= spec.groups.len()
    {
        st.selected_group = None;
    }
    if let GroupFilter::Group(g) = st.filter
        && g >= spec.groups.len()
    {
        st.filter = GroupFilter::All;
    }

    top_toolbar(app, ui, tid, &mut st, &mut spec, &mut dirty);
    ui.separator();

    if st.show_controls {
        super::zone_sampler_rack::show_rack(app, ui, tid, ins, st.selected_zone, &mut spec, &mut dirty);
    } else {
        match st.tab {
            EditorTab::Library => {
                if super::zone_sampler_perf::show_performance_view(app, ui, tid, ins, &mut spec, &mut dirty) {
                    st.tab = EditorTab::Zones;
                }
                ui.add_space(4.0);
                let total_w = 834.0;
                let num_keys = usize::from(KB_HI - KB_LO) + 1;
                let key_w = total_w / num_keys as f32;
                piano_keyboard(app, ui, tid, &mut st, &spec, KbGeom { total_w, ruler_w: 0.0, kb_h: 48.0, key_w, num_keys });
            }
            EditorTab::Zones => {
                zones_view(app, ui, tid, &mut st, &mut spec, &mut dirty);
                ui.add_space(4.0);
                keyboard_and_map(app, ui, tid, &mut st, &mut spec, &mut dirty);
            }
            EditorTab::Groups => {
                groups_view(ui, &mut st, &mut spec, &mut dirty);
                ui.add_space(4.0);
                keyboard_and_map(app, ui, tid, &mut st, &mut spec, &mut dirty);
            }
            EditorTab::Modulation => {
                super::zone_sampler_rack::show_rack(app, ui, tid, ins, st.selected_zone, &mut spec, &mut dirty);
                ui.add_space(4.0);
                keyboard_and_map(app, ui, tid, &mut st, &mut spec, &mut dirty);
            }
            EditorTab::Script => {
                super::zone_sampler_rack::show_script_editor(ui, tid, &mut spec, &mut dirty);
                ui.add_space(4.0);
                keyboard_and_map(app, ui, tid, &mut st, &mut spec, &mut dirty);
            }
        }
    }

    if dirty {
        commit_spec(app, tid, &spec);
    }
    save_ui_state(ui.ctx(), tid, st);
}

fn top_toolbar(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, st: &mut EditorUiState, spec: &mut ZoneInstrumentSpec, dirty: &mut bool) {
    let t = Tokens::current();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let seg_btn = |ui: &mut Ui, label: &str, active: bool| {
            let fill = if active { t.accent } else { t.panel_bg };
            let txt = if active { Color32::WHITE } else { t.text };
            ui.add(egui::Button::new(RichText::new(label).size(11.5).color(txt)).fill(fill).corner_radius(3.0))
        };
        if seg_btn(ui, "Library", !st.show_controls && st.tab == EditorTab::Library).clicked() {
            st.tab = EditorTab::Library;
            st.show_controls = false;
        }
        if seg_btn(ui, "Zones", !st.show_controls && st.tab == EditorTab::Zones).clicked() {
            st.tab = EditorTab::Zones;
            st.show_controls = false;
        }
        if seg_btn(ui, "Groups", !st.show_controls && st.tab == EditorTab::Groups).clicked() {
            st.tab = EditorTab::Groups;
            st.show_controls = false;
        }
        if seg_btn(ui, "Mod & Fade", !st.show_controls && st.tab == EditorTab::Modulation).clicked() {
            st.tab = EditorTab::Modulation;
            st.show_controls = false;
        }
        if seg_btn(ui, "Script (NKSP)", !st.show_controls && st.tab == EditorTab::Script).clicked() {
            st.tab = EditorTab::Script;
            st.show_controls = false;
        }

        ui.add_space(4.0);
        ui.menu_button("Instrument", |ui| instrument_menu(app, ui, tid, st, spec, dirty));
        ui.menu_button("Edit", |ui| edit_menu(ui, st, spec, dirty));
        ui.menu_button("Zone", |ui| zone_menu(app, ui, tid, st, spec, dirty));
        ui.menu_button("Group", |ui| group_menu(ui, st, spec, dirty));

        ui.add_space(4.0);
        if seg_btn(ui, "Show Velocity", st.show_velocity).clicked() {
            st.show_velocity = !st.show_velocity;
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let toggle_label = if st.show_controls { "Edit Instrument" } else { "ZoneSampler" };
            if seg_btn(ui, toggle_label, st.show_controls).clicked() {
                st.show_controls = !st.show_controls;
            }
            ui.label(RichText::new(&spec.name).size(11.5).color(t.text_dim));
        });
    });
}

fn instrument_menu(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, st: &mut EditorUiState, spec: &mut ZoneInstrumentSpec, dirty: &mut bool) {
    if ui.button("New").clicked() {
        *spec = ZoneInstrumentSpec::default();
        st.selected_zone = None;
        st.selected_group = None;
        st.filter = GroupFilter::All;
        *dirty = true;
        ui.close();
    }
    let can_open = app.services.pick_open.is_some();
    if ui.add_enabled(can_open, egui::Button::new("Open Instrument…")).clicked()
        && let Some(pick) = &app.services.pick_open
        && let Some(path) = pick("mix.zone_sampler_open_instrument", &["scinst", "scinstz", "zip", "json"])
    {
        if let Ok(p) = crate::dialogs::unicode(&path) {
            let _ = app.run("mix.zone_sampler_open_instrument", json!({"track": tid.0, "path": p}));
        }
        ui.close();
    }
    if ui.add_enabled(can_open, egui::Button::new("Import .nki…")).clicked()
        && let Some(pick) = &app.services.pick_open
        && let Some(path) = pick("mix.zone_sampler_import_nki", &["nki"])
    {
        if let Ok(p) = crate::dialogs::unicode(&path) {
            let _ = app.run("mix.zone_sampler_import_nki", json!({"track": tid.0, "path": p}));
        }
        ui.close();
    }
    let can_save = app.services.pick_save.is_some();
    if ui.add_enabled(can_save, egui::Button::new("Save Package As…")).clicked()
        && let Some(pick) = &app.services.pick_save
        && let Some(path) = pick("mix.zone_sampler_save_instrument", Path::new(&format!("{}.scinst", spec.name)))
    {
        if let Ok(p) = crate::dialogs::unicode(&path) {
            let _ = app.run("mix.zone_sampler_save_instrument", json!({"track": tid.0, "path": p}));
        }
        ui.close();
    }
    ui.separator();
    if ui.button("Load Demo Kit & Keys").clicked() {
        let _ = app.run("mix.zone_sampler_load_demo_kit", json!({"track": tid.0}));
        st.filter = GroupFilter::All;
        st.selected_zone = Some(0);
        ui.close();
    }
}

fn edit_menu(ui: &mut Ui, st: &mut EditorUiState, spec: &mut ZoneInstrumentSpec, dirty: &mut bool) {
    if ui.add_enabled(st.selected_zone.is_some(), egui::Button::new("Duplicate Selected Zone")).clicked()
        && let Some(idx) = st.selected_zone
        && let Some(mut z) = spec.zones.get(idx).cloned()
    {
        z.name = format!("Zone #{}", spec.zones.len() + 1);
        spec.zones.push(z);
        st.selected_zone = Some(spec.zones.len() - 1);
        *dirty = true;
        ui.close();
    }
    if ui.add_enabled(st.selected_zone.is_some(), egui::Button::new("Delete Selected Zone")).clicked()
        && let Some(idx) = st.selected_zone
        && idx < spec.zones.len()
    {
        spec.zones.remove(idx);
        st.selected_zone = None;
        *dirty = true;
        ui.close();
    }
    ui.separator();
    if ui.button("Auto-Map Chromatically from C1").clicked() {
        for (i, z) in spec.zones.iter_mut().enumerate() {
            let k = (36u8).saturating_add(i as u8).min(127);
            z.root_key = k;
            z.key_lo = k;
            z.key_hi = k;
        }
        *dirty = true;
        ui.close();
    }
    if ui.button("Auto-Map Chromatically from C3").clicked() {
        for (i, z) in spec.zones.iter_mut().enumerate() {
            let k = (60u8).saturating_add(i as u8).min(127);
            z.root_key = k;
            z.key_lo = k;
            z.key_hi = k;
        }
        *dirty = true;
        ui.close();
    }
    if ui.add_enabled(st.selected_zone.is_some(), egui::Button::new("Span Full Keyboard (Selected)")).clicked()
        && let Some(idx) = st.selected_zone
        && let Some(z) = spec.zones.get_mut(idx)
    {
        z.key_lo = 0;
        z.key_hi = 127;
        *dirty = true;
        ui.close();
    }
    if ui.button("Auto-Split Velocity Layers (Same Key)").clicked() {
        auto_split_velocities(spec, st.selected_zone);
        st.show_velocity = true;
        *dirty = true;
        ui.close();
    }
}

fn auto_split_velocities(spec: &mut ZoneInstrumentSpec, selected: Option<usize>) {
    let target = selected.and_then(|i| spec.zones.get(i)).map(|z| (z.group, z.key_lo, z.key_hi));
    let mut keys: Vec<(Option<usize>, u8, u8)> = Vec::new();
    if let Some(r) = target {
        keys.push(r);
    } else {
        for z in &spec.zones {
            let r = (z.group, z.key_lo, z.key_hi);
            if !keys.contains(&r) {
                keys.push(r);
            }
        }
    }
    for (grp, lo_k, hi_k) in keys {
        let idxs: Vec<usize> =
            spec.zones.iter().enumerate().filter(|(_, z)| z.group == grp && z.key_lo == lo_k && z.key_hi == hi_k).map(|(i, _)| i).collect();
        let n = idxs.len();
        if n <= 1 {
            continue;
        }
        for (layer, zi) in idxs.into_iter().enumerate() {
            let lo = if layer == 0 { 0 } else { ((layer * 128) / n).min(127) as u8 };
            let hi = if layer + 1 == n { 127 } else { (((layer + 1) * 128) / n).saturating_sub(1).min(127) as u8 };
            spec.zones[zi].vel_lo = lo;
            spec.zones[zi].vel_hi = hi.max(lo);
        }
    }
}

fn pick_and_load_samples(app: &mut SoundApp, tid: TrackId, filter: GroupFilter, stack: Option<(u8, u8, u8)>) {
    let group_val = match filter {
        GroupFilter::Group(g) => json!(g),
        _ => json!(null),
    };
    let paths: Vec<String> = if let Some(pick_many) = &app.services.pick_open_many {
        pick_many("mix.zone_sampler_load_samples").into_iter().filter_map(|p| crate::dialogs::unicode(&p).ok().map(str::to_string)).collect()
    } else if let Some(pick) = &app.services.pick_open
        && let Some(path) = pick("mix.zone_sampler_load_samples", craft_audio::DECODE_EXTENSIONS)
        && let Ok(p) = crate::dialogs::unicode(&path)
    {
        vec![p.to_string()]
    } else {
        Vec::new()
    };
    if paths.is_empty() {
        return;
    }
    let payload = if let Some((root, klo, khi)) = stack {
        json!({"track": tid.0, "paths": paths, "group": group_val, "stack_velocity": true, "root_start": root, "key_lo": klo, "key_hi": khi})
    } else {
        json!({"track": tid.0, "paths": paths, "group": group_val})
    };
    let _ = app.run("mix.zone_sampler_load_samples", payload);
}

fn zone_menu(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, st: &mut EditorUiState, spec: &mut ZoneInstrumentSpec, dirty: &mut bool) {
    let can_pick = app.services.pick_open_many.is_some() || app.services.pick_open.is_some();
    if ui.add_enabled(can_pick, egui::Button::new("Load Multiple Samples (Across Keys)…")).clicked() {
        pick_and_load_samples(app, tid, st.filter, None);
        ui.close();
    }
    let stack_target = st.selected_zone.and_then(|i| spec.zones.get(i)).map_or((48, 48, 48), |z| (z.root_key, z.key_lo, z.key_hi));
    let stack_label = format!("Load Velocity Layers on {}…", fmt_note(stack_target.0));
    if ui.add_enabled(can_pick, egui::Button::new(stack_label)).clicked() {
        st.show_velocity = true;
        pick_and_load_samples(app, tid, st.filter, Some(stack_target));
        ui.close();
    }
    if ui.button("Stack New Velocity Layer on Selected Key").clicked() {
        let (root, klo, khi, grp) = st.selected_zone.and_then(|i| spec.zones.get(i)).map_or_else(
            || {
                let g = match st.filter {
                    GroupFilter::Group(g) => Some(g),
                    _ => None,
                };
                (48, 48, 48, g)
            },
            |z| (z.root_key, z.key_lo, z.key_hi, z.group),
        );
        let n = spec.zones.len() + 1;
        spec.zones.push(ZoneSpec { name: format!("Zone #{n}"), group: grp, root_key: root, key_lo: klo, key_hi: khi, ..ZoneSpec::default() });
        let new_idx = spec.zones.len() - 1;
        st.selected_zone = Some(new_idx);
        st.show_velocity = true;
        auto_split_velocities(spec, Some(new_idx));
        *dirty = true;
        ui.close();
    }
    ui.separator();
    if ui.button("New Zone").clicked() {
        let grp = match st.filter {
            GroupFilter::Group(g) => Some(g),
            _ => None,
        };
        let n = spec.zones.len() + 1;
        spec.zones.push(ZoneSpec { name: format!("Zone #{n}"), group: grp, ..ZoneSpec::default() });
        st.selected_zone = Some(spec.zones.len() - 1);
        *dirty = true;
        ui.close();
    }
    if ui.add_enabled(st.selected_zone.is_some(), egui::Button::new("Delete Zone")).clicked()
        && let Some(idx) = st.selected_zone
        && idx < spec.zones.len()
    {
        spec.zones.remove(idx);
        st.selected_zone = None;
        *dirty = true;
        ui.close();
    }
}

fn add_rr_group(spec: &mut ZoneInstrumentSpec) -> usize {
    let rr_num = spec.groups.iter().filter(|g| g.rr_chain == 1).count() + 1;
    spec.groups.push(GroupSpec { name: format!("GroupRR{rr_num}"), rr_chain: 1, ..GroupSpec::default() });
    spec.groups.len() - 1
}

fn group_menu(ui: &mut Ui, st: &mut EditorUiState, spec: &mut ZoneInstrumentSpec, dirty: &mut bool) {
    if ui.button("New Group").clicked() {
        let n = spec.groups.len() + 1;
        spec.groups.push(GroupSpec { name: format!("Group #{n}"), ..GroupSpec::default() });
        st.selected_group = Some(spec.groups.len() - 1);
        *dirty = true;
        ui.close();
    }
    if ui.button("New Round Robin Group (GroupRR)").clicked() {
        let idx = add_rr_group(spec);
        st.selected_group = Some(idx);
        st.filter = GroupFilter::Group(idx);
        *dirty = true;
        ui.close();
    }
    if ui.add_enabled(st.selected_group.is_some(), egui::Button::new("Delete Group")).clicked()
        && let Some(idx) = st.selected_group
        && idx < spec.groups.len()
    {
        remove_group(spec, idx);
        st.selected_group = None;
        if st.filter == GroupFilter::Group(idx) {
            st.filter = GroupFilter::All;
        }
        *dirty = true;
        ui.close();
    }
}

fn remove_group(spec: &mut ZoneInstrumentSpec, idx: usize) {
    spec.groups.remove(idx);
    for z in &mut spec.zones {
        z.group = match z.group {
            Some(g) if g == idx => None,
            Some(g) if g > idx => Some(g - 1),
            other => other,
        };
    }
}

fn note_drag(ui: &mut Ui, val: &mut u8) -> bool {
    let mut v = i32::from(*val);
    let r = ui.add(egui::DragValue::new(&mut v).range(0..=127).speed(0.25).custom_formatter(|x, _| fmt_note(x.round().clamp(0.0, 127.0) as u8)));
    if r.changed() {
        *val = v.clamp(0, 127) as u8;
        true
    } else {
        false
    }
}

fn zones_view(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, st: &mut EditorUiState, spec: &mut ZoneInstrumentSpec, dirty: &mut bool) {
    let t = Tokens::current();
    let table_h = 250.0;
    ui.horizontal_top(|ui| {
        // Left Group Tree Sidebar
        egui::Frame::new().fill(t.panel_bg).stroke(Stroke::new(1.0, t.border)).corner_radius(3.0).inner_margin(egui::Margin::same(4)).show(
            ui,
            |ui| {
                ui.vertical(|ui| {
                    ui.set_width(124.0);
                    ui.set_min_height(table_h);
                    ui.label(RichText::new("Zones").size(11.0).strong().color(t.text_dim));
                    ui.separator();
                    egui::ScrollArea::vertical().id_salt(("zs_grp_sidebar", tid.0)).max_height(table_h - 46.0).show(ui, |ui| {
                        ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                            let mut row = |label: &str, f: GroupFilter| {
                                let active = st.filter == f;
                                if ui.selectable_label(active, RichText::new(label).size(11.5)).clicked() {
                                    st.filter = f;
                                }
                            };
                            row(&format!("All Zones ({})", spec.zones.len()), GroupFilter::All);
                            let ungrouped = spec.zones.iter().filter(|z| z.group.is_none()).count();
                            row(&format!("Ungrouped ({ungrouped})"), GroupFilter::Ungrouped);
                            let unique_ks = unique_keyswitches(spec);
                            for (gi, g) in spec.groups.iter().enumerate() {
                                let cnt = spec.zones.iter().filter(|z| z.group == Some(gi)).count();
                                let mut lbl =
                                    if g.rr_chain > 0 { format!("{} [RR{}] ({cnt})", g.name, g.rr_chain) } else { format!("{} ({cnt})", g.name) };
                                if let Some(ks) = g.keyswitch {
                                    lbl.push_str(&format!(" · KS {}", fmt_note(ks)));
                                }
                                let active = st.filter == GroupFilter::Group(gi);
                                let txt = if let Some(ks) = g.keyswitch {
                                    RichText::new(&lbl).size(11.0).color(keyswitch_color(&unique_ks, ks))
                                } else {
                                    RichText::new(&lbl).size(11.5)
                                };
                                if ui.selectable_label(active, txt).clicked() {
                                    st.filter = GroupFilter::Group(gi);
                                }
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.small_button("+ Group").clicked() {
                            let n = spec.groups.len() + 1;
                            spec.groups.push(GroupSpec { name: format!("Group #{n}"), ..GroupSpec::default() });
                            st.filter = GroupFilter::Group(spec.groups.len() - 1);
                            *dirty = true;
                        }
                        if ui.small_button("+ RR").on_hover_text("Add a Round Robin group (GroupRR1 -> GroupRR2 -> GroupRR3 -> loops)").clicked() {
                            let idx = add_rr_group(spec);
                            st.selected_group = Some(idx);
                            st.filter = GroupFilter::Group(idx);
                            *dirty = true;
                        }
                    });
                });
            },
        );

        // Main Zones Spreadsheet
        ui.vertical(|ui| {
            let visible: Vec<usize> = spec
                .zones
                .iter()
                .enumerate()
                .filter(|(_, z)| match st.filter {
                    GroupFilter::All => true,
                    GroupFilter::Ungrouped => z.group.is_none(),
                    GroupFilter::Group(g) => z.group == Some(g),
                })
                .map(|(i, _)| i)
                .collect();

            if visible.is_empty() {
                egui::Frame::new()
                    .fill(t.playlist_bg)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(3.0)
                    .inner_margin(egui::Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_min_size(vec2(ui.available_width().max(520.0), table_h));
                        ui.vertical_centered(|ui| {
                            ui.add_space(60.0);
                            ui.label(RichText::new("No sample zones mapped yet.").size(13.0).color(t.text_dim));
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.add_space(120.0);
                                let can_pick = app.services.pick_open_many.is_some() || app.services.pick_open.is_some();
                                if ui.add_enabled(can_pick, egui::Button::new("Load Samples…")).clicked() {
                                    pick_and_load_samples(app, tid, st.filter, None);
                                }
                                if ui.add_enabled(can_pick, egui::Button::new("Load Velocity Layers (C2)…")).clicked() {
                                    st.show_velocity = true;
                                    pick_and_load_samples(app, tid, st.filter, Some((48, 48, 48)));
                                }
                                if ui.button("Load Demo Kit & Keys").clicked() {
                                    let _ = app.run("mix.zone_sampler_load_demo_kit", json!({"track": tid.0}));
                                    st.selected_zone = Some(0);
                                }
                            });
                        });
                    });
                return;
            }

            let group_names: Vec<String> = spec.groups.iter().map(|g| g.name.clone()).collect();
            let mut pick_audio_for: Option<usize> = None;

            egui::ScrollArea::both().id_salt(("zs_zones_tbl", tid.0)).max_height(table_h).show(ui, |ui| {
                egui::Grid::new(("zs_zones_grid", tid.0)).striped(true).spacing([6.0, 3.0]).show(ui, |ui| {
                    zones_header_row(ui, st.show_velocity);
                    for zi in visible {
                        let sel = st.selected_zone == Some(zi);
                        let z = &mut spec.zones[zi];
                        let row_resp = ui.add(egui::TextEdit::singleline(&mut z.name).desired_width(82.0));
                        if row_resp.clicked() || row_resp.gained_focus() {
                            st.selected_zone = Some(zi);
                        }
                        if row_resp.changed() {
                            *dirty = true;
                        }

                        let fname = if z.audio_file.is_empty() { "Load…".to_string() } else { z.audio_file.clone() };
                        let file_btn = ui.add(
                            egui::Button::new(RichText::new(fname).font(mono(10.5)).color(if sel { Color32::WHITE } else { t.text }))
                                .fill(if sel { t.accent.gamma_multiply(0.7) } else { t.panel_bg })
                                .min_size(vec2(105.0, 18.0)),
                        );
                        if file_btn.clicked() {
                            st.selected_zone = Some(zi);
                            pick_audio_for = Some(zi);
                        }

                        if note_drag(ui, &mut z.root_key) {
                            *dirty = true;
                        }
                        if ui.add(egui::DragValue::new(&mut z.coarse).range(-48..=48).speed(0.2)).changed() {
                            *dirty = true;
                        }
                        if ui.add(egui::DragValue::new(&mut z.fine).range(-100..=100).speed(0.5)).changed() {
                            *dirty = true;
                        }
                        if ui.add(egui::DragValue::new(&mut z.vol_db).range(-48.0..=12.0).speed(0.2).fixed_decimals(1)).changed() {
                            *dirty = true;
                        }
                        if ui.add(egui::DragValue::new(&mut z.pan).range(-64..=63).speed(0.5)).changed() {
                            *dirty = true;
                        }
                        if ui.add(egui::DragValue::new(&mut z.scale).range(-100..=100).speed(0.5)).changed() {
                            *dirty = true;
                        }

                        let cur_grp = z.group.and_then(|g| group_names.get(g)).map_or("Ungrouped", String::as_str);
                        egui::ComboBox::from_id_salt(("zgrp", tid.0, zi)).width(78.0).selected_text(cur_grp).show_ui(ui, |ui| {
                            if ui.selectable_value(&mut z.group, None, "Ungrouped").changed() {
                                *dirty = true;
                            }
                            for (gi, gname) in group_names.iter().enumerate() {
                                if ui.selectable_value(&mut z.group, Some(gi), gname).changed() {
                                    *dirty = true;
                                }
                            }
                        });

                        if note_drag(ui, &mut z.key_lo) {
                            if z.key_lo > z.key_hi {
                                z.key_hi = z.key_lo;
                            }
                            *dirty = true;
                        }
                        if note_drag(ui, &mut z.key_hi) {
                            if z.key_hi < z.key_lo {
                                z.key_lo = z.key_hi;
                            }
                            *dirty = true;
                        }

                        if st.show_velocity {
                            if ui.add(egui::DragValue::new(&mut z.vel_lo).range(0..=127)).changed() {
                                if z.vel_lo > z.vel_hi {
                                    z.vel_hi = z.vel_lo;
                                }
                                *dirty = true;
                            }
                            if ui.add(egui::DragValue::new(&mut z.vel_hi).range(0..=127)).changed() {
                                if z.vel_hi < z.vel_lo {
                                    z.vel_lo = z.vel_hi;
                                }
                                *dirty = true;
                            }
                        }

                        if ui.checkbox(&mut z.pitch_track, "").changed() {
                            *dirty = true;
                        }
                        if ui.checkbox(&mut z.one_shot, "").changed() {
                            *dirty = true;
                        }
                        if ui.checkbox(&mut z.reverse, "").changed() {
                            *dirty = true;
                        }
                        if ui.add(egui::DragValue::new(&mut z.fade_in_ms).range(0.0..=5000.0).speed(2.0).fixed_decimals(0).suffix("ms")).changed() {
                            *dirty = true;
                        }
                        if ui.add(egui::DragValue::new(&mut z.fade_out_ms).range(0.0..=5000.0).speed(2.0).fixed_decimals(0).suffix("ms")).changed() {
                            *dirty = true;
                        }
                        ui.end_row();
                    }
                });
            });

            if let Some(zi) = pick_audio_for
                && let Some(pick) = &app.services.pick_open
                && let Some(path) = pick("mix.zone_sampler_set_zone_sample", craft_audio::DECODE_EXTENSIONS)
                && let Ok(p) = crate::dialogs::unicode(&path)
            {
                let _ = app.run("mix.zone_sampler_set_zone_sample", json!({"track": tid.0, "zone_index": zi, "path": p}));
            }
        });
    });
}

fn zones_header_row(ui: &mut Ui, show_velocity: bool) {
    let dim = Tokens::current().text_dim;
    let hdr = |ui: &mut Ui, s: &str| {
        ui.label(RichText::new(s).size(10.5).strong().color(dim));
    };
    hdr(ui, "Zone");
    hdr(ui, "Audio File");
    hdr(ui, "Key");
    hdr(ui, "Coarse");
    hdr(ui, "Fine");
    hdr(ui, "Vol");
    hdr(ui, "Pan");
    hdr(ui, "Scale");
    hdr(ui, "Group");
    hdr(ui, "Key Lo");
    hdr(ui, "Key Hi");
    if show_velocity {
        hdr(ui, "Vel Lo");
        hdr(ui, "Vel Hi");
    }
    hdr(ui, "Pitch");
    hdr(ui, "1Shot");
    hdr(ui, "Rev");
    hdr(ui, "Fade In");
    hdr(ui, "Fade Out");
    ui.end_row();
}

fn groups_view(ui: &mut Ui, st: &mut EditorUiState, spec: &mut ZoneInstrumentSpec, dirty: &mut bool) {
    let t = Tokens::current();
    let table_h = 250.0;
    if spec.groups.is_empty() {
        egui::Frame::new().fill(t.playlist_bg).stroke(Stroke::new(1.0, t.border)).corner_radius(3.0).inner_margin(egui::Margin::same(16)).show(
            ui,
            |ui| {
                ui.set_min_size(vec2(ui.available_width().max(640.0), table_h));
                ui.vertical_centered(|ui| {
                    ui.add_space(70.0);
                    ui.label(RichText::new("No groups created yet.").size(13.0).color(t.text_dim));
                    ui.add_space(6.0);
                    if ui.button("+ New Group").clicked() {
                        spec.groups.push(GroupSpec { name: "Group #1".into(), ..GroupSpec::default() });
                        st.selected_group = Some(0);
                        *dirty = true;
                    }
                });
            },
        );
        return;
    }

    egui::ScrollArea::both().id_salt("zs_groups_tbl").max_height(table_h).show(ui, |ui| {
        egui::Grid::new("zs_groups_grid").striped(true).spacing([8.0, 4.0]).show(ui, |ui| {
            let hdr = |ui: &mut Ui, s: &str| {
                ui.label(RichText::new(s).size(10.5).strong().color(t.text_dim));
            };
            hdr(ui, "Group");
            hdr(ui, "Key Lo");
            hdr(ui, "Key Hi");
            hdr(ui, "Poly.");
            hdr(ui, "Exclusive");
            hdr(ui, "RR");
            hdr(ui, "Keyswitch");
            hdr(ui, "Trigger");
            hdr(ui, "Dcy");
            hdr(ui, "Time (ms)");
            hdr(ui, "Vel Lo");
            hdr(ui, "Vel Hi");
            hdr(ui, "Vol");
            hdr(ui, "Pan");
            ui.end_row();

            let rr_chains: Vec<u8> = spec.groups.iter().map(|g| g.rr_chain).collect();
            let unique_ks = unique_keyswitches(spec);
            let mut ks_update: Option<(usize, Option<u8>)> = None;
            for (gi, g) in spec.groups.iter_mut().enumerate() {
                let r = ui.add(egui::TextEdit::singleline(&mut g.name).desired_width(96.0));
                if r.clicked() || r.gained_focus() {
                    st.selected_group = Some(gi);
                }
                if r.changed() {
                    *dirty = true;
                }
                if note_drag(ui, &mut g.key_lo) {
                    if g.key_lo > g.key_hi {
                        g.key_hi = g.key_lo;
                    }
                    *dirty = true;
                }
                if note_drag(ui, &mut g.key_hi) {
                    if g.key_hi < g.key_lo {
                        g.key_lo = g.key_hi;
                    }
                    *dirty = true;
                }

                let poly_label = if g.poly == 0 { "Max".to_string() } else { g.poly.to_string() };
                egui::ComboBox::from_id_salt(("gpoly", gi)).width(54.0).selected_text(poly_label).show_ui(ui, |ui| {
                    for &p in &[0u8, 1, 2, 4, 8, 16, 32] {
                        let lbl = if p == 0 { "Max".to_string() } else { p.to_string() };
                        if ui.selectable_value(&mut g.poly, p, lbl).changed() {
                            *dirty = true;
                        }
                    }
                });

                let exc_label = if g.exclusive == 0 { "Off".to_string() } else { g.exclusive.to_string() };
                egui::ComboBox::from_id_salt(("gexc", gi)).width(50.0).selected_text(exc_label).show_ui(ui, |ui| {
                    for e in 0u8..=8 {
                        let lbl = if e == 0 { "Off".to_string() } else { e.to_string() };
                        if ui.selectable_value(&mut g.exclusive, e, lbl).changed() {
                            *dirty = true;
                        }
                    }
                });

                let rr_label = if g.rr_chain == 0 {
                    "Off".to_string()
                } else {
                    let step = rr_chains[..=gi].iter().filter(|&&c| c == g.rr_chain).count();
                    format!("RR{} #{step}", g.rr_chain)
                };
                egui::ComboBox::from_id_salt(("grr", gi)).width(66.0).selected_text(rr_label).show_ui(ui, |ui| {
                    for c in 0u8..=8 {
                        let lbl = if c == 0 { "Off".to_string() } else { format!("RR {c}") };
                        if ui.selectable_value(&mut g.rr_chain, c, lbl).changed() {
                            *dirty = true;
                        }
                    }
                });

                let ks_label = match g.keyswitch {
                    None => RichText::new("Off").color(t.text_dim),
                    Some(k) => RichText::new(fmt_note(k)).strong().color(keyswitch_color(&unique_ks, k)),
                };
                egui::ComboBox::from_id_salt(("gks", gi)).width(64.0).selected_text(ks_label).show_ui(ui, |ui| {
                    let mut chosen = g.keyswitch;
                    if ui.selectable_value(&mut chosen, None, "Off").changed() {
                        ks_update = Some((gi, None));
                    }
                    // Full SoundStages MIDI range (C-2..G8 = 0..=127)
                    for k in 0u8..=127 {
                        if ui.selectable_value(&mut chosen, Some(k), fmt_note(k)).changed() {
                            ks_update = Some((gi, Some(k)));
                        }
                    }
                });

                let trig_label = match g.trigger {
                    GroupTrigger::KeyDown => "Key Down",
                    GroupTrigger::KeyRelease => "Key Release",
                };
                egui::ComboBox::from_id_salt(("gtrg", gi)).width(92.0).selected_text(trig_label).show_ui(ui, |ui| {
                    if ui.selectable_value(&mut g.trigger, GroupTrigger::KeyDown, "Key Down").changed() {
                        *dirty = true;
                    }
                    if ui.selectable_value(&mut g.trigger, GroupTrigger::KeyRelease, "Key Release").changed() {
                        *dirty = true;
                    }
                });

                if ui.checkbox(&mut g.decay_on, "").changed() {
                    *dirty = true;
                }
                if ui.add_enabled(g.decay_on, egui::DragValue::new(&mut g.decay_ms).range(0.0..=10000.0).speed(10.0).fixed_decimals(0)).changed() {
                    *dirty = true;
                }
                if ui.add(egui::DragValue::new(&mut g.vel_lo).range(0..=127)).changed() {
                    if g.vel_lo > g.vel_hi {
                        g.vel_hi = g.vel_lo;
                    }
                    *dirty = true;
                }
                if ui.add(egui::DragValue::new(&mut g.vel_hi).range(0..=127)).changed() {
                    if g.vel_hi < g.vel_lo {
                        g.vel_lo = g.vel_hi;
                    }
                    *dirty = true;
                }
                if ui.add(egui::DragValue::new(&mut g.vol_db).range(-48.0..=12.0).speed(0.2).fixed_decimals(1)).changed() {
                    *dirty = true;
                }
                if ui.add(egui::DragValue::new(&mut g.pan).range(-64..=63).speed(0.5)).changed() {
                    *dirty = true;
                }
                ui.end_row();
            }
            if let Some((gi, ks)) = ks_update {
                sync_keyswitch_to_rr_siblings(spec, gi, ks);
                if let Some(k) = ks {
                    st.active_keyswitch = Some(k);
                }
                *dirty = true;
            }
        });
    });
}

fn vel_layer_color(vel_mid: f32, selected: bool) -> Color32 {
    let t = (vel_mid / 127.0).clamp(0.0, 1.0);
    let (r, g, b) = if t < 0.35 {
        let k = t / 0.35;
        (60.0 + 18.0 * k, 125.0 + 55.0 * k, 210.0 - 20.0 * k)
    } else if t < 0.70 {
        let k = (t - 0.35) / 0.35;
        (78.0 + 130.0 * k, 180.0 + 10.0 * k, 190.0 - 135.0 * k)
    } else {
        let k = (t - 0.70) / 0.30;
        (208.0 + 32.0 * k, 190.0 - 110.0 * k, 55.0 - 15.0 * k)
    };
    let a = if selected { 215 } else { 145 };
    Color32::from_rgba_unmultiplied(r as u8, g as u8, b as u8, a)
}

fn hit_drag_edge(r: Rect, pos: egui::Pos2, show_vel: bool, z: &ZoneSpec, key: u8, vel: u8) -> DragEdge {
    let hx = (r.width() * 0.24).clamp(2.5, 6.0);
    let hy = (r.height() * 0.22).clamp(2.5, 6.0);
    if show_vel {
        if (pos.y - r.min.y).abs() <= hy {
            return DragEdge::Top;
        }
        if (pos.y - r.max.y).abs() <= hy {
            return DragEdge::Bottom;
        }
    }
    if (pos.x - r.min.x).abs() <= hx {
        return DragEdge::Left;
    }
    if (pos.x - r.max.x).abs() <= hx {
        return DragEdge::Right;
    }
    DragEdge::Move {
        start_key: key,
        start_vel: vel,
        orig_lo: z.key_lo,
        orig_hi: z.key_hi,
        orig_root: z.root_key,
        orig_vel_lo: z.vel_lo,
        orig_vel_hi: z.vel_hi,
    }
}

fn apply_zone_drag(z: &mut ZoneSpec, edge: &mut DragEdge, key: u8, vel: u8, show_vel: bool) {
    match *edge {
        DragEdge::Left => {
            if key > z.key_hi {
                z.key_lo = z.key_hi;
                z.key_hi = key;
                *edge = DragEdge::Right;
            } else {
                z.key_lo = key;
            }
        }
        DragEdge::Right => {
            if key < z.key_lo {
                z.key_hi = z.key_lo;
                z.key_lo = key;
                *edge = DragEdge::Left;
            } else {
                z.key_hi = key;
            }
        }
        DragEdge::Top => {
            if vel < z.vel_lo {
                z.vel_hi = z.vel_lo;
                z.vel_lo = vel;
                *edge = DragEdge::Bottom;
            } else {
                z.vel_hi = vel;
            }
        }
        DragEdge::Bottom => {
            if vel > z.vel_hi {
                z.vel_lo = z.vel_hi;
                z.vel_hi = vel;
                *edge = DragEdge::Top;
            } else {
                z.vel_lo = vel;
            }
        }
        DragEdge::Move { start_key, start_vel, orig_lo, orig_hi, orig_root, orig_vel_lo, orig_vel_hi } => {
            // Horizontal move: shift key_lo, key_hi, and root_key together while preserving span.
            let dk = i16::from(key) - i16::from(start_key);
            let k_span = orig_hi.saturating_sub(orig_lo);
            let max_lo = 127u8.saturating_sub(k_span);
            let new_lo = (i16::from(orig_lo) + dk).clamp(0, i16::from(max_lo)) as u8;
            let actual_dk = i16::from(new_lo) - i16::from(orig_lo);
            z.key_lo = new_lo;
            z.key_hi = new_lo.saturating_add(k_span).min(127);
            z.root_key = (i16::from(orig_root) + actual_dk).clamp(0, 127) as u8;

            // Vertical move: shift vel_lo and vel_hi together while preserving velocity height.
            if show_vel {
                let dv = i16::from(vel) - i16::from(start_vel);
                let v_span = orig_vel_hi.saturating_sub(orig_vel_lo);
                let max_vlo = 127u8.saturating_sub(v_span);
                let new_vlo = (i16::from(orig_vel_lo) + dv).clamp(0, i16::from(max_vlo)) as u8;
                z.vel_lo = new_vlo;
                z.vel_hi = new_vlo.saturating_add(v_span).min(127);
            }
        }
    }
}

fn keyboard_and_map(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, st: &mut EditorUiState, spec: &mut ZoneInstrumentSpec, dirty: &mut bool) {
    let t = Tokens::current();
    let total_w = ui.available_width().max(640.0);
    let ruler_w = if st.show_velocity { 28.0 } else { 0.0 };
    let grid_w = (total_w - ruler_w).max(400.0);
    let map_h = if st.show_velocity { 118.0 } else { 52.0 };
    let kb_h = 46.0;
    let num_keys = usize::from(KB_HI - KB_LO + 1);
    let key_w = grid_w / num_keys as f32;

    // Small status strip showing velocity audition / stacking hint
    ui.horizontal(|ui| {
        let hint = if let Some(note) = st.held_note {
            format!("Audition: {} · Vel {}", fmt_note(note), st.held_vel)
        } else if let Some(sel) = st.selected_zone
            && let Some(z) = spec.zones.get(sel)
        {
            format!("Selected: {} ({}–{} · Vel {}–{})", z.name, fmt_note(z.key_lo), fmt_note(z.key_hi), z.vel_lo, z.vel_hi)
        } else {
            "Drag zone edges to adjust Key & Velocity ranges; click keys vertically to audition velocity layers.".to_string()
        };
        ui.label(RichText::new(hint).font(mono(10.0)).color(t.text_dim));
    });

    // 1. Zone Mapping Strip (+ Velocity Ruler when Show Velocity is ON)
    let (outer_map, map_resp) = ui.allocate_exact_size(vec2(total_w, map_h), Sense::click_and_drag());
    let map_rect = Rect::from_min_max(pos2(outer_map.min.x + ruler_w, outer_map.min.y), outer_map.max);
    let mp = ui.painter_at(outer_map);
    mp.rect_filled(outer_map, 2.0, t.playlist_bg);

    if st.show_velocity {
        let ruler_rect = Rect::from_min_max(outer_map.min, pos2(map_rect.min.x, outer_map.max.y));
        mp.rect_filled(ruler_rect, 0.0, t.panel_bg);
        for &v in &[0u8, 32, 64, 96, 127] {
            let y = map_rect.max.y - (f32::from(v) / 127.0) * (map_h - 6.0) - 3.0;
            mp.line_segment([pos2(map_rect.min.x, y), pos2(map_rect.max.x, y)], Stroke::new(0.8, t.border.gamma_multiply(0.45)));
            mp.text(pos2(ruler_rect.max.x - 3.0, y), Align2::RIGHT_CENTER, format!("{v}"), mono(8.5), t.text_dim);
        }
        mp.line_segment([pos2(map_rect.min.x, outer_map.min.y), pos2(map_rect.min.x, outer_map.max.y)], Stroke::new(1.0, t.border));
    }

    for k in KB_LO..=KB_HI {
        let i = usize::from(k - KB_LO);
        let x0 = map_rect.min.x + i as f32 * key_w;
        if is_black_key(k) {
            mp.rect_filled(Rect::from_min_size(pos2(x0, map_rect.min.y), vec2(key_w, map_h)), 0.0, Color32::from_black_alpha(38));
        }
        let col = if k % 12 == 0 { t.border } else { t.border.gamma_multiply(0.35) };
        mp.line_segment([pos2(x0, map_rect.min.y), pos2(x0, map_rect.max.y)], Stroke::new(1.0, col));
    }

    let y_of_vel = |v: u8| map_rect.max.y - (f32::from(v) / 127.0) * (map_h - 6.0) - 3.0;
    let vel_of_y = |y: f32| (((map_rect.max.y - 3.0 - y) / (map_h - 6.0)).clamp(0.0, 1.0) * 127.0).round() as u8;

    let mut zone_rects: Vec<(usize, Rect)> = Vec::new();
    for (zi, z) in spec.zones.iter().enumerate() {
        let vis = match st.filter {
            GroupFilter::All => true,
            GroupFilter::Ungrouped => z.group.is_none(),
            GroupFilter::Group(g) => z.group == Some(g),
        };
        if !vis {
            continue;
        }
        let lo = z.key_lo.clamp(KB_LO, KB_HI);
        let hi = z.key_hi.clamp(lo, KB_HI);
        let x0 = map_rect.min.x + f32::from(lo - KB_LO) * key_w + 0.5;
        let x1 = map_rect.min.x + f32::from(hi - KB_LO + 1) * key_w - 0.5;
        let (y0, y1) = if st.show_velocity {
            let top = y_of_vel(z.vel_hi);
            let bot = y_of_vel(z.vel_lo);
            (top.min(bot - 7.0), bot.max(top + 7.0))
        } else {
            let lane = (zi % 3) as f32;
            let h = (map_h - 8.0) / 3.0;
            let top = map_rect.max.y - 4.0 - (lane + 1.0) * h;
            (top + 1.0, top + h - 1.0)
        };
        let zr = Rect::from_min_max(pos2(x0, y0), pos2(x1.max(x0 + 5.0), y1));
        let sel = st.selected_zone == Some(zi);
        let mid_vel = 0.5 * (f32::from(z.vel_lo) + f32::from(z.vel_hi));
        let fill = if st.show_velocity {
            vel_layer_color(mid_vel, sel)
        } else if sel {
            t.accent.gamma_multiply(0.75)
        } else {
            Color32::from_rgba_unmultiplied(120, 142, 175, 115)
        };
        let stroke = if sel { Stroke::new(1.5, Color32::WHITE) } else { Stroke::new(1.0, t.border) };
        mp.rect(zr, CornerRadius::same(2), fill, stroke, StrokeKind::Inside);
        if sel {
            // Subtle white resize handles on left/right/top/bottom edges of selected zone.
            let h_col = Color32::WHITE;
            let cy = zr.center().y;
            let cx = zr.center().x;
            mp.line_segment(
                [pos2(zr.min.x + 1.5, (cy - 4.0).max(zr.min.y + 1.0)), pos2(zr.min.x + 1.5, (cy + 4.0).min(zr.max.y - 1.0))],
                Stroke::new(2.0, h_col),
            );
            mp.line_segment(
                [pos2(zr.max.x - 1.5, (cy - 4.0).max(zr.min.y + 1.0)), pos2(zr.max.x - 1.5, (cy + 4.0).min(zr.max.y - 1.0))],
                Stroke::new(2.0, h_col),
            );
            if st.show_velocity && zr.width() >= 10.0 {
                mp.line_segment(
                    [pos2((cx - 5.0).max(zr.min.x + 2.0), zr.min.y + 1.5), pos2((cx + 5.0).min(zr.max.x - 2.0), zr.min.y + 1.5)],
                    Stroke::new(2.0, h_col),
                );
                mp.line_segment(
                    [pos2((cx - 5.0).max(zr.min.x + 2.0), zr.max.y - 1.5), pos2((cx + 5.0).min(zr.max.x - 2.0), zr.max.y - 1.5)],
                    Stroke::new(2.0, h_col),
                );
            }
        }

        if z.root_key <= KB_HI {
            let rx = map_rect.min.x + (f32::from(z.root_key - KB_LO) + 0.5) * key_w;
            mp.circle_filled(pos2(rx, zr.center().y), 2.2, if sel { Color32::WHITE } else { Color32::from_black_alpha(160) });
        }
        if zr.width() >= 34.0 && zr.height() >= 11.0 {
            let lbl = if st.show_velocity && zr.width() >= 72.0 { format!("{} ({}-{})", z.name, z.vel_lo, z.vel_hi) } else { z.name.clone() };
            mp.text(pos2(zr.min.x + 3.0, zr.center().y), Align2::LEFT_CENTER, lbl, regular(9.0), Color32::WHITE);
        }
        zone_rects.push((zi, zr));
    }
    mp.rect_stroke(outer_map, 2.0, Stroke::new(1.0, t.border), StrokeKind::Inside);

    let key_of_x = |x: f32| KB_LO.saturating_add(((x - map_rect.min.x) / key_w).clamp(0.0, (num_keys - 1) as f32) as u8);

    // Hover cursor & tooltip on mapping strip
    if let Some(hpos) = map_resp.hover_pos()
        && let Some((zi, zr)) = zone_rects.iter().rev().find(|(_, r)| r.contains(hpos))
        && let Some(z) = spec.zones.get(*zi)
    {
        match hit_drag_edge(*zr, hpos, st.show_velocity, z, key_of_x(hpos.x), vel_of_y(hpos.y)) {
            DragEdge::Top | DragEdge::Bottom => ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical),
            DragEdge::Left | DragEdge::Right => ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal),
            DragEdge::Move { .. } => ui.ctx().set_cursor_icon(egui::CursorIcon::Grab),
        }
        let tip = format!("{} · {}–{} · Vel {}–{}", z.name, fmt_note(z.key_lo), fmt_note(z.key_hi), z.vel_lo, z.vel_hi);
        map_resp.clone().on_hover_text(tip);
    }

    if map_resp.drag_started()
        && let Some(pos) = ui.input(|i| i.pointer.press_origin()).or_else(|| map_resp.interact_pointer_pos())
        && let Some((zi, zr)) = zone_rects.iter().rev().find(|(_, r)| r.contains(pos))
        && let Some(z) = spec.zones.get(*zi)
    {
        st.selected_zone = Some(*zi);
        st.drag_edge = Some((*zi, hit_drag_edge(*zr, pos, st.show_velocity, z, key_of_x(pos.x), vel_of_y(pos.y))));
    } else if map_resp.clicked()
        && let Some(pos) = map_resp.interact_pointer_pos()
        && let Some((zi, _)) = zone_rects.iter().rev().find(|(_, r)| r.contains(pos))
    {
        st.selected_zone = Some(*zi);
    }

    if map_resp.dragged()
        && let Some(pos) = map_resp.interact_pointer_pos()
        && let Some((zi, mut edge)) = st.drag_edge
        && let Some(z) = spec.zones.get_mut(zi)
    {
        apply_zone_drag(z, &mut edge, key_of_x(pos.x), vel_of_y(pos.y), st.show_velocity);
        st.drag_edge = Some((zi, edge));
        *dirty = true;
    }
    if map_resp.drag_stopped() {
        st.drag_edge = None;
    }

    // 2. Interactive Playable Piano Keyboard (aligned with map_rect)
    piano_keyboard(app, ui, tid, st, spec, KbGeom { total_w, ruler_w, kb_h, key_w, num_keys });
}

struct KbGeom {
    total_w: f32,
    ruler_w: f32,
    kb_h: f32,
    key_w: f32,
    num_keys: usize,
}

fn piano_keyboard(app: &mut SoundApp, ui: &mut Ui, tid: TrackId, st: &mut EditorUiState, spec: &ZoneInstrumentSpec, g: KbGeom) {
    let KbGeom { total_w, ruler_w, kb_h, key_w, num_keys } = g;
    let t = Tokens::current();
    let unique_ks = unique_keyswitches(spec);
    if !unique_ks.is_empty() && st.active_keyswitch.is_none_or(|k| !unique_ks.contains(&k)) {
        st.active_keyswitch = unique_ks.first().copied();
    } else if unique_ks.is_empty() {
        st.active_keyswitch = None;
    }

    let (outer_kb, kb_resp) = ui.allocate_exact_size(vec2(total_w, kb_h), Sense::click_and_drag());
    let kb_rect = Rect::from_min_max(pos2(outer_kb.min.x + ruler_w, outer_kb.min.y), outer_kb.max);
    let kp = ui.painter_at(outer_kb);
    if st.show_velocity {
        kp.rect_filled(Rect::from_min_max(outer_kb.min, pos2(kb_rect.min.x, outer_kb.max.y)), 0.0, t.panel_bg);
        kp.text(pos2(outer_kb.min.x + ruler_w * 0.5, kb_rect.center().y), Align2::CENTER_CENTER, "VEL", mono(8.0), t.text_dim);
    }
    kp.rect_filled(kb_rect, 2.0, Color32::from_rgb(235, 237, 240));

    for k in KB_LO..=KB_HI {
        let i = usize::from(k - KB_LO);
        let x0 = kb_rect.min.x + i as f32 * key_w;
        let kr = Rect::from_min_size(pos2(x0, kb_rect.min.y), vec2(key_w, kb_h));
        let held = st.held_note == Some(k);
        let is_ks = unique_ks.contains(&k);
        let ks_active = is_ks && st.active_keyswitch == Some(k);
        let ks_col = if is_ks { Some(keyswitch_color(&unique_ks, k)) } else { None };
        if is_black_key(k) {
            let br = Rect::from_min_size(pos2(x0, kb_rect.min.y), vec2(key_w, kb_h * 0.62));
            let col = if let Some(c) = ks_col {
                if ks_active { c } else { c.gamma_multiply(0.68) }
            } else if held {
                t.accent
            } else {
                Color32::from_rgb(28, 30, 34)
            };
            kp.rect_filled(br, 1.0, col);
            if ks_active {
                kp.rect_stroke(br, 1.0, Stroke::new(1.5, Color32::WHITE), StrokeKind::Inside);
                kp.circle_filled(pos2(br.center().x, br.max.y - 4.0), 2.2, Color32::WHITE);
            }
        } else {
            let col = if let Some(c) = ks_col {
                if ks_active { c } else { c.gamma_multiply(0.55) }
            } else if held {
                t.accent.gamma_multiply(0.85)
            } else {
                Color32::from_rgb(244, 246, 249)
            };
            kp.rect_filled(kr, 0.0, col);
            kp.line_segment([pos2(x0, kb_rect.min.y), pos2(x0, kb_rect.max.y)], Stroke::new(0.8, Color32::from_rgb(150, 154, 162)));
            if ks_active {
                kp.rect_stroke(kr, 0.0, Stroke::new(1.5, Color32::WHITE), StrokeKind::Inside);
                kp.circle_filled(pos2(kr.center().x, kb_rect.min.y + 5.0), 2.2, Color32::WHITE);
            }
            if k % 12 == 0 {
                let oct = (i32::from(k) / 12) - 2;
                let lbl_col = if ks_col.is_some() { Color32::WHITE } else { Color32::from_rgb(70, 74, 82) };
                kp.text(pos2(kr.center().x, kb_rect.max.y - 2.0), Align2::CENTER_BOTTOM, format!("C{oct}"), FontId::proportional(8.0), lbl_col);
            }
        }
    }
    kp.rect_stroke(outer_kb, 2.0, Stroke::new(1.0, t.border), StrokeKind::Inside);

    if let Some(hpos) = kb_resp.hover_pos()
        && hpos.x >= kb_rect.min.x
    {
        let hkey = KB_LO.saturating_add(((hpos.x - kb_rect.min.x) / key_w).clamp(0.0, (num_keys - 1) as f32) as u8);
        if unique_ks.contains(&hkey) {
            let names: Vec<&str> = spec.groups.iter().filter(|gr| gr.keyswitch == Some(hkey)).map(|gr| gr.name.as_str()).collect();
            let active_tag = if st.active_keyswitch == Some(hkey) { " [ACTIVE]" } else { "" };
            kb_resp.clone().on_hover_text(format!("Keyswitch {}{active_tag} → {}", fmt_note(hkey), names.join(", ")));
        }
    }

    let pointer_down = kb_resp.is_pointer_button_down_on();
    if pointer_down
        && let Some(pos) = kb_resp.interact_pointer_pos()
        && pos.x >= kb_rect.min.x
    {
        let key = KB_LO.saturating_add(((pos.x - kb_rect.min.x) / key_w).clamp(0.0, (num_keys - 1) as f32) as u8);
        let vel = (((pos.y - kb_rect.min.y) / kb_h).clamp(0.05, 1.0) * 127.0).round().clamp(1.0, 127.0) as u8;
        if unique_ks.contains(&key) {
            st.active_keyswitch = Some(key);
        }
        if st.held_note != Some(key) {
            if let (Some(prev), Some(player)) = (st.held_note, app.player.as_ref()) {
                player.audition_note(tid, prev, 0);
            }
            if let Some(player) = app.player.as_ref() {
                player.audition_note(tid, key, vel);
            }
            st.held_note = Some(key);
            st.held_vel = vel;
        }
    } else if let Some(prev) = st.held_note.take()
        && let Some(player) = app.player.as_ref()
    {
        player.audition_note(tid, prev, 0);
    }
}
