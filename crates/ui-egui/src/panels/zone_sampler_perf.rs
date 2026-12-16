//! Kontakt-inspired Instrument Library Browser, Custom Wallpaper Performance View,
//! and Drag-and-Drop Knob/Slider UI Designer for `ZoneSampler`.

use crate::SoundApp;
use crate::theme::{Tokens, bold, mono, regular};
use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Rect, RichText, Sense, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use serde_json::json;
use soundcraft_dsp::{UiControlKind, UiControlSpec, ZoneInstrumentSpec};
use soundcraft_model::{Insert, TrackId};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const LIB_W: f32 = 232.0;
const CANVAS_W: f32 = 594.0;
const CANVAS_H: f32 = 308.0;

const BG_DARK: Color32 = Color32::from_rgb(22, 24, 28);
const RACK_HDR: Color32 = Color32::from_rgb(32, 35, 41);
const GOLD: Color32 = Color32::from_rgb(224, 184, 96);
const CYAN: Color32 = Color32::from_rgb(66, 198, 242);
const TEXT_HI: Color32 = Color32::from_rgb(236, 240, 246);
const TEXT_MUTED: Color32 = Color32::from_rgb(148, 158, 174);

const CARD_PALETTES: [(Color32, Color32); 6] = [
    (Color32::from_rgb(92, 42, 24), Color32::from_rgb(38, 18, 12)),
    (Color32::from_rgb(30, 62, 86), Color32::from_rgb(16, 30, 44)),
    (Color32::from_rgb(56, 34, 78), Color32::from_rgb(24, 16, 38)),
    (Color32::from_rgb(28, 72, 58), Color32::from_rgb(14, 34, 28)),
    (Color32::from_rgb(86, 58, 24), Color32::from_rgb(36, 24, 12)),
    (Color32::from_rgb(76, 32, 48), Color32::from_rgb(34, 16, 22)),
];

const CONTROL_SWATCHES: [[u8; 3]; 6] = [
    [224, 184, 96],  // Gold
    [66, 198, 242],  // Cyan
    [118, 232, 154], // Mint
    [232, 84, 84],   // Crimson
    [206, 212, 222], // Silver
    [176, 122, 244], // Violet
];

const BINDABLE_PARAMS: &[(&str, &str)] = &[
    ("volume", "Volume"),
    ("cutoff", "Filter Cutoff"),
    ("resonance", "Resonance"),
    ("drive", "Drive"),
    ("attack", "Attack"),
    ("hold", "Hold"),
    ("decay", "Decay"),
    ("sustain", "Sustain"),
    ("release", "Release"),
    ("pan", "Pan"),
    ("tune", "Tune"),
    ("fine", "Fine Tune"),
    ("vel_sens", "Velocity Sens"),
    ("lfo_rate", "LFO Rate"),
    ("env_curve", "Env Curve"),
];

#[derive(Debug, Clone)]
struct LibraryEntry {
    name: String,
    path: String,
    size_mb: f32,
}

#[derive(Clone, Default)]
pub(super) struct PerfUiState {
    pub design_mode: bool,
    pub selected_ctrl: Option<usize>,
    pub search: String,
    pub extra_folders: Vec<PathBuf>,
    entries: Vec<LibraryEntry>,
    scanned: bool,
}

#[derive(Clone)]
struct CachedWallpaper {
    path: String,
    tex: Option<Arc<TextureHandle>>,
}

fn load_perf_state(ctx: &egui::Context, tid: TrackId) -> PerfUiState {
    ctx.data(|d| d.get_temp::<PerfUiState>(Id::unique(("zs_perf_ui", tid.0)))).unwrap_or_default()
}

fn save_perf_state(ctx: &egui::Context, tid: TrackId, st: PerfUiState) {
    ctx.data_mut(|d| d.insert_temp(Id::unique(("zs_perf_ui", tid.0)), st));
}

fn scan_libraries(extra_folders: &[PathBuf]) -> Vec<LibraryEntry> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("samples"));
        dirs.push(cwd.join("Samples"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        let h = PathBuf::from(home);
        dirs.push(h.join("Music/SoundStages Instruments"));
        dirs.push(h.join("Music/SoundCraft Instruments"));
    }
    for d in extra_folders {
        dirs.push(d.clone());
    }

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            let ext = p.extension().and_then(std::ffi::OsStr::to_str).map(str::to_ascii_lowercase);
            if !matches!(ext.as_deref(), Some("scinst" | "scinstz")) {
                continue;
            }
            let Some(p_str) = p.to_str() else { continue };
            if !seen.insert(p_str.to_string()) {
                continue;
            }
            let name = p.file_stem().and_then(std::ffi::OsStr::to_str).unwrap_or("Instrument").to_string();
            let size_mb = entry.metadata().map_or(0.0, |m| m.len() as f32 / (1024.0 * 1024.0));
            out.push(LibraryEntry { name, path: p_str.to_string(), size_mb });
        }
    }
    out.sort_by_key(|a| a.name.to_ascii_lowercase());
    out
}

fn wallpaper_texture(ctx: &egui::Context, tid: TrackId, path: &str) -> Option<Arc<TextureHandle>> {
    let cache_id = Id::unique(("zs_wp_tex", tid.0));
    if let Some(cached) = ctx.data(|d| d.get_temp::<CachedWallpaper>(cache_id))
        && cached.path == path
    {
        return cached.tex;
    }
    let tex = image::open(path).ok().map(|img| {
        let rgba = img.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let ci = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        Arc::new(ctx.load_texture(format!("zs_wp_{}_{}", tid.0, path), ci, TextureOptions::LINEAR))
    });
    ctx.data_mut(|d| d.insert_temp(cache_id, CachedWallpaper { path: path.to_string(), tex: tex.clone() }));
    tex
}

fn param_value(ins: &Insert, param_id: &str) -> (f32, f32, f32, f32, bool, String) {
    if let Some(info) = soundcraft_dsp::plugin_info("zone_sampler")
        && let Some(p) = info.params.iter().find(|p| p.id == param_id)
    {
        let v = ins.params.get(param_id).copied().unwrap_or(p.default);
        let is_log = p.taper == soundcraft_dsp::Taper::Log && p.min > 0.0;
        return (v, p.min, p.max, p.default, is_log, p.format(v));
    }
    (0.0, 0.0, 1.0, 0.0, false, "0".to_string())
}

fn set_inst_param(app: &mut SoundApp, tid: TrackId, param_id: &str, value: f32) {
    let _ = app.engine.execute_merged(
        "mix.instrument_param",
        &json!({"track": tid.0, "param": param_id, "value": value}),
        &format!("instrument_param:{}:{param_id}", tid.0),
    );
}

fn default_controls() -> Vec<UiControlSpec> {
    vec![
        UiControlSpec {
            label: "Dynamics".into(),
            kind: UiControlKind::VSlider,
            param: "volume".into(),
            x: 0.14,
            y: 0.50,
            size: 136.0,
            color: [224, 184, 96],
        },
        UiControlSpec {
            label: "Tone".into(),
            kind: UiControlKind::Knob,
            param: "cutoff".into(),
            x: 0.50,
            y: 0.48,
            size: 86.0,
            color: [224, 184, 96],
        },
        UiControlSpec {
            label: "Release".into(),
            kind: UiControlKind::VSlider,
            param: "release".into(),
            x: 0.86,
            y: 0.50,
            size: 136.0,
            color: [66, 198, 242],
        },
        UiControlSpec { label: "Drive".into(), kind: UiControlKind::Knob, param: "drive".into(), x: 0.30, y: 0.78, size: 46.0, color: [232, 84, 84] },
        UiControlSpec {
            label: "Attack".into(),
            kind: UiControlKind::Knob,
            param: "attack".into(),
            x: 0.70,
            y: 0.78,
            size: 46.0,
            color: [118, 232, 154],
        },
    ]
}

/// Renders the Kontakt-inspired Library Browser + Custom Wallpaper Performance View.
/// Returns `true` when the user clicks the wrench button to flip into the full Zone/Group Editor.
pub(super) fn show_performance_view(
    app: &mut SoundApp,
    ui: &mut Ui,
    tid: TrackId,
    ins: &Insert,
    spec: &mut ZoneInstrumentSpec,
    dirty: &mut bool,
) -> bool {
    let mut open_editor = false;
    let mut pst = load_perf_state(ui.ctx(), tid);
    if !pst.scanned {
        pst.entries = scan_libraries(&pst.extra_folders);
        pst.scanned = true;
    }

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;

        // ── LEFT PANE: Kontakt-Inspired Instrument Library Browser ───────────
        egui::Frame::new()
            .fill(BG_DARK)
            .stroke(Stroke::new(1.0, Tokens::current().border))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(LIB_W - 16.0);
                    ui.set_max_width(LIB_W - 16.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Libraries").size(12.0).strong().color(TEXT_HI));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("↻").on_hover_text("Rescan instrument folders").clicked() {
                                pst.entries = scan_libraries(&pst.extra_folders);
                            }
                            if app.services.pick_folder.is_some()
                                && ui.small_button("+ Folder").on_hover_text("Add an instrument folder").clicked()
                                && let Some(pick) = &app.services.pick_folder
                                && let Some(dir) = pick(Path::new("."))
                            {
                                if !pst.extra_folders.contains(&dir) {
                                    pst.extra_folders.push(dir);
                                }
                                pst.entries = scan_libraries(&pst.extra_folders);
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.add(egui::TextEdit::singleline(&mut pst.search).hint_text("Search instruments…").desired_width(LIB_W - 22.0));
                    ui.add_space(6.0);

                    let q = pst.search.trim().to_ascii_lowercase();
                    let mut open_path: Option<String> = None;
                    egui::ScrollArea::vertical().id_salt(("zs_lib_scroll", tid.0)).max_height(332.0).show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(LIB_W - 22.0);
                            let mut shown_any = false;
                            for (idx, entry) in pst.entries.iter().enumerate() {
                                if !q.is_empty() && !entry.name.to_ascii_lowercase().contains(&q) {
                                    continue;
                                }
                                shown_any = true;
                                let is_loaded = entry.name.eq_ignore_ascii_case(&spec.name);
                                let (c_hi, c_lo) = CARD_PALETTES[idx % CARD_PALETTES.len()];
                                if library_card(ui, LIB_W - 26.0, entry, c_hi, c_lo, is_loaded) {
                                    open_path = Some(entry.path.clone());
                                }
                                ui.add_space(6.0);
                            }
                            if !shown_any {
                                ui.add_space(24.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(RichText::new("No .scinst instruments found.").size(11.0).color(TEXT_MUTED));
                                    ui.add_space(6.0);
                                    if ui.button("Load Demo Kit & Keys").clicked() {
                                        let _ = app.run("mix.zone_sampler_load_demo_kit", json!({"track": tid.0}));
                                    }
                                });
                            }
                        });
                    });
                    if let Some(p) = open_path {
                        let _ = app.run("mix.zone_sampler_open_instrument", json!({"track": tid.0, "path": p}));
                    }
                });
            });

        // ── RIGHT PANE: Rack Header + Custom Wallpaper + Drag/Drop Controls ──
        ui.vertical(|ui| {
            ui.set_width(CANVAS_W);

            // Instrument Rack Header (Wrench toggle + Name + Quick Tune/Vol + Design UI toggle)
            egui::Frame::new()
                .fill(RACK_HDR)
                .stroke(Stroke::new(1.0, Color32::from_rgb(56, 62, 72)))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(CANVAS_W - 20.0);
                    ui.horizontal(|ui| {
                        let wrench = ui
                            .add(egui::Button::new(RichText::new("🔧 Edit").size(11.0).strong().color(TEXT_HI)).fill(Color32::from_rgb(52, 58, 68)))
                            .on_hover_text("Open Zones, Groups, Keyswitches, Modulation & NKSP Editor");
                        if wrench.clicked() {
                            open_editor = true;
                        }
                        ui.add_space(4.0);
                        ui.label(RichText::new(&spec.name).font(bold(13.5)).color(GOLD));
                        let ks_cnt = {
                            let mut ks: Vec<u8> = spec.groups.iter().filter_map(|g| g.keyswitch).collect();
                            ks.sort_unstable();
                            ks.dedup();
                            ks.len()
                        };
                        let meta = if ks_cnt > 0 {
                            format!("{} zones · {} grp · {} KS", spec.zones.len(), spec.groups.len(), ks_cnt)
                        } else {
                            format!("{} zones · {} grp", spec.zones.len(), spec.groups.len())
                        };
                        ui.label(RichText::new(meta).font(mono(9.5)).color(TEXT_MUTED));

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let d_col = if pst.design_mode { GOLD } else { TEXT_HI };
                            let d_fill = if pst.design_mode { Color32::from_rgb(76, 62, 32) } else { Color32::from_rgb(46, 52, 62) };
                            if ui
                                .add(egui::Button::new(RichText::new("Design UI").size(10.5).color(d_col)).fill(d_fill))
                                .on_hover_text("Set wallpaper and drag & drop knobs/sliders onto the instrument face")
                                .clicked()
                            {
                                pst.design_mode = !pst.design_mode;
                                if pst.design_mode && spec.ui_controls.is_empty() {
                                    spec.ui_controls = default_controls();
                                    pst.selected_ctrl = Some(0);
                                    *dirty = true;
                                }
                            }
                            ui.add_space(6.0);
                            let (mut vol, vmin, vmax, _, _, _) = param_value(ins, "volume");
                            if ui.add(egui::DragValue::new(&mut vol).range(vmin..=vmax).speed(0.2).suffix(" dB").fixed_decimals(1)).changed() {
                                set_inst_param(app, tid, "volume", vol);
                            }
                            ui.label(RichText::new("Vol").size(10.0).color(TEXT_MUTED));
                        });
                    });
                });

            ui.add_space(4.0);

            // Wallpaper Canvas + Drag-and-Drop Knobs & Sliders
            wallpaper_canvas(app, ui, tid, ins, spec, &mut pst, dirty);

            // Design UI Toolbar (when Design Mode is active)
            if pst.design_mode {
                ui.add_space(4.0);
                design_toolbar(app, ui, spec, &mut pst, dirty);
            }
        });
    });

    save_perf_state(ui.ctx(), tid, pst);
    open_editor
}

fn library_card(ui: &mut Ui, width: f32, entry: &LibraryEntry, c_hi: Color32, c_lo: Color32, active: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 62.0), Sense::click());
    let p = ui.painter_at(r);
    let top_r = Rect::from_min_max(r.min, pos2(r.max.x, r.max.y - 18.0));
    let bot_r = Rect::from_min_max(pos2(r.min.x, r.max.y - 18.0), r.max);

    // Rich two-tone banner
    p.rect_filled(top_r, CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 }, c_lo);
    let accent_band = Rect::from_min_size(top_r.min, vec2(top_r.width(), top_r.height() * 0.56));
    p.rect_filled(accent_band, CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 }, c_hi.gamma_multiply(0.85));
    // Subtle decorative diagonal sheen
    p.line_segment(
        [pos2(top_r.min.x + 8.0, top_r.max.y - 2.0), pos2(top_r.max.x - 16.0, top_r.min.y + 2.0)],
        Stroke::new(1.0, Color32::from_white_alpha(20)),
    );

    p.text(pos2(top_r.min.x + 10.0, top_r.center().y - 3.0), Align2::LEFT_CENTER, &entry.name, bold(13.0), TEXT_HI);
    p.text(
        pos2(top_r.max.x - 8.0, top_r.max.y - 8.0),
        Align2::RIGHT_CENTER,
        format!("{:.1} MB", entry.size_mb),
        mono(8.5),
        Color32::from_white_alpha(165),
    );

    // Bottom "Instruments" bar
    let bar_col = if resp.hovered() { Color32::from_rgb(56, 62, 72) } else { Color32::from_rgb(38, 41, 48) };
    p.rect_filled(bot_r, CornerRadius { nw: 0, ne: 0, sw: 3, se: 3 }, bar_col);
    p.text(
        bot_r.center(),
        Align2::CENTER_CENTER,
        if active { "● Loaded" } else { "Load Instrument ▾" },
        regular(9.5),
        if active { GOLD } else { TEXT_MUTED },
    );

    let border = if active {
        Stroke::new(1.5, GOLD)
    } else if resp.hovered() {
        Stroke::new(1.0, CYAN)
    } else {
        Stroke::new(1.0, Color32::from_rgb(52, 56, 64))
    };
    p.rect_stroke(r, 3.0, border, StrokeKind::Inside);
    resp.clicked()
}

fn wallpaper_canvas(
    app: &mut SoundApp,
    ui: &mut Ui,
    tid: TrackId,
    ins: &Insert,
    spec: &mut ZoneInstrumentSpec,
    pst: &mut PerfUiState,
    dirty: &mut bool,
) {
    let h = if pst.design_mode { CANVAS_H - 64.0 } else { CANVAS_H };
    let (rect, bg_resp) = ui.allocate_exact_size(vec2(CANVAS_W, h), Sense::click());
    let p = ui.painter_at(rect);

    // 1. Wallpaper Image or Studio Default Backdrop
    let tex = spec.wallpaper_path.as_deref().and_then(|wp| wallpaper_texture(ui.ctx(), tid, wp));
    if let Some(t) = tex {
        p.image(t.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        // Subtle vignette overlay for knob readability
        p.rect_filled(rect, 3.0, Color32::from_black_alpha(38));
    } else {
        p.rect_filled(rect, 3.0, Color32::from_rgb(20, 26, 34));
        let top_glow = Rect::from_min_size(rect.min, vec2(rect.width(), rect.height() * 0.65));
        p.rect_filled(top_glow, 3.0, Color32::from_rgb(28, 38, 52));
        let bot_bar = Rect::from_min_max(pos2(rect.min.x, rect.max.y - 44.0), rect.max);
        p.rect_filled(bot_bar, 0.0, Color32::from_rgb(16, 18, 22));
        p.text(bot_bar.center(), Align2::CENTER_CENTER, spec.name.to_uppercase(), FontId::proportional(16.0), GOLD);
        if spec.ui_controls.is_empty() {
            p.text(
                pos2(rect.center().x, rect.center().y - 16.0),
                Align2::CENTER_CENTER,
                "Click  Design UI  to add a Wallpaper and drag & drop Knobs / Sliders",
                regular(11.5),
                TEXT_MUTED,
            );
        }
    }

    // Subtle grid when designing
    if pst.design_mode {
        for i in 1..12 {
            let x = rect.min.x + rect.width() * (i as f32 / 12.0);
            p.line_segment([pos2(x, rect.min.y), pos2(x, rect.max.y)], Stroke::new(0.6, Color32::from_white_alpha(22)));
        }
        for j in 1..6 {
            let y = rect.min.y + rect.height() * (j as f32 / 6.0);
            p.line_segment([pos2(rect.min.x, y), pos2(rect.max.x, y)], Stroke::new(0.6, Color32::from_white_alpha(22)));
        }
    }
    p.rect_stroke(rect, 3.0, Stroke::new(1.0, Color32::from_rgb(60, 66, 76)), StrokeKind::Inside);

    if bg_resp.clicked() && pst.design_mode {
        pst.selected_ctrl = None;
    }

    // 2. Render & Interact with Each Placed Knob / Slider Control
    for idx in 0..spec.ui_controls.len() {
        let ctrl = spec.ui_controls[idx].clone();
        let center = pos2(rect.min.x + ctrl.x.clamp(0.05, 0.95) * rect.width(), rect.min.y + ctrl.y.clamp(0.08, 0.92) * rect.height());
        let widget_size = match ctrl.kind {
            UiControlKind::Knob => vec2(ctrl.size.clamp(28.0, 140.0), ctrl.size.clamp(28.0, 140.0)),
            UiControlKind::VSlider => vec2(28.0, ctrl.size.clamp(48.0, 200.0)),
            UiControlKind::HSlider => vec2(ctrl.size.clamp(60.0, 260.0), 26.0),
        };
        let wr = Rect::from_center_size(center, widget_size);
        let id = Id::unique(("zs_ctrl", tid.0, idx));
        let resp = ui.interact(wr, id, Sense::click_and_drag());

        let (val, min_v, max_v, def_v, is_log, val_txt) = param_value(ins, &ctrl.param);
        let norm = if is_log {
            let lo = min_v.max(1e-4).ln();
            let hi = max_v.max(min_v + 1e-4).ln();
            ((val.max(min_v).ln() - lo) / (hi - lo)).clamp(0.0, 1.0)
        } else {
            ((val - min_v) / (max_v - min_v).max(1e-6)).clamp(0.0, 1.0)
        };

        if pst.design_mode {
            if resp.clicked() || resp.drag_started() {
                pst.selected_ctrl = Some(idx);
            }
            if resp.dragged() {
                let delta = resp.drag_delta();
                let c_mut = &mut spec.ui_controls[idx];
                c_mut.x = (c_mut.x + delta.x / rect.width().max(1.0)).clamp(0.05, 0.95);
                c_mut.y = (c_mut.y + delta.y / rect.height().max(1.0)).clamp(0.08, 0.92);
                *dirty = true;
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
        } else {
            // Live performance interaction!
            if resp.double_clicked() {
                set_inst_param(app, tid, &ctrl.param, def_v);
            } else if resp.dragged() {
                let delta = resp.drag_delta();
                let sens = if ui.input(|i| i.modifiers.shift) { 0.0018 } else { 0.006 };
                let dn = match ctrl.kind {
                    UiControlKind::HSlider => delta.x * sens,
                    UiControlKind::Knob | UiControlKind::VSlider => -delta.y * sens,
                };
                let next_norm = (norm + dn).clamp(0.0, 1.0);
                let next_v = if is_log {
                    let lo = min_v.max(1e-4).ln();
                    let hi = max_v.max(min_v + 1e-4).ln();
                    (lo + next_norm * (hi - lo)).exp()
                } else {
                    min_v + next_norm * (max_v - min_v)
                };
                set_inst_param(app, tid, &ctrl.param, next_v.clamp(min_v, max_v));
            }
        }

        let accent = Color32::from_rgb(ctrl.color[0], ctrl.color[1], ctrl.color[2]);
        let selected = pst.design_mode && pst.selected_ctrl == Some(idx);
        paint_placed_control(&p, wr, &ctrl, norm, &val_txt, accent, selected);
    }
}

fn paint_placed_control(p: &egui::Painter, wr: Rect, ctrl: &UiControlSpec, norm: f32, val_txt: &str, accent: Color32, selected: bool) {
    match ctrl.kind {
        UiControlKind::Knob => {
            let c = wr.center();
            let r = wr.width() * 0.46;
            // Drop shadow & dark metallic housing
            p.circle_filled(pos2(c.x, c.y + 2.0), r + 2.0, Color32::from_black_alpha(120));
            p.circle_filled(c, r, Color32::from_rgb(28, 32, 38));
            let a0 = 135.0_f32.to_radians();
            let sweep = 270.0_f32.to_radians();
            let steps = 28;
            let bg_arc: Vec<egui::Pos2> = (0..=steps)
                .map(|i| {
                    let a = a0 + sweep * (i as f32 / steps as f32);
                    pos2(c.x + a.cos() * (r * 0.88), c.y + a.sin() * (r * 0.88))
                })
                .collect();
            p.add(Shape::line(bg_arc, Stroke::new(3.0, Color32::from_rgb(16, 18, 22))));
            if norm > 0.005 {
                let act = ((norm * steps as f32).round() as usize).max(1);
                let fg_arc: Vec<egui::Pos2> = (0..=act)
                    .map(|i| {
                        let a = a0 + sweep * (i as f32 / steps as f32);
                        pos2(c.x + a.cos() * (r * 0.88), c.y + a.sin() * (r * 0.88))
                    })
                    .collect();
                p.add(Shape::line(fg_arc, Stroke::new(3.2, accent)));
            }
            p.circle_filled(c, r * 0.68, Color32::from_rgb(46, 52, 60));
            p.circle_stroke(c, r * 0.68, Stroke::new(1.2, accent.gamma_multiply(0.75)));
            let ang = a0 + sweep * norm;
            p.line_segment(
                [pos2(c.x + ang.cos() * (r * 0.22), c.y + ang.sin() * (r * 0.22)), pos2(c.x + ang.cos() * (r * 0.64), c.y + ang.sin() * (r * 0.64))],
                Stroke::new(2.2, TEXT_HI),
            );
        }
        UiControlKind::VSlider => {
            let track = Rect::from_center_size(wr.center(), vec2(8.0, wr.height() - 8.0));
            p.rect_filled(wr.expand(2.0), 4.0, Color32::from_black_alpha(95));
            p.rect_filled(track, 4.0, Color32::from_rgb(18, 22, 28));
            let y = track.max.y - norm * track.height();
            p.rect_filled(Rect::from_min_max(pos2(track.min.x, y), track.max), 3.0, accent);
            p.rect_filled(Rect::from_center_size(pos2(track.center().x, y), vec2(22.0, 9.0)), 2.5, Color32::from_rgb(214, 220, 228));
            p.rect_stroke(
                Rect::from_center_size(pos2(track.center().x, y), vec2(22.0, 9.0)),
                2.5,
                Stroke::new(1.0, Color32::from_rgb(40, 44, 52)),
                StrokeKind::Inside,
            );
        }
        UiControlKind::HSlider => {
            let track = Rect::from_center_size(wr.center(), vec2(wr.width() - 8.0, 8.0));
            p.rect_filled(wr.expand(2.0), 4.0, Color32::from_black_alpha(95));
            p.rect_filled(track, 4.0, Color32::from_rgb(18, 22, 28));
            let x = track.min.x + norm * track.width();
            p.rect_filled(Rect::from_min_max(track.min, pos2(x, track.max.y)), 3.0, accent);
            p.rect_filled(Rect::from_center_size(pos2(x, track.center().y), vec2(9.0, 20.0)), 2.5, Color32::from_rgb(214, 220, 228));
        }
    }

    // Label pill below & value readout above
    let lbl_pos = pos2(wr.center().x, wr.max.y + 9.0);
    let lbl_bg = Rect::from_center_size(lbl_pos, vec2((ctrl.label.len() as f32 * 6.8 + 12.0).max(40.0), 15.0));
    p.rect_filled(lbl_bg, 3.0, Color32::from_black_alpha(165));
    p.text(lbl_pos, Align2::CENTER_CENTER, &ctrl.label, bold(9.5), TEXT_HI);

    let val_pos = pos2(wr.center().x, wr.min.y - 8.0);
    let val_bg = Rect::from_center_size(val_pos, vec2((val_txt.len() as f32 * 6.0 + 10.0).max(34.0), 13.0));
    p.rect_filled(val_bg, 2.0, Color32::from_black_alpha(150));
    p.text(val_pos, Align2::CENTER_CENTER, val_txt, mono(8.5), accent);

    if selected {
        p.rect_stroke(wr.expand(4.0), 4.0, Stroke::new(1.8, GOLD), StrokeKind::Outside);
    }
}

fn design_toolbar(app: &mut SoundApp, ui: &mut Ui, spec: &mut ZoneInstrumentSpec, pst: &mut PerfUiState, dirty: &mut bool) {
    egui::Frame::new()
        .fill(RACK_HDR)
        .stroke(Stroke::new(1.0, Color32::from_rgb(76, 66, 40)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(CANVAS_W - 16.0);
            ui.horizontal(|ui| {
                let can_pick = app.services.pick_open.is_some();
                if ui.add_enabled(can_pick, egui::Button::new("Set Wallpaper…")).clicked()
                    && let Some(pick) = &app.services.pick_open
                    && let Some(path) = pick("mix.zone_sampler_pick_wallpaper", &["png", "jpg", "jpeg", "webp"])
                    && let Ok(p) = crate::dialogs::unicode(&path)
                {
                    spec.wallpaper_path = Some(p.to_string());
                    *dirty = true;
                }
                if spec.wallpaper_path.is_some() && ui.small_button("Clear Wallpaper").clicked() {
                    spec.wallpaper_path = None;
                    *dirty = true;
                }
                ui.separator();
                if ui.small_button("+ Knob").clicked() {
                    let n = spec.ui_controls.len();
                    spec.ui_controls.push(UiControlSpec {
                        label: "Cutoff".into(),
                        kind: UiControlKind::Knob,
                        param: "cutoff".into(),
                        x: (0.20 + (n as f32 * 0.14)) % 0.80,
                        y: 0.50,
                        size: 56.0,
                        color: CONTROL_SWATCHES[n % CONTROL_SWATCHES.len()],
                    });
                    pst.selected_ctrl = Some(spec.ui_controls.len() - 1);
                    *dirty = true;
                }
                if ui.small_button("+ V-Slider").clicked() {
                    let n = spec.ui_controls.len();
                    spec.ui_controls.push(UiControlSpec {
                        label: "Dynamics".into(),
                        kind: UiControlKind::VSlider,
                        param: "volume".into(),
                        x: (0.18 + (n as f32 * 0.14)) % 0.82,
                        y: 0.50,
                        size: 116.0,
                        color: CONTROL_SWATCHES[n % CONTROL_SWATCHES.len()],
                    });
                    pst.selected_ctrl = Some(spec.ui_controls.len() - 1);
                    *dirty = true;
                }
                if ui.small_button("+ H-Slider").clicked() {
                    let n = spec.ui_controls.len();
                    spec.ui_controls.push(UiControlSpec {
                        label: "Pan".into(),
                        kind: UiControlKind::HSlider,
                        param: "pan".into(),
                        x: 0.50,
                        y: (0.25 + (n as f32 * 0.15)) % 0.80,
                        size: 120.0,
                        color: CONTROL_SWATCHES[n % CONTROL_SWATCHES.len()],
                    });
                    pst.selected_ctrl = Some(spec.ui_controls.len() - 1);
                    *dirty = true;
                }
                if ui.small_button("Reset Preset").clicked() {
                    spec.ui_controls = default_controls();
                    pst.selected_ctrl = Some(0);
                    *dirty = true;
                }
            });

            if let Some(sel) = pst.selected_ctrl
                && let Some(ctrl) = spec.ui_controls.get_mut(sel)
            {
                ui.add_space(4.0);
                let mut delete_sel = false;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Label:").size(10.0).color(TEXT_MUTED));
                    if ui.add(egui::TextEdit::singleline(&mut ctrl.label).desired_width(84.0)).changed() {
                        *dirty = true;
                    }
                    ui.label(RichText::new("Target:").size(10.0).color(TEXT_MUTED));
                    let cur_name = BINDABLE_PARAMS.iter().find(|(id, _)| *id == ctrl.param).map_or(ctrl.param.as_str(), |(_, n)| *n);
                    egui::ComboBox::from_id_salt(("zs_ctrl_param", sel)).width(92.0).selected_text(cur_name).show_ui(ui, |ui| {
                        for &(pid, pname) in BINDABLE_PARAMS {
                            if ui.selectable_value(&mut ctrl.param, pid.to_string(), pname).changed() {
                                ctrl.label = pname.to_string();
                                *dirty = true;
                            }
                        }
                    });
                    ui.label(RichText::new("Size:").size(10.0).color(TEXT_MUTED));
                    if ui.add(egui::DragValue::new(&mut ctrl.size).range(30.0..=200.0).speed(1.0).fixed_decimals(0)).changed() {
                        *dirty = true;
                    }
                    for sw in CONTROL_SWATCHES {
                        let col = Color32::from_rgb(sw[0], sw[1], sw[2]);
                        let (sr, sresp) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::click());
                        ui.painter().circle_filled(sr.center(), 5.5, col);
                        if ctrl.color == sw {
                            ui.painter().circle_stroke(sr.center(), 6.0, Stroke::new(1.5, Color32::WHITE));
                        }
                        if sresp.clicked() {
                            ctrl.color = sw;
                            *dirty = true;
                        }
                    }
                    if ui.small_button("Delete").clicked() {
                        delete_sel = true;
                    }
                });
                if delete_sel {
                    spec.ui_controls.remove(sel);
                    pst.selected_ctrl = None;
                    *dirty = true;
                }
            }
        });
}
