//! Logic Pro-style Piano Roll Editor: local bar, left Time/Scale/Velocity inspector,
//! bar ruler + mint-green MIDI region bar, realistic vertical piano keyboard, velocity-colored
//! MIDI note events with inner velocity bars, and collapsible velocity lane.

use crate::SoundApp;
use crate::icons;
use crate::theme::{Tokens, bold, mono, regular, rgb};
use egui::{Align2, Color32, CornerRadius, CursorIcon, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_model::{ClipContent, ClipId, Tool, TrackId};
use soundcraft_time::TICKS_PER_QUARTER;

const INSP_W: f32 = 186.0;
const LOCAL_BAR_H: f32 = 26.0;
const RULER_H: f32 = 18.0;
const REGION_BAR_H: f32 = 16.0;
const KEY_W: f32 = 38.0;
const VEL_H: f32 = 64.0;

/// Quantize grid division choices in the Piano Roll Inspector.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QuantizeDiv {
    Quarter,
    Eighth,
    #[default]
    Sixteenth,
    ThirtySecond,
    EighthTriplet,
    SixteenthTriplet,
}

impl QuantizeDiv {
    const ALL: [Self; 6] = [Self::Quarter, Self::Eighth, Self::Sixteenth, Self::ThirtySecond, Self::EighthTriplet, Self::SixteenthTriplet];

    const fn label(self) -> &'static str {
        match self {
            Self::Quarter => "1/4 Note",
            Self::Eighth => "1/8 Note",
            Self::Sixteenth => "1/16 Note",
            Self::ThirtySecond => "1/32 Note",
            Self::EighthTriplet => "1/8 Triplet",
            Self::SixteenthTriplet => "1/16 Triplet",
        }
    }

    const fn ticks(self) -> i64 {
        match self {
            Self::Quarter => TICKS_PER_QUARTER,
            Self::Eighth => TICKS_PER_QUARTER / 2,
            Self::Sixteenth => TICKS_PER_QUARTER / 4,
            Self::ThirtySecond => TICKS_PER_QUARTER / 8,
            Self::EighthTriplet => TICKS_PER_QUARTER / 3,
            Self::SixteenthTriplet => TICKS_PER_QUARTER / 6,
        }
    }
}

/// Musical scales for Scale Quantize and Snap To Scale.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ScaleKind {
    #[default]
    Chromatic,
    Major,
    NaturalMinor,
    Pentatonic,
    Blues,
    Dorian,
}

impl ScaleKind {
    const ALL: [Self; 6] = [Self::Chromatic, Self::Major, Self::NaturalMinor, Self::Pentatonic, Self::Blues, Self::Dorian];

    const fn label(self) -> &'static str {
        match self {
            Self::Chromatic => "Chromatic",
            Self::Major => "Major (Ionian)",
            Self::NaturalMinor => "Natural Minor",
            Self::Pentatonic => "Pentatonic",
            Self::Blues => "Blues",
            Self::Dorian => "Dorian",
        }
    }

    const fn intervals(self) -> &'static [i32] {
        match self {
            Self::Chromatic => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            Self::Major => &[0, 2, 4, 5, 7, 9, 11],
            Self::NaturalMinor => &[0, 2, 3, 5, 7, 8, 10],
            Self::Pentatonic => &[0, 2, 4, 7, 9],
            Self::Blues => &[0, 3, 5, 6, 7, 10],
            Self::Dorian => &[0, 2, 3, 5, 7, 9, 10],
        }
    }
}

const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// Snap `pitch` to the nearest pitch in the chosen `(root, scale)`.
pub(crate) fn snap_pitch_to_scale(pitch: i32, root: Option<u8>, scale: ScaleKind) -> i32 {
    let Some(r) = root else { return pitch.clamp(0, 127) };
    let intervals = scale.intervals();
    let rel = (pitch - i32::from(r)).rem_euclid(12);
    if intervals.contains(&rel) {
        return pitch.clamp(0, 127);
    }
    let mut best_delta = 0;
    let mut best_dist = 12;
    for &iv in intervals {
        let mut d = iv - rel;
        if d > 6 {
            d -= 12;
        } else if d < -6 {
            d += 12;
        }
        if d.abs() < best_dist {
            best_dist = d.abs();
            best_delta = d;
        }
    }
    (pitch + best_delta).clamp(0, 127)
}

/// Logic Pro velocity heat spectrum: cool blue (soft) -> teal -> green -> olive -> orange -> red (loud).
pub(crate) fn velocity_color(velocity: u8) -> Color32 {
    let v = f32::from(velocity.clamp(1, 127)) / 127.0;
    let stops: [(f32, [u8; 3]); 6] = [
        (0.00, [52, 124, 212]),
        (0.28, [44, 174, 166]),
        (0.52, [68, 188, 92]),
        (0.72, [154, 178, 54]),
        (0.86, [218, 114, 46]),
        (1.00, [236, 46, 42]),
    ];
    for w in stops.windows(2) {
        let (t0, c0) = w[0];
        let (t1, c1) = w[1];
        if v <= t1 {
            let f = ((v - t0) / (t1 - t0).max(0.001)).clamp(0.0, 1.0);
            let lerp = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * f).round() as u8;
            return Color32::from_rgb(lerp(c0[0], c1[0]), lerp(c0[1], c1[1]), lerp(c0[2], c1[2]));
        }
    }
    Color32::from_rgb(236, 46, 42)
}

/// Active vertical drag editing one or more notes' velocities directly on the roll.
#[derive(Debug, Clone)]
pub struct VelocityDrag {
    pub start_y: f32,
    pub targets: Vec<(usize, u8)>,
    pub current: u8,
}

#[derive(Debug, Clone)]
pub struct MidiEditorState {
    pub selected: Vec<usize>,
    pub drag: Option<NoteDrag>,
    pub vel_drag: Option<VelocityDrag>,
    pub scroll: f32,
    pub clip: Option<ClipId>,
    /// Rubber-band selection start (screen position).
    pub band: Option<egui::Pos2>,
    /// Note row height in logical points (vertical zoom).
    pub row_h: f32,
    /// Horizontal zoom multiplier (1.0 fits clip to viewport).
    pub h_zoom: f32,
    /// Horizontal scroll offset in logical points.
    pub h_scroll: f32,
    /// Time quantize division, strength (0..100), swing (50..100).
    pub quantize_div: QuantizeDiv,
    pub quantize_strength: f32,
    pub quantize_swing: f32,
    /// Scale quantize root (`None` = Off), scale kind, and Snap To Scale toggle.
    pub scale_root: Option<u8>,
    pub scale_kind: ScaleKind,
    pub snap_to_scale: bool,
    /// Local bar toggles.
    pub snap_enabled: bool,
    pub midi_out: bool,
    pub catch_playhead: bool,
    pub link_enabled: bool,
    pub show_velocity_lane: bool,
    /// Dedicated Velocity Tool mode (drag up/down on any note to change its volume).
    pub velocity_tool: bool,
    /// Active drag anchor tick when sweeping the yellow Cycle/Loop bar on the ruler.
    pub cycle_drag: Option<i64>,
    /// Scheduled auto note-off for Piano Roll note auditioning: `(track, pitch, release_at_uptime)`.
    pub audition_off: Option<(TrackId, u8, f64)>,
    /// Last auditioned pitch during a vertical note drag, so we only re-trigger on pitch changes.
    pub drag_last_pitch: Option<u8>,
    /// Currently pressed key on the vertical piano keyboard: `(track, pitch)`.
    pub key_held: Option<(TrackId, u8)>,
    /// Hovered (pitch, tick) for the top LCD readout.
    pub hovered: Option<(u8, i64)>,
    /// Copied MIDI notes (with `start` normalized relative to the earliest copied note).
    pub note_clipboard: Vec<soundcraft_midi::Note>,
    /// Musical tick span of `note_clipboard` (`max_end - min_start`), used for consecutive repeats.
    pub clipboard_span: i64,
}

impl Default for MidiEditorState {
    fn default() -> Self {
        Self {
            selected: Vec::new(),
            drag: None,
            vel_drag: None,
            scroll: 0.0,
            clip: None,
            band: None,
            row_h: 14.0,
            h_zoom: 1.0,
            h_scroll: 0.0,
            quantize_div: QuantizeDiv::Sixteenth,
            quantize_strength: 100.0,
            quantize_swing: 50.0,
            scale_root: None,
            scale_kind: ScaleKind::Chromatic,
            snap_to_scale: false,
            snap_enabled: true,
            midi_out: true,
            catch_playhead: true,
            link_enabled: true,
            show_velocity_lane: true,
            velocity_tool: false,
            cycle_drag: None,
            audition_off: None,
            drag_last_pitch: None,
            key_held: None,
            hovered: None,
            note_clipboard: Vec::new(),
            clipboard_span: 0,
        }
    }
}

impl MidiEditorState {
    /// Start editing `id`. Note indices only mean something inside one clip, so the selection and
    /// any gesture in progress are dropped when the clip changes.
    fn switch_clip(&mut self, id: ClipId) {
        if self.clip != Some(id) {
            self.selected.clear();
            self.drag = None;
            self.vel_drag = None;
            self.band = None;
            self.h_scroll = 0.0;
        }
        self.clip = Some(id);
    }
}

/// The end of a note a drag trims.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteEnd {
    Start,
    End,
}

#[derive(Debug, Clone)]
pub struct NoteDrag {
    pub index: usize,
    /// The end being trimmed, or `None` when the drag moves the notes.
    pub trim: Option<NoteEnd>,
    pub start: egui::Pos2,
    pub dx_ticks: i64,
    pub dy_semi: i64,
}

/// The MIDI clip being edited: the first selected MIDI clip, else a MIDI clip under the insertion
/// point on a selected track.
pub fn target_clip(app: &SoundApp) -> Option<ClipId> {
    let s = app.engine.session();
    for id in &s.edit.selected_clips {
        if let Some((_, c)) = s.find_clip(*id)
            && matches!(c.content, ClipContent::Midi { .. })
        {
            return Some(*id);
        }
    }
    let at = s.edit.selection.start;
    s.tracks
        .iter()
        .filter(|t| s.edit.selected_tracks.contains(&t.id) && t.kind.is_midi())
        .flat_map(|t| t.clips().iter())
        .find(|c| c.range().contains(at) || c.range().overlaps(&s.edit.selection))
        .or_else(|| s.tracks.iter().filter(|t| s.edit.selected_tracks.contains(&t.id) && t.kind.is_midi()).flat_map(|t| t.clips().iter()).next())
        .map(|c| c.id)
}

fn is_black(p: i32) -> bool {
    matches!(p.rem_euclid(12), 1 | 3 | 6 | 8 | 10)
}

/// How far into a note `width` points wide each end's trim zone reaches: a third of the note, at
/// most 8 points.
fn trim_zone(width: f32) -> f32 {
    (width / 3.0).min(8.0)
}

/// A note's start and length after trimming `end` by `dx` ticks.
fn trimmed(start: i64, length: i64, end: NoteEnd, dx: i64, grid_ticks: i64, room: (i64, i64)) -> (i64, i64) {
    let min = grid_ticks.min(length).max(1);
    let stop = start.saturating_add(length);
    match end {
        NoteEnd::End => (start, length.saturating_add(dx).max(min).min(room.1.max(stop).saturating_sub(start))),
        NoteEnd::Start => {
            let s = start.saturating_add(dx).min(stop.saturating_sub(min)).max(room.0.min(start).max(0));
            (s, stop.saturating_sub(s))
        }
    }
}

/// The span note `i` may grow into by trimming: up to its neighbours of the same pitch and channel.
fn trim_room(notes: &[soundcraft_midi::Note], i: usize) -> (i64, i64) {
    let Some(n) = notes.get(i) else { return (0, i64::MAX) };
    let same = notes.iter().enumerate().filter(|(j, m)| *j != i && m.pitch == n.pitch && m.channel == n.channel).map(|(_, m)| m);
    let (mut lo, mut hi) = (0, i64::MAX);
    for m in same {
        if m.start < n.start {
            lo = lo.max(m.start.saturating_add(m.length));
            if m.start.saturating_add(m.length) > n.start.saturating_add(n.length) {
                hi = hi.min(n.start.saturating_add(n.length));
            }
        } else {
            hi = hi.min(m.start);
        }
    }
    (lo, hi)
}

/// The selection after the engine re-sorted the notes.
fn reselected(notes: &[soundcraft_midi::Note], others: &[soundcraft_midi::Note], edited: usize) -> Vec<usize> {
    let mut out = vec![edited];
    let mut left: Vec<soundcraft_midi::Note> = others.to_vec();
    for (i, n) in notes.iter().enumerate() {
        if i != edited
            && let Some(k) = left.iter().position(|o| o == n)
        {
            left.remove(k);
            out.push(i);
        }
    }
    out
}

/// Geometry shared by the roll's background, notes, pointer/key handlers and velocity lane.
struct Roll<'a> {
    sequence: &'a soundcraft_midi::Sequence,
    roll: Rect,
    keys: Rect,
    vel: Rect,
    px_per_tick: f32,
    len_ticks: i64,
    scroll: f32,
    h_scroll: f32,
    row_h: f32,
    grid_ticks: i64,
    snap_enabled: bool,
    rows: i32,
}

impl Roll<'_> {
    fn x_of(&self, tk: i64) -> f32 {
        self.roll.min.x + tk as f32 * self.px_per_tick - self.h_scroll
    }

    fn tick_at(&self, x: f32) -> f32 {
        (x - self.roll.min.x + self.h_scroll) / self.px_per_tick.max(0.0001)
    }

    fn y_of(&self, pitch: i32) -> f32 {
        self.roll.min.y + (127 - pitch) as f32 * self.row_h - self.scroll
    }

    fn pitch_at(&self, y: f32) -> i32 {
        127 - ((y - self.roll.min.y + self.scroll) / self.row_h).floor() as i32
    }

    fn note_rect(&self, start: i64, length: i64, pitch: i32) -> Rect {
        let y = self.y_of(pitch);
        let x0 = self.x_of(start);
        let x1 = self.x_of(start.saturating_add(length)).max(x0 + 4.0);
        Rect::from_min_max(pos2(x0, y), pos2(x1, y + self.row_h))
    }

    fn hit(&self, pos: egui::Pos2) -> Option<(usize, Option<NoteEnd>)> {
        self.sequence.notes.iter().enumerate().rev().find_map(|(i, n)| {
            let r = self.note_rect(n.start, n.length, i32::from(n.pitch));
            let zone = trim_zone(r.width());
            let end = if pos.x >= r.max.x - zone {
                Some(NoteEnd::End)
            } else if pos.x <= r.min.x + zone {
                Some(NoteEnd::Start)
            } else {
                None
            };
            r.contains(pos).then_some((i, end))
        })
    }

    fn snap(&self, tk: f32) -> i64 {
        if self.snap_enabled { ((tk / self.grid_ticks as f32).round() as i64) * self.grid_ticks } else { tk.round() as i64 }
    }
}

/// Audition a MIDI note through `track`'s instrument when MIDI Out is enabled, scheduling a clean note-off.
pub(crate) fn audition_note(app: &mut SoundApp, track: TrackId, pitch: u8, velocity: u8) {
    if !app.midi.midi_out {
        return;
    }
    if let Some((prev_t, prev_p, _)) = app.midi.audition_off.take()
        && let Some(player) = &app.player
    {
        player.audition_note(prev_t, prev_p, 0);
    }
    let pitch = pitch.min(127);
    let vel = velocity.clamp(1, 127);
    if let Some(player) = &app.player {
        player.audition_note(track, pitch, vel);
    }
    app.midi.audition_off = Some((track, pitch, app.uptime + 0.28));
}

/// Copy the selected notes of `cid` into the MIDI Editor note clipboard.
pub(crate) fn copy_selected_notes(app: &mut SoundApp, cid: ClipId) -> bool {
    if app.midi.selected.is_empty() {
        return false;
    }
    let notes: Vec<soundcraft_midi::Note> = {
        let Some((_, clip)) = app.engine.session().find_clip(cid) else { return false };
        let ClipContent::Midi { sequence } = &clip.content else { return false };
        app.midi.selected.iter().filter_map(|&i| sequence.notes.get(i).copied()).collect()
    };
    if notes.is_empty() {
        return false;
    }
    let min_start = notes.iter().map(|n| n.start).min().unwrap_or(0);
    let max_end = notes.iter().map(|n| n.start.saturating_add(n.length)).max().unwrap_or(min_start);
    app.midi.note_clipboard = notes
        .into_iter()
        .map(|mut n| {
            n.start = n.start.saturating_sub(min_start);
            n
        })
        .collect();
    app.midi.clipboard_span = (max_end - min_start).max(1);
    app.ui.status = format!("Copied {} note{}", app.midi.note_clipboard.len(), if app.midi.note_clipboard.len() == 1 { "" } else { "s" });
    true
}

/// Cut the selected notes of `cid` into the MIDI Editor note clipboard.
pub(crate) fn cut_selected_notes(app: &mut SoundApp, cid: ClipId) -> bool {
    if !copy_selected_notes(app, cid) {
        return false;
    }
    let _ = app.run("midi.note_delete", json!({"clip": cid.0, "indices": app.midi.selected}));
    app.midi.selected.clear();
    true
}

/// Paste notes from the MIDI Editor clipboard into `cid` at `target_tick` and select the pasted notes.
fn paste_notes_at(app: &mut SoundApp, cid: ClipId, target_tick: i64) -> bool {
    if app.midi.note_clipboard.is_empty() {
        return false;
    }
    let at = target_tick.max(0);
    let payload: Vec<serde_json::Value> = app
        .midi
        .note_clipboard
        .iter()
        .map(|n| {
            json!({
                "pitch": n.pitch,
                "start_ticks": at.saturating_add(n.start),
                "length_ticks": n.length,
                "velocity": n.velocity,
                "channel": n.channel,
            })
        })
        .collect();
    let count = payload.len();
    if let Ok(v) = app.run("midi.notes_paste", json!({"clip": cid.0, "notes": payload, "extend_clip": true})) {
        app.midi.selected = serde_json::from_value(v["indices"].clone()).unwrap_or_default();
        app.ui.status = format!("Pasted {count} note{}", if count == 1 { "" } else { "s" });
        true
    } else {
        false
    }
}

/// Smart paste: pastes at the playhead when moved inside the clip, or immediately after the current
/// note selection when chaining repeats (Cmd+C, Cmd+V, Cmd+V…).
pub(crate) fn paste_notes(app: &mut SoundApp, cid: ClipId) -> bool {
    if app.midi.note_clipboard.is_empty() {
        return false;
    }
    let grid = app.midi.quantize_div.ticks().max(1);
    let snap = |t: i64| if app.midi.snap_enabled { ((t + grid / 2) / grid) * grid } else { t };
    let snap_up = |t: i64| if app.midi.snap_enabled { ((t + grid - 1) / grid) * grid } else { t };
    let (ph_tick, sel_bounds) = {
        let s = app.engine.session();
        let Some((_, clip)) = s.find_clip(cid) else { return false };
        let base_tick = s.tempo.samples_to_ticks(clip.start, s.sample_rate);
        let ph = s.tempo.samples_to_ticks(app.position(), s.sample_rate) - base_tick;
        let bounds = match &clip.content {
            ClipContent::Midi { sequence } if !app.midi.selected.is_empty() => {
                let mut lo = i64::MAX;
                let mut hi = i64::MIN;
                for &i in &app.midi.selected {
                    if let Some(n) = sequence.notes.get(i) {
                        lo = lo.min(n.start);
                        hi = hi.max(n.start.saturating_add(n.length));
                    }
                }
                (lo <= hi).then_some((lo, hi))
            }
            _ => None,
        };
        (ph, bounds)
    };
    let target = match sel_bounds {
        Some((lo, hi)) if ph_tick < 0 || (snap(ph_tick) - snap(lo)).abs() < grid => snap_up(hi).max(lo + grid),
        _ => snap(ph_tick.max(0)),
    };
    paste_notes_at(app, cid, target)
}

/// Duplicate / repeat the selected notes immediately after the selection end (Cmd+D).
pub(crate) fn duplicate_selected_notes(app: &mut SoundApp, cid: ClipId) -> bool {
    if !copy_selected_notes(app, cid) {
        return false;
    }
    let grid = app.midi.quantize_div.ticks().max(1);
    let snap_up = |t: i64| if app.midi.snap_enabled { ((t + grid - 1) / grid) * grid } else { t };
    let next_start = {
        let Some((_, clip)) = app.engine.session().find_clip(cid) else { return false };
        let ClipContent::Midi { sequence } = &clip.content else { return false };
        let mut lo = i64::MAX;
        let mut hi = i64::MIN;
        for &i in &app.midi.selected {
            if let Some(n) = sequence.notes.get(i) {
                lo = lo.min(n.start);
                hi = hi.max(n.start.saturating_add(n.length));
            }
        }
        if lo > hi {
            return false;
        }
        snap_up(hi).max(lo + grid)
    };
    paste_notes_at(app, cid, next_start)
}

/// Release any scheduled audition note once its preview duration has elapsed.
pub(crate) fn tick_audition(app: &mut SoundApp, ctx: &egui::Context) {
    if let Some((track, pitch, until)) = app.midi.audition_off {
        if app.uptime >= until {
            if let Some(player) = &app.player {
                player.audition_note(track, pitch, 0);
            }
            app.midi.audition_off = None;
        } else {
            ctx.request_repaint_after_secs((until - app.uptime).clamp(0.01, 0.3) as f32);
        }
    }
}

/// Draw the full Logic Pro-style Piano Roll Editor.
pub fn show(app: &mut SoundApp, ui: &mut Ui) {
    tick_audition(app, ui.ctx());
    ui.take_available_space();
    let t = Tokens::current();
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, t.panel_bg);

    let bar = Rect::from_min_size(full.min, vec2(full.width(), LOCAL_BAR_H));
    let Some(cid) = target_clip(app) else {
        draw_local_bar(app, ui, bar, None, TICKS_PER_QUARTER / 4);
        empty_state(app, ui, full, bar);
        return;
    };
    let Some((track_id, clip)) = app.engine.session().find_clip(cid).map(|(tr, c)| (tr, c.clone())) else {
        return;
    };
    let ClipContent::Midi { sequence } = &clip.content else {
        return;
    };
    let (track_name, track_color) =
        app.engine.session().track(track_id).map_or_else(|| ("Track".to_string(), [96, 196, 112]), |tr| (tr.name.clone(), tr.color));

    let grid_ticks = app.midi.quantize_div.ticks().max(1);
    draw_local_bar(app, ui, bar, Some(cid), grid_ticks);

    // Split below local bar into Left Inspector (186 pt) and Right Piano Roll Workspace.
    let body = Rect::from_min_max(pos2(full.min.x, bar.max.y), full.max);
    let insp_r = Rect::from_min_max(body.min, pos2((body.min.x + INSP_W).min(body.max.x), body.max.y));
    let right_r = Rect::from_min_max(pos2(insp_r.max.x, body.min.y), body.max);

    draw_inspector(app, ui, insp_r, InspectorRegion { cid, clip_name: &clip.name, track_name: &track_name, track_color, sequence });

    let s = app.engine.session_arc();
    let sr = s.sample_rate;
    let base_tick = s.tempo.samples_to_ticks(clip.start, sr);
    let len_ticks = (s.tempo.samples_to_ticks(clip.end(), sr) - base_tick).max(TICKS_PER_QUARTER * 4);
    let vel_space = if app.midi.show_velocity_lane { VEL_H + 4.0 } else { 0.0 };

    let ruler_r = Rect::from_min_max(pos2(right_r.min.x + KEY_W, right_r.min.y), pos2(right_r.max.x, right_r.min.y + RULER_H));
    let region_r = Rect::from_min_max(pos2(right_r.min.x + KEY_W, ruler_r.max.y), pos2(right_r.max.x, ruler_r.max.y + REGION_BAR_H));
    let roll = Rect::from_min_max(pos2(right_r.min.x + KEY_W, region_r.max.y), pos2(right_r.max.x, right_r.max.y - vel_space));
    let keys = Rect::from_min_max(pos2(right_r.min.x, roll.min.y), pos2(roll.min.x, roll.max.y));
    let vel = Rect::from_min_max(pos2(roll.min.x, roll.max.y + 4.0), pos2(roll.max.x, right_r.max.y - 2.0));

    // Top-left corner square above the piano keyboard.
    let corner = Rect::from_min_max(right_r.min, pos2(roll.min.x, roll.min.y));
    ui.painter().rect_filled(corner, 0.0, t.panel_bg2);
    ui.painter().line_segment([pos2(corner.max.x, corner.min.y), pos2(corner.max.x, corner.max.y)], Stroke::new(1.0, t.border));
    ui.painter().line_segment([pos2(corner.min.x, corner.max.y), pos2(corner.max.x, corner.max.y)], Stroke::new(1.0, t.border));

    let row_h = app.midi.row_h.clamp(8.0, 24.0);
    let rows = (roll.height() / row_h).floor() as i32;
    if app.midi.clip != Some(cid) {
        let hi = sequence.notes.iter().map(|n| i32::from(n.pitch)).max().unwrap_or(72);
        let lo = sequence.notes.iter().map(|n| i32::from(n.pitch)).min().unwrap_or(48);
        app.midi.scroll = (127 - (hi + lo) / 2 - rows / 2) as f32 * row_h;
        app.midi.switch_clip(cid);
    }
    if ui.rect_contains_pointer(roll) {
        let delta = ui.input(|i| i.smooth_scroll_delta);
        app.midi.scroll -= delta.y;
        app.midi.h_scroll -= delta.x;
    }
    app.midi.scroll = app.midi.scroll.clamp(0.0, (128.0 * row_h - roll.height()).max(0.0));
    let px_per_tick = (roll.width() / len_ticks as f32) * app.midi.h_zoom.clamp(0.5, 4.0);
    let max_h_scroll = (len_ticks as f32 * px_per_tick - roll.width()).max(0.0);
    app.midi.h_scroll = app.midi.h_scroll.clamp(0.0, max_h_scroll);

    let g = Roll {
        sequence,
        roll,
        keys,
        vel,
        px_per_tick,
        len_ticks,
        scroll: app.midi.scroll,
        h_scroll: app.midi.h_scroll,
        row_h,
        grid_ticks,
        snap_enabled: app.midi.snap_enabled,
        rows,
    };

    // Update live hovered pitch/position readout for the top LCD.
    if let Some(p) = ui.ctx().pointer_latest_pos().filter(|p| roll.contains(*p)) {
        let pitch = g.pitch_at(p.y).clamp(0, 127) as u8;
        let tk = g.tick_at(p.x).max(0.0) as i64;
        app.midi.hovered = Some((pitch, tk));
    }

    draw_bar_ruler_and_region(app, ui, ruler_r, region_r, &g, &clip.name, base_tick);

    let painter = ui.painter().with_clip_rect(roll.union(keys));
    draw_roll_background(&painter, &g);
    draw_notes(app, &painter, &g);

    // Vertical playhead line across the Piano Roll when playing inside this clip.
    let play_tick = s.tempo.samples_to_ticks(app.position(), sr) - base_tick;
    if play_tick >= 0 && play_tick <= len_ticks {
        let px = g.x_of(play_tick);
        if px >= roll.min.x && px <= roll.max.x {
            let col = if app.engine.transport.recording { t.rec } else { Color32::from_rgb(230, 234, 240) };
            ui.painter().line_segment([pos2(px, ruler_r.min.y), pos2(px, roll.max.y)], Stroke::new(1.5, col));
        }
    }

    keyboard_pointer(app, ui, &g, track_id);
    note_pointer(app, ui, &g, track_id, cid, s.edit.tool == Tool::Pencil);
    note_keys(app, ui, &g, track_id, cid);
    if app.midi.show_velocity_lane {
        velocity_lane(app, ui, &g, cid, rgb(track_color), right_r.min.x + 6.0);
    }
}

/// Top Logic Pro-style Piano Roll local bar.
fn draw_local_bar(app: &mut SoundApp, ui: &mut Ui, bar: Rect, cid: Option<ClipId>, grid_ticks: i64) {
    let t = Tokens::current();
    ui.painter().rect_filled(bar, 0.0, t.panel_bg2);
    ui.painter().line_segment([pos2(bar.min.x, bar.max.y - 0.5), pos2(bar.max.x, bar.max.y - 0.5)], Stroke::new(1.0, t.border));

    let mut child =
        ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(6.0, 2.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    child.spacing_mut().item_spacing.x = 4.0;

    // Local menus: Edit, Functions, View.
    local_edit_menu(app, &mut child, cid);
    local_functions_menu(app, &mut child, cid, grid_ticks);
    local_view_menu(app, &mut child);

    // Status pills (MIDI Out green, Catch blue, Link amber, Velocity Lane toggle).
    if pill_toggle(&mut child, vec2(24.0, 19.0), "note", app.midi.midi_out, t.transport_play_on, "MIDI Out Preview").clicked() {
        app.midi.midi_out = !app.midi.midi_out;
    }
    if pill_toggle(&mut child, vec2(24.0, 19.0), "insertion_follows", app.midi.catch_playhead, t.accent, "Catch Playhead").clicked() {
        app.midi.catch_playhead = !app.midi.catch_playhead;
    }
    if pill_toggle(&mut child, vec2(24.0, 19.0), "link", app.midi.link_enabled, t.transport_cycle_on, "Link to Selected Region").clicked() {
        app.midi.link_enabled = !app.midi.link_enabled;
    }
    if pill_toggle(&mut child, vec2(24.0, 19.0), "mixer", app.midi.show_velocity_lane, t.accent, "Show / Hide Velocity Lane").clicked() {
        app.midi.show_velocity_lane = !app.midi.show_velocity_lane;
    }

    // Center tool toggles (Pointer, Pencil, Velocity).
    let is_pencil = app.engine.session().edit.tool == Tool::Pencil && !app.midi.velocity_tool;
    let is_vel = app.midi.velocity_tool;
    child.add_space(6.0);
    if pill_toggle(&mut child, vec2(24.0, 19.0), "selector", !is_pencil && !is_vel, t.accent, "Pointer Tool (Alt+drag note for velocity)").clicked() {
        app.midi.velocity_tool = false;
        let _ = app.run("edit.tool", json!({"tool": "smart"}));
    }
    if pill_toggle(&mut child, vec2(24.0, 19.0), "pencil", is_pencil, t.accent, "Pencil Tool (click to add notes)").clicked() {
        app.midi.velocity_tool = false;
        let _ = app.run("edit.tool", json!({"tool": "pencil"}));
    }
    if crate::widgets::text_toggle(
        &mut child,
        vec2(24.0, 19.0),
        "V",
        is_vel,
        t.accent,
        crate::localization::text("Velocity Tool (drag up/down on any note to change its volume)"),
    )
    .clicked()
    {
        app.midi.velocity_tool = !app.midi.velocity_tool;
    }
    child.add_space(6.0);
    if crate::widgets::text_toggle(
        &mut child,
        vec2(70.0, 19.0),
        "Composer",
        app.ui.show_composer,
        t.accent,
        crate::localization::text("AI Composer (Wuerfel Dual-AI): sketch melody and harmony/chords on the Piano Roll"),
    )
    .clicked()
    {
        app.ui.show_composer = !app.ui.show_composer;
    }
    if crate::widgets::text_toggle(
        &mut child,
        vec2(72.0, 19.0),
        "Conductor",
        app.ui.show_conductor,
        t.accent,
        crate::localization::text("AI Conductor (Micro-AI): add live rubato, phrasing, dynamics, and chord roll"),
    )
    .clicked()
    {
        app.ui.show_conductor = !app.ui.show_conductor;
    }

    // Right side: Zoom sliders, Snap toggle, and Dark LCD pitch/bar readout.
    child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        ui.add_sized(vec2(56.0, 14.0), egui::Slider::new(&mut app.midi.h_zoom, 0.5..=4.0).show_value(false))
            .on_hover_text(crate::localization::text("Horizontal Zoom"));
        ui.label(egui::RichText::new("H").small().color(t.text_dim));
        ui.add_sized(vec2(56.0, 14.0), egui::Slider::new(&mut app.midi.row_h, 8.0..=24.0).show_value(false))
            .on_hover_text(crate::localization::text("Vertical Zoom"));
        ui.label(egui::RichText::new("V").small().color(t.text_dim));

        let snap_on = app.midi.snap_enabled;
        if crate::widgets::text_toggle(ui, vec2(44.0, 19.0), "Snap", snap_on, t.accent, crate::localization::text("Snap to Grid")).clicked() {
            app.midi.snap_enabled = !app.midi.snap_enabled;
        }

        // Dark LCD readout showing hovered note & bar/beat/div/tick (e.g. "D#4  3 3 3 1").
        let readout = match app.midi.hovered {
            Some((pitch, tk)) => {
                let bar_n = tk / (TICKS_PER_QUARTER * 4) + 1;
                let beat_n = (tk / TICKS_PER_QUARTER) % 4 + 1;
                let div_n = (tk / (TICKS_PER_QUARTER / 4)) % 4 + 1;
                format!("{}  {bar_n} {beat_n} {div_n} 1", soundcraft_midi::note_name(pitch))
            }
            None => "C3  1 1 1 1".to_string(),
        };
        let (lr, _) = ui.allocate_exact_size(vec2(92.0, 19.0), Sense::hover());
        ui.painter().rect(lr, CornerRadius::same(3), t.lcd_bg, Stroke::new(1.0, t.lcd_border), StrokeKind::Inside);
        ui.painter().text(lr.center(), Align2::CENTER_CENTER, readout, mono(10.0), t.lcd_text);
    });
}

fn pill_toggle(ui: &mut Ui, size: egui::Vec2, icon: &str, on: bool, on_fill: Color32, tip: &str) -> egui::Response {
    let t = Tokens::current();
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if on {
        on_fill
    } else if resp.hovered() {
        t.button_hi
    } else {
        t.button
    };
    ui.painter().rect(r, CornerRadius::same(3), fill, Stroke::new(1.0, t.button_border), StrokeKind::Inside);
    let fg = if on { Color32::WHITE } else { t.text };
    icons::draw(ui.painter(), r.shrink(4.0), icon, fg);
    let txt = crate::localization::text(tip);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, txt));
    resp.on_hover_text(txt)
}

fn local_menu_btn(ui: &mut Ui, label: &str) -> egui::Response {
    let t = Tokens::current();
    let txt = crate::localization::text(label);
    let w = ui.painter().layout_no_wrap(txt.to_string(), regular(10.5), t.text).size().x + 16.0;
    let (r, resp) = ui.allocate_exact_size(vec2(w, 19.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect(r, CornerRadius::same(3), t.button_hi, Stroke::new(1.0, t.border_light), StrokeKind::Inside);
    }
    ui.painter().text(pos2(r.min.x + 4.0, r.center().y), Align2::LEFT_CENTER, txt, regular(10.5), t.text);
    icons::draw(ui.painter(), Rect::from_center_size(pos2(r.max.x - 6.0, r.center().y), vec2(7.0, 7.0)), "triangle_down", t.text_dim);
    resp
}

fn local_edit_menu(app: &mut SoundApp, ui: &mut Ui, cid: Option<ClipId>) {
    let resp = local_menu_btn(ui, "Edit");
    egui::Popup::menu(&resp).show(|ui| {
        if ui.button(crate::localization::text("Undo")).clicked() {
            let _ = app.run("edit.undo", json!({}));
            ui.close();
        }
        if ui.button(crate::localization::text("Redo")).clicked() {
            let _ = app.run("edit.redo", json!({}));
            ui.close();
        }
        ui.separator();
        if let Some(cid) = cid {
            let has_sel = !app.midi.selected.is_empty();
            let has_clip = !app.midi.note_clipboard.is_empty();
            if ui.add_enabled(has_sel, egui::Button::new(crate::localization::text("Cut Notes (Cmd+X)"))).clicked() {
                cut_selected_notes(app, cid);
                ui.close();
            }
            if ui.add_enabled(has_sel, egui::Button::new(crate::localization::text("Copy Notes (Cmd+C)"))).clicked() {
                copy_selected_notes(app, cid);
                ui.close();
            }
            if ui.add_enabled(has_clip, egui::Button::new(crate::localization::text("Paste Notes (Cmd+V)"))).clicked() {
                paste_notes(app, cid);
                ui.close();
            }
            if ui.add_enabled(has_sel, egui::Button::new(crate::localization::text("Repeat / Duplicate Notes (Cmd+D)"))).clicked() {
                duplicate_selected_notes(app, cid);
                ui.close();
            }
            ui.separator();
            if ui.button(crate::localization::text("Select All Notes")).clicked() {
                if let Some((_, c)) = app.engine.session().find_clip(cid)
                    && let ClipContent::Midi { sequence } = &c.content
                {
                    app.midi.selected = (0..sequence.notes.len()).collect();
                }
                ui.close();
            }
            if ui.add_enabled(has_sel, egui::Button::new(crate::localization::text("Delete Selected Notes"))).clicked() {
                let _ = app.run("midi.note_delete", json!({"clip": cid.0, "indices": app.midi.selected}));
                app.midi.selected.clear();
                ui.close();
            }
        }
    });
}

fn local_functions_menu(app: &mut SoundApp, ui: &mut Ui, cid: Option<ClipId>, grid_ticks: i64) {
    let resp = local_menu_btn(ui, "Functions");
    egui::Popup::menu(&resp).show(|ui| {
        let Some(cid) = cid else { return };
        if ui.button(crate::localization::text("Quantize Notes")).clicked() {
            let _ = app.run("event.quantize", json!({"clips": [cid.0], "grid": grid_ticks, "strength": app.midi.quantize_strength.round() as i64}));
            ui.close();
        }
        if ui.button(crate::localization::text("Force Legato")).clicked() {
            let _ = app.run("event.change_duration", json!({"clips": [cid.0], "legato": 0}));
            ui.close();
        }
        if ui.button(crate::localization::text("Velocity +10")).clicked() {
            let _ = app.run("event.change_velocity", json!({"clips": [cid.0], "add": 10}));
            ui.close();
        }
        if ui.button(crate::localization::text("Velocity -10")).clicked() {
            let _ = app.run("event.change_velocity", json!({"clips": [cid.0], "add": -10}));
            ui.close();
        }
        ui.separator();
        if ui.button(crate::localization::text("AI Composer…")).clicked() {
            app.ui.show_composer = true;
            ui.close();
        }
        if ui.button(crate::localization::text("AI Conductor…")).clicked() {
            app.ui.show_conductor = true;
            ui.close();
        }
    });
}

fn local_view_menu(app: &mut SoundApp, ui: &mut Ui) {
    let resp = local_menu_btn(ui, "View");
    egui::Popup::menu(&resp).show(|ui| {
        if ui.selectable_label(app.midi.show_velocity_lane, crate::localization::text("Velocity Lane")).clicked() {
            app.midi.show_velocity_lane = !app.midi.show_velocity_lane;
            ui.close();
        }
        if ui.button(crate::localization::text("Reset Zoom")).clicked() {
            app.midi.row_h = 14.0;
            app.midi.h_zoom = 1.0;
            app.midi.h_scroll = 0.0;
            ui.close();
        }
    });
}

/// Metadata for the currently inspected MIDI region.
struct InspectorRegion<'a> {
    cid: ClipId,
    clip_name: &'a str,
    track_name: &'a str,
    track_color: [u8; 3],
    sequence: &'a soundcraft_midi::Sequence,
}

/// Left Logic Pro Piano Roll Inspector: Region title, Time Quantize, Scale Quantize, Velocity slider.
fn draw_inspector(app: &mut SoundApp, ui: &mut Ui, rect: Rect, region: InspectorRegion<'_>) {
    let InspectorRegion { cid, clip_name, track_name, track_color, sequence } = region;
    let t = Tokens::current();
    ui.painter().rect_filled(rect, 0.0, t.panel_bg);
    ui.painter().line_segment([pos2(rect.max.x - 0.5, rect.min.y), pos2(rect.max.x - 0.5, rect.max.y)], Stroke::new(1.0, t.border));

    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(8.0)).layout(egui::Layout::top_down(egui::Align::Min)));
    child.spacing_mut().item_spacing.y = 5.0;

    // Region badge + title.
    child.horizontal(|ui| {
        let (icon_r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
        ui.painter().rect_filled(icon_r, 3.0, rgb(track_color));
        icons::draw(ui.painter(), icon_r.shrink(4.0), "note", t.text_dark);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(egui::RichText::new(clip_name).strong().size(11.0).color(t.header_text));
            ui.label(egui::RichText::new(format!("on Track {track_name}")).small().color(t.text_dim));
        });
    });
    child.separator();

    // Time Quantize (classic).
    child.label(egui::RichText::new(crate::localization::text("Time Quantize (classic)")).small().color(t.text_dim));
    child.horizontal(|ui| {
        egui::ComboBox::from_id_salt("pr_time_q").selected_text(app.midi.quantize_div.label()).width(122.0).show_ui(ui, |ui| {
            for div in QuantizeDiv::ALL {
                ui.selectable_value(&mut app.midi.quantize_div, div, div.label());
            }
        });
        let q_btn = ui
            .add_sized(vec2(26.0, 20.0), egui::Button::new(egui::RichText::new("Q").strong().size(10.5)))
            .accessible_name(crate::localization::text("Quantize"))
            .on_hover_text(crate::localization::text("Quantize to the grid"));
        if q_btn.clicked() {
            let _ = app.run(
                "event.quantize",
                json!({"clips": [cid.0], "grid": app.midi.quantize_div.ticks(), "strength": app.midi.quantize_strength.round() as i64}),
            );
        }
    });

    child.horizontal(|ui| {
        ui.label(egui::RichText::new(crate::localization::text("Strength")).small().color(t.text_dim));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(format!("{:.0}", app.midi.quantize_strength)).small().color(t.text));
        });
    });
    child.add_sized(vec2(INSP_W - 18.0, 14.0), egui::Slider::new(&mut app.midi.quantize_strength, 0.0..=100.0).show_value(false));

    child.horizontal(|ui| {
        ui.label(egui::RichText::new(crate::localization::text("Swing")).small().color(t.text_dim));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(format!("{:.0}", app.midi.quantize_swing)).small().color(t.text));
        });
    });
    child.add_sized(vec2(INSP_W - 18.0, 14.0), egui::Slider::new(&mut app.midi.quantize_swing, 50.0..=100.0).show_value(false));
    child.separator();

    // Scale Quantize.
    child.label(egui::RichText::new(crate::localization::text("Scale Quantize")).small().color(t.text_dim));
    child.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        let root_txt = app.midi.scale_root.map_or("Off", |r| NOTE_NAMES[usize::from(r) % 12]);
        egui::ComboBox::from_id_salt("pr_scale_root").selected_text(root_txt).width(44.0).show_ui(ui, |ui| {
            ui.selectable_value(&mut app.midi.scale_root, None, "Off");
            for (i, name) in NOTE_NAMES.iter().enumerate() {
                ui.selectable_value(&mut app.midi.scale_root, Some(i as u8), *name);
            }
        });
        egui::ComboBox::from_id_salt("pr_scale_kind").selected_text(app.midi.scale_kind.label()).width(86.0).show_ui(ui, |ui| {
            for sk in ScaleKind::ALL {
                ui.selectable_value(&mut app.midi.scale_kind, sk, sk.label());
            }
        });
        if ui
            .add_sized(vec2(24.0, 20.0), egui::Button::new(egui::RichText::new("Q").strong().size(10.5)))
            .on_hover_text(crate::localization::text("Quantize notes to scale"))
            .clicked()
            && app.midi.scale_root.is_some()
        {
            let targets: Vec<usize> = if app.midi.selected.is_empty() { (0..sequence.notes.len()).collect() } else { app.midi.selected.clone() };
            for idx in targets {
                if let Some(n) = sequence.notes.get(idx) {
                    let snapped = snap_pitch_to_scale(i32::from(n.pitch), app.midi.scale_root, app.midi.scale_kind);
                    if snapped != i32::from(n.pitch) {
                        let _ = app.run("midi.note_edit", json!({"clip": cid.0, "index": idx, "pitch": snapped}));
                    }
                }
            }
        }
    });
    child.checkbox(&mut app.midi.snap_to_scale, crate::localization::text("Snap To Scale"));
    child.separator();

    // Velocity slider for selected notes (or clip average).
    let cur_vel = if !app.midi.selected.is_empty() {
        let sum: u32 = app.midi.selected.iter().filter_map(|&i| sequence.notes.get(i)).map(|n| u32::from(n.velocity)).sum();
        let cnt = app.midi.selected.len().max(1) as u32;
        (sum / cnt).clamp(1, 127) as u8
    } else if !sequence.notes.is_empty() {
        let sum: u32 = sequence.notes.iter().map(|n| u32::from(n.velocity)).sum();
        (sum / sequence.notes.len() as u32).clamp(1, 127) as u8
    } else {
        100
    };
    let mut vel_val = cur_vel;
    let vel_title = if app.midi.selected.is_empty() { "Velocity (All)" } else { "Velocity (Selected)" };
    child.horizontal(|ui| {
        ui.label(egui::RichText::new(crate::localization::text(vel_title)).small().color(t.text_dim));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(format!("{vel_val}")).small().color(t.text));
        });
    });
    let vresp = child
        .add_sized(vec2(INSP_W - 18.0, 14.0), egui::Slider::new(&mut vel_val, 1..=127).show_value(false))
        .accessible_name(crate::localization::text("Note Velocity"));
    if vresp.changed() {
        let indices: Vec<usize> = if app.midi.selected.is_empty() { (0..sequence.notes.len()).collect() } else { app.midi.selected.clone() };
        for idx in indices {
            let _ =
                app.engine.execute_merged("midi.note_edit", &json!({"clip": cid.0, "index": idx, "velocity": vel_val}), &format!("pr_vel:{}", cid.0));
        }
    }
    if vresp.drag_stopped() {
        app.engine.end_merge();
    }
}

/// Top Bar Ruler with interactive Logic Pro yellow Cycle/Loop bar drag + mint-green MIDI Region header bar.
fn draw_bar_ruler_and_region(app: &mut SoundApp, ui: &mut Ui, ruler: Rect, region: Rect, g: &Roll<'_>, clip_name: &str, base_tick: i64) {
    let t = Tokens::current();
    let (looped, sel, sr, tempo) = {
        let s = app.engine.session();
        (s.edit.loop_playback, s.edit.selection, s.sample_rate, s.tempo.clone())
    };

    // Interactive ruler: drag across bar numbers to sweep a yellow Cycle/Loop range; click to toggle Cycle.
    let rresp = ui.interact(ruler, ui.scope_id().with("pr_cycle_ruler"), Sense::click_and_drag());
    let snap_beat = |x: f32| -> i64 {
        let tk = g.tick_at(x).max(0.0);
        let step = if g.snap_enabled { TICKS_PER_QUARTER } else { g.grid_ticks.max(1) };
        ((tk / step as f32).round() as i64).max(0) * step
    };

    if rresp.drag_started()
        && let Some(p) = ui.input(|i| i.pointer.press_origin()).or_else(|| rresp.interact_pointer_pos())
    {
        app.midi.cycle_drag = Some(snap_beat(p.x));
    }

    let mut preview_ticks: Option<(i64, i64)> = None;
    if let Some(anchor) = app.midi.cycle_drag
        && let Some(p) = rresp.interact_pointer_pos().or_else(|| ui.ctx().pointer_latest_pos())
    {
        let cur = snap_beat(p.x);
        let (a, b) = (anchor.min(cur), anchor.max(cur));
        if b > a {
            preview_ticks = Some((a, b));
            let s0 = tempo.tick_to_samples(base_tick + a, sr);
            let s1 = tempo.tick_to_samples(base_tick + b, sr);
            let _ = app.run("edit.select", json!({"start": s0, "end": s1}));
            if !app.engine.session().edit.loop_playback {
                let _ = app.run("options.loop_playback", json!({}));
            }
            app.sync_live_loop();
        }
        if rresp.drag_stopped() {
            app.midi.cycle_drag = None;
        }
    } else if rresp.clicked()
        && let Some(p) = rresp.interact_pointer_pos()
    {
        let raw_tk = g.tick_at(p.x).max(0.0);
        let click_s = tempo.tick_to_samples(base_tick + raw_tk as i64, sr);
        if !sel.is_empty() && click_s >= sel.start && click_s <= sel.end {
            let _ = app.run("options.loop_playback", json!({}));
            app.sync_live_loop();
        } else {
            let snapped = g.snap(raw_tk).max(0);
            let at_s = tempo.tick_to_samples(base_tick + snapped, sr);
            let _ = app.run("transport.locate", json!({"at": at_s}));
        }
    }
    if rresp.hovered() || rresp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }

    // Interactive Region header strip: click or drag anywhere to move/scrub the playhead line!
    let ph_resp = ui
        .interact(region, ui.scope_id().with("pr_playhead_strip"), Sense::click_and_drag())
        .on_hover_text(crate::localization::text("Click or drag to move playhead (paste target)"));
    if (ph_resp.clicked() || ph_resp.dragged())
        && let Some(p) = ph_resp.interact_pointer_pos()
    {
        let snapped = g.snap(g.tick_at(p.x).max(0.0)).max(0);
        let at_s = tempo.tick_to_samples(base_tick + snapped, sr);
        let _ = app.run("transport.locate", json!({"at": at_s}));
    }
    if ph_resp.hovered() || ph_resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }

    let rp = ui.painter().with_clip_rect(ruler.union(region));
    rp.rect_filled(ruler, 0.0, t.ruler_bg);

    // Draw the Logic Pro yellow Cycle bar across the active selection/loop range.
    let cycle_span = preview_ticks.or_else(|| {
        if sel.is_empty() {
            None
        } else {
            let a = tempo.samples_to_ticks(sel.start, sr) - base_tick;
            let b = tempo.samples_to_ticks(sel.end, sr) - base_tick;
            (b > a).then_some((a, b))
        }
    });
    let mut cycle_rect: Option<Rect> = None;
    if let Some((a, b)) = cycle_span {
        let x0 = g.x_of(a).max(ruler.min.x);
        let x1 = g.x_of(b).min(ruler.max.x);
        if x1 > x0 + 1.0 {
            let cr = Rect::from_min_max(pos2(x0, ruler.min.y + 1.0), pos2(x1, ruler.max.y - 1.0));
            let active = looped || preview_ticks.is_some();
            let fill = if active { Color32::from_rgb(228, 184, 34) } else { Color32::from_rgb(94, 88, 62) };
            let border = if active { Color32::from_rgb(142, 108, 14) } else { t.border };
            rp.rect(cr, CornerRadius::same(2), fill, Stroke::new(1.0, border), StrokeKind::Inside);
            cycle_rect = Some(cr);
        }
    }
    rp.line_segment([pos2(ruler.min.x, ruler.max.y - 0.5), pos2(ruler.max.x, ruler.max.y - 0.5)], Stroke::new(1.0, t.border));

    let bar_ticks = TICKS_PER_QUARTER * 4;
    let start_bar = (base_tick / bar_ticks) + 1;
    let mut tick = 0;
    let mut bar_idx = 0;
    while tick <= g.len_ticks {
        let x = g.x_of(tick);
        if x >= ruler.min.x - 40.0 && x <= ruler.max.x + 20.0 {
            let inside_cycle = cycle_rect.is_some_and(|cr| x + 4.0 >= cr.min.x && x + 4.0 <= cr.max.x) && (looped || preview_ticks.is_some());
            let tick_col = if inside_cycle { Color32::from_rgb(120, 92, 16) } else { t.ruler_tick };
            let text_col = if inside_cycle { t.text_dark } else { t.ruler_text };
            rp.line_segment([pos2(x, ruler.min.y), pos2(x, ruler.max.y)], Stroke::new(1.0, tick_col));
            rp.text(pos2(x + 4.0, ruler.center().y), Align2::LEFT_CENTER, format!("{}", start_bar + bar_idx), bold(10.0), text_col);
        }
        tick = tick.saturating_add(bar_ticks);
        bar_idx += 1;
    }

    // Mint-green MIDI Region bar right below the ruler.
    rp.rect_filled(region, 0.0, t.panel_bg);
    let reg_x0 = g.x_of(0).max(region.min.x);
    let reg_x1 = g.x_of(g.len_ticks).min(region.max.x);
    if reg_x1 > reg_x0 {
        let reg_r = Rect::from_min_max(pos2(reg_x0, region.min.y + 1.0), pos2(reg_x1, region.max.y - 1.0));
        rp.rect(reg_r, CornerRadius::same(2), Color32::from_rgb(154, 232, 170), Stroke::new(1.0, Color32::from_rgb(80, 140, 92)), StrokeKind::Inside);
        rp.text(pos2(reg_r.min.x + 6.0, reg_r.center().y), Align2::LEFT_CENTER, clip_name, bold(10.0), t.text_dark);
    }
    rp.line_segment([pos2(region.min.x, region.max.y - 0.5), pos2(region.max.x, region.max.y - 0.5)], Stroke::new(1.0, t.border));

    // Draggable white playhead triangle handle on the region strip so the playhead is easy to see & grab.
    let ph_tick = tempo.samples_to_ticks(app.position(), sr) - base_tick;
    let ph_x = g.x_of(ph_tick);
    if ph_x >= region.min.x - 6.0 && ph_x <= region.max.x + 6.0 {
        let head = vec![
            pos2(ph_x - 6.0, region.min.y + 1.0),
            pos2(ph_x + 6.0, region.min.y + 1.0),
            pos2(ph_x + 6.0, region.min.y + 8.0),
            pos2(ph_x, region.max.y - 1.0),
            pos2(ph_x - 6.0, region.min.y + 8.0),
        ];
        rp.add(Shape::convex_polygon(head, Color32::from_rgb(245, 247, 250), Stroke::new(1.0, Color32::from_rgb(24, 28, 34))));
    }
}

/// The empty state: a prompt that adds a clip on the selected MIDI track when clicked.
fn empty_state(app: &mut SoundApp, ui: &mut Ui, full: Rect, bar: Rect) {
    let t = Tokens::current();
    let track = {
        let s = app.engine.session();
        s.tracks.iter().find(|t| t.kind.is_midi() && s.edit.selected_tracks.contains(&t.id)).map(|t| (t.id, t.name.clone()))
    };
    let msg = match &track {
        Some((_, name)) => crate::localized_format!("Click to add a MIDI clip to {name} at the insertion point.", name = name),
        None => crate::localization::text("Select a MIDI clip (or a MIDI track) to edit its notes.").into(),
    };
    ui.painter().text(full.center(), Align2::CENTER_CENTER, msg, regular(13.0), t.text_dim);
    let body = Rect::from_min_max(pos2(full.min.x, bar.max.y), full.max);
    if let Some((id, _)) = track
        && ui.interact(body, ui.scope_id().with("new_clip"), Sense::click()).clicked()
    {
        let sel = app.engine.session().edit.selection;
        if let Ok(v) = app.run("midi.new_clip", json!({"track": id.0, "start": sel.start, "end": sel.end})) {
            let _ = app.run("edit.select", json!({"clips": [v["clip"]]}));
        }
    }
}

/// Background rows, realistic Logic Pro vertical piano keyboard, and crisp dark grid.
fn draw_roll_background(painter: &egui::Painter, g: &Roll<'_>) {
    let Roll { roll, keys, px_per_tick, len_ticks, grid_ticks, row_h, rows, .. } = *g;
    let top = g.pitch_at(roll.min.y);

    // 1. Alternating dark grid rows + full-width white key backgrounds.
    for r in 0..=rows + 2 {
        let pitch = top - r;
        if !(0..=127).contains(&pitch) {
            continue;
        }
        let y = g.y_of(pitch);
        let row = Rect::from_min_size(pos2(roll.min.x, y), vec2(roll.width(), row_h));
        let bg = if is_black(pitch) { Color32::from_rgb(24, 25, 28) } else { Color32::from_rgb(33, 34, 38) };
        painter.rect_filled(row, 0.0, bg);
        painter.line_segment([pos2(roll.min.x, y + row_h), pos2(roll.max.x, y + row_h)], Stroke::new(0.5, Color32::from_rgb(42, 44, 48)));

        // Octave line at every C.
        if pitch.rem_euclid(12) == 0 {
            painter.line_segment([pos2(roll.min.x, y + row_h), pos2(roll.max.x, y + row_h)], Stroke::new(1.0, Color32::from_rgb(58, 60, 66)));
        }

        // Piano keyboard base (white key fill).
        let key_r = Rect::from_min_size(pos2(keys.min.x, y), vec2(KEY_W - 1.0, row_h));
        if !is_black(pitch) {
            painter.rect_filled(key_r, 0.0, Color32::from_rgb(228, 230, 234));
            painter
                .line_segment([pos2(key_r.min.x, key_r.max.y), pos2(key_r.max.x, key_r.max.y)], Stroke::new(0.8, Color32::from_rgb(132, 134, 140)));
            if pitch.rem_euclid(12) == 0 {
                painter.text(
                    pos2(key_r.max.x - 3.0, key_r.center().y),
                    Align2::RIGHT_CENTER,
                    soundcraft_midi::note_name(pitch as u8),
                    bold(8.5),
                    Color32::from_rgb(42, 44, 48),
                );
            }
        } else {
            // White backdrop behind the right portion of black key rows, then black key on the left 62%.
            painter.rect_filled(key_r, 0.0, Color32::from_rgb(218, 220, 224));
            let black_r = Rect::from_min_size(pos2(keys.min.x, y + 0.5), vec2(KEY_W * 0.62, (row_h - 1.0).max(2.0)));
            painter.rect(
                black_r,
                CornerRadius::same(1),
                Color32::from_rgb(24, 25, 28),
                Stroke::new(0.8, Color32::from_rgb(10, 10, 12)),
                StrokeKind::Inside,
            );
        }
    }
    painter.line_segment([pos2(keys.max.x - 0.5, keys.min.y), pos2(keys.max.x - 0.5, keys.max.y)], Stroke::new(1.0, Color32::from_rgb(16, 16, 18)));

    // 2. Vertical bar, beat, and subdivision grid lines.
    let step = grid_stride(grid_ticks, px_per_tick);
    let mut tick = 0;
    while tick <= len_ticks {
        let bar = tick % (TICKS_PER_QUARTER * 4) == 0;
        let beat = tick % TICKS_PER_QUARTER == 0;
        let x = g.x_of(tick);
        if x >= roll.min.x && x <= roll.max.x {
            let col = if bar {
                Color32::from_rgb(76, 78, 86)
            } else if beat {
                Color32::from_rgb(52, 54, 60)
            } else {
                Color32::from_rgb(40, 42, 46)
            };
            painter.line_segment([pos2(x, roll.min.y), pos2(x, roll.max.y)], Stroke::new(1.0, col));
        }
        tick = tick.saturating_add(step);
    }
}

const MIN_GRID_PX: f32 = 4.0;

fn grid_stride(grid_ticks: i64, px_per_tick: f32) -> i64 {
    let bar_ticks = TICKS_PER_QUARTER * 4;
    if grid_ticks as f32 * px_per_tick > MIN_GRID_PX {
        return grid_ticks.max(1);
    }
    let grid = grid_ticks.max(1);
    let (mut a, mut b) = (grid, bar_ticks);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let common = (grid / a).saturating_mul(bar_ticks);
    let n = (MIN_GRID_PX / (common as f32 * px_per_tick)).ceil().max(1.0) as i64;
    common.saturating_mul(n)
}

/// Draw Logic Pro velocity-colored MIDI note events with horizontal inner velocity lines.
fn draw_notes(app: &SoundApp, painter: &egui::Painter, g: &Roll<'_>) {
    let Roll { sequence, grid_ticks, .. } = *g;
    let drag = app.midi.drag.clone();
    for (i, n) in sequence.notes.iter().enumerate() {
        let (mut st, mut ln, mut p) = (n.start, n.length, i32::from(n.pitch));
        if let Some(d) = &drag
            && (d.index == i || (d.trim.is_none() && app.midi.selected.contains(&i) && app.midi.selected.contains(&d.index)))
        {
            match d.trim {
                Some(end) => (st, ln) = trimmed(st, ln, end, d.dx_ticks, grid_ticks, trim_room(&sequence.notes, i)),
                None => {
                    st = (st + d.dx_ticks).max(0);
                    let moved = (p + d.dy_semi as i32).clamp(0, 127);
                    p = if app.midi.snap_to_scale { snap_pitch_to_scale(moved, app.midi.scale_root, app.midi.scale_kind) } else { moved };
                }
            }
        }
        let r = g.note_rect(st, ln, p).shrink2(vec2(0.5, 1.0));
        let sel = app.midi.selected.contains(&i);
        let base_col = velocity_color(n.velocity);
        let fill = if sel { base_col.lerp_to_gamma(Color32::WHITE, 0.28) } else { base_col };
        let border = if sel { Stroke::new(1.5, Color32::WHITE) } else { Stroke::new(1.0, Color32::from_rgb(16, 18, 20)) };
        painter.rect(r, CornerRadius::same(2), fill, border, StrokeKind::Inside);

        // Signature Logic Pro horizontal inner velocity line inside each note bar.
        if r.width() >= 9.0 && r.height() >= 6.0 {
            let frac = (f32::from(n.velocity) / 127.0).clamp(0.08, 1.0);
            let line_x0 = r.min.x + 3.0;
            let line_x1 = line_x0 + ((r.width() - 6.0) * frac).max(2.0);
            painter.line_segment(
                [pos2(line_x0, r.center().y), pos2(line_x1, r.center().y)],
                Stroke::new(1.5, Color32::from_rgba_unmultiplied(245, 252, 240, 215)),
            );
        }
    }
}

/// Clicking or dragging across the vertical piano keyboard plays notes live on the track's instrument.
fn keyboard_pointer(app: &mut SoundApp, ui: &mut Ui, g: &Roll<'_>, track: TrackId) {
    let kresp = ui.interact(g.keys, ui.scope_id().with("pr_piano_keys"), Sense::click_and_drag());
    let down = kresp.is_pointer_button_down_on() || kresp.dragged();
    if down && let Some(p) = kresp.interact_pointer_pos().or_else(|| ui.ctx().pointer_latest_pos()) {
        let pitch = g.pitch_at(p.y).clamp(0, 127) as u8;
        if app.midi.key_held != Some((track, pitch)) {
            if let Some((pt, pp)) = app.midi.key_held.take()
                && let Some(player) = &app.player
            {
                player.audition_note(pt, pp, 0);
            }
            if app.midi.midi_out
                && let Some(player) = &app.player
            {
                player.audition_note(track, pitch, 100);
            }
            app.midi.key_held = Some((track, pitch));
        }
    } else if let Some((pt, pp)) = app.midi.key_held.take()
        && let Some(player) = &app.player
    {
        player.audition_note(pt, pp, 0);
    }
}

/// Drive an active on-note vertical velocity drag, returning `true` while it owns the pointer.
fn drive_velocity_drag(app: &mut SoundApp, ui: &Ui, resp: &egui::Response, cid: ClipId) -> bool {
    let Some(vd) = &mut app.midi.vel_drag else { return false };
    ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
    if let Some(p) = resp.interact_pointer_pos().or_else(|| ui.ctx().pointer_latest_pos()) {
        let delta = ((vd.start_y - p.y) / 1.5).round() as i32;
        let targets = vd.targets.clone();
        let mut shown_vel = vd.current;
        for (idx, base_v) in targets {
            let next = (i32::from(base_v) + delta).clamp(1, 127) as u8;
            shown_vel = next;
            let _ =
                app.engine.execute_merged("midi.note_edit", &json!({"clip": cid.0, "index": idx, "velocity": next}), &format!("pr_vdrag:{}", cid.0));
        }
        vd.current = shown_vel;
        let t = Tokens::current();
        let badge = Rect::from_min_size(pos2(p.x + 12.0, p.y - 12.0), vec2(54.0, 18.0));
        let fg = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("pr_vel_tip")));
        fg.rect(badge, CornerRadius::same(3), t.lcd_bg, Stroke::new(1.0, t.accent), StrokeKind::Inside);
        fg.text(badge.center(), Align2::CENTER_CENTER, format!("Vel {shown_vel}"), bold(10.0), t.lcd_text);
    }
    if resp.drag_stopped() {
        app.midi.vel_drag = None;
        app.engine.end_merge();
    }
    true
}

/// Pointer interaction on the roll: note/band selection, drags, Pencil click, and double-click add/delete.
fn note_pointer(app: &mut SoundApp, ui: &mut Ui, g: &Roll<'_>, track: TrackId, cid: ClipId, pencil: bool) {
    let Roll { sequence, roll, px_per_tick, row_h, grid_ticks, .. } = *g;
    let resp = ui.interact(roll, ui.scope_id().with(("roll", cid.0)), Sense::click_and_drag());
    let vel_mode = app.midi.velocity_tool || ui.input(|i| i.modifiers.alt);
    if vel_mode && app.midi.vel_drag.is_none() && resp.hover_pos().is_some_and(|p| g.hit(p).is_some()) {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
    }
    if resp.drag_started()
        && let Some(p) = ui.input(|i| i.pointer.press_origin()).or_else(|| resp.interact_pointer_pos())
    {
        if let Some((i, trim)) = g.hit(p) {
            if !app.midi.selected.contains(&i) {
                app.midi.selected = vec![i];
            }
            if vel_mode {
                let targets: Vec<(usize, u8)> =
                    app.midi.selected.iter().filter_map(|&idx| sequence.notes.get(idx).map(|n| (idx, n.velocity))).collect();
                let cur = sequence.notes.get(i).map_or(100, |n| n.velocity);
                app.midi.vel_drag = Some(VelocityDrag { start_y: p.y, targets, current: cur });
            } else {
                app.midi.drag = Some(NoteDrag { index: i, trim, start: p, dx_ticks: 0, dy_semi: 0 });
                if let Some(n) = sequence.notes.get(i) {
                    app.midi.drag_last_pitch = Some(n.pitch);
                    if trim.is_none() {
                        audition_note(app, track, n.pitch, n.velocity);
                    }
                }
            }
        } else if !vel_mode {
            app.midi.band = Some(p);
        }
    }
    if drive_velocity_drag(app, ui, &resp, cid) {
        return;
    }
    if let (Some(a), Some(b)) = (app.midi.band, ui.ctx().pointer_latest_pos()) {
        let band = Rect::from_two_pos(a, b);
        ui.painter().rect(
            band,
            0.0,
            Color32::from_rgba_unmultiplied(100, 165, 255, 42),
            Stroke::new(1.0, Color32::from_rgb(120, 180, 255)),
            StrokeKind::Inside,
        );
        if resp.drag_stopped() {
            app.midi.selected = sequence
                .notes
                .iter()
                .enumerate()
                .filter(|(_, n)| g.note_rect(n.start, n.length, i32::from(n.pitch)).intersects(band))
                .map(|(i, _)| i)
                .collect();
            app.midi.band = None;
        }
    }
    if resp.dragged()
        && let (Some(d), Some(p)) = (&mut app.midi.drag, resp.interact_pointer_pos())
    {
        d.dx_ticks = g.snap((p.x - d.start.x) / px_per_tick);
        d.dy_semi = -((p.y - d.start.y) / row_h).round() as i64;
        if d.trim.is_none()
            && let Some(n) = sequence.notes.get(d.index)
        {
            let raw = (i32::from(n.pitch) + d.dy_semi as i32).clamp(0, 127);
            let next_p = if app.midi.snap_to_scale { snap_pitch_to_scale(raw, app.midi.scale_root, app.midi.scale_kind) } else { raw } as u8;
            let vel = n.velocity;
            if app.midi.drag_last_pitch != Some(next_p) {
                app.midi.drag_last_pitch = Some(next_p);
                audition_note(app, track, next_p, vel);
            }
        }
    }
    if resp.drag_stopped()
        && let Some(d) = app.midi.drag.take()
    {
        app.midi.drag_last_pitch = None;
        if let Some(end) = d.trim {
            if let Some(n) = sequence.notes.get(d.index)
                && d.dx_ticks != 0
            {
                let (start, length) = trimmed(n.start, n.length, end, d.dx_ticks, grid_ticks, trim_room(&sequence.notes, d.index));
                if (start, length) != (n.start, n.length) {
                    let others: Vec<_> =
                        app.midi.selected.iter().filter(|&&i| i != d.index).filter_map(|&i| sequence.notes.get(i).copied()).collect();
                    let edited = app.run("midi.note_edit", json!({"clip": cid.0, "index": d.index, "start_ticks": start, "length_ticks": length}));
                    let at = edited.ok().and_then(|v| v["index"].as_u64()).and_then(|i| usize::try_from(i).ok());
                    app.midi.selected = match (at, app.engine.session().find_clip(cid).map(|(_, c)| &c.content)) {
                        (Some(at), Some(ClipContent::Midi { sequence })) => reselected(&sequence.notes, &others, at),
                        _ => Vec::new(),
                    };
                }
            }
        } else if d.dx_ticks != 0 || d.dy_semi != 0 {
            let _ = app.run("midi.notes_move", json!({"clip": cid.0, "indices": app.midi.selected, "ticks": d.dx_ticks, "semitones": d.dy_semi}));
            app.midi.selected.clear();
        }
    }
    trim_feedback(app, ui, g, &resp);
    note_click(app, ui, g, &resp, track, cid, pencil);
}

/// Handle single-click (select / pencil add) and double-click (add / delete) on the roll.
fn note_click(app: &mut SoundApp, ui: &Ui, g: &Roll<'_>, resp: &egui::Response, track: TrackId, cid: ClipId, pencil: bool) {
    let Roll { sequence, grid_ticks, .. } = *g;
    if resp.double_clicked()
        && let Some(p) = resp.interact_pointer_pos()
    {
        if let Some((i, _)) = g.hit(p) {
            let _ = app.run("midi.note_delete", json!({"clip": cid.0, "indices": [i]}));
            app.midi.selected.clear();
        } else {
            let raw_pitch = g.pitch_at(p.y).clamp(0, 127);
            let pitch = if app.midi.snap_to_scale { snap_pitch_to_scale(raw_pitch, app.midi.scale_root, app.midi.scale_kind) } else { raw_pitch };
            let start = g.snap(g.tick_at(p.x)).max(0);
            let _ =
                app.run("midi.note_add", json!({"clip": cid.0, "pitch": pitch, "start_ticks": start, "length_ticks": grid_ticks, "velocity": 96}));
            audition_note(app, track, pitch as u8, 96);
        }
    } else if resp.clicked()
        && let Some(p) = resp.interact_pointer_pos()
    {
        match g.hit(p) {
            Some((i, _)) => {
                if ui.input(|x| x.modifiers.shift) {
                    if !app.midi.selected.contains(&i) {
                        app.midi.selected.push(i);
                    }
                } else {
                    app.midi.selected = vec![i];
                }
                if let Some(n) = sequence.notes.get(i) {
                    audition_note(app, track, n.pitch, n.velocity);
                }
            }
            None if pencil => {
                let raw_pitch = g.pitch_at(p.y).clamp(0, 127);
                let pitch = if app.midi.snap_to_scale { snap_pitch_to_scale(raw_pitch, app.midi.scale_root, app.midi.scale_kind) } else { raw_pitch };
                let start = ((g.tick_at(p.x) as i64) / grid_ticks) * grid_ticks;
                let _ = app.run(
                    "midi.note_add",
                    json!({"clip": cid.0, "pitch": pitch, "start_ticks": start.max(0), "length_ticks": grid_ticks, "velocity": 100}),
                );
                audition_note(app, track, pitch as u8, 100);
                app.midi.selected.clear();
            }
            None => app.midi.selected.clear(),
        }
    }
}

/// Over a note's trim zone, and through a trim drag, show horizontal resize cursor & bracket.
fn trim_feedback(app: &SoundApp, ui: &Ui, g: &Roll<'_>, resp: &egui::Response) {
    let target = match &app.midi.drag {
        Some(d) => d.trim.map(|end| (d.index, end, d.dx_ticks)),
        None if app.midi.band.is_none() => resp.hover_pos().and_then(|p| g.hit(p)).and_then(|(i, end)| Some((i, end?, 0))),
        None => None,
    };
    let Some((i, end, dx)) = target else { return };
    let Some(n) = g.sequence.notes.get(i) else { return };
    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    let (start, length) = trimmed(n.start, n.length, end, dx, g.grid_ticks, trim_room(&g.sequence.notes, i));
    let r = g.note_rect(start, length, i32::from(n.pitch));
    let (x, inward) = match end {
        NoteEnd::Start => (r.min.x, 1.0),
        NoteEnd::End => (r.max.x, -1.0),
    };
    let arm = (4.0f32).min(r.width() / 2.0) * inward;
    let (top, bottom) = (r.min.y - 1.0, r.max.y + 1.0);
    let points = vec![pos2(x + arm, top), pos2(x, top), pos2(x, bottom), pos2(x + arm, bottom)];
    let t = Tokens::current();
    let painter = ui.painter().with_clip_rect(g.roll);
    painter.add(Shape::line(points.clone(), Stroke::new(4.0, t.window_bg)));
    painter.add(Shape::line(points, Stroke::new(2.0, t.text)));
}

/// Keyboard: select all, move and delete notes.
fn note_keys(app: &mut SoundApp, ui: &mut Ui, g: &Roll<'_>, track: TrackId, cid: ClipId) {
    let Roll { sequence, roll, grid_ticks, .. } = *g;
    if ui.rect_contains_pointer(roll) && !crate::framework::widget_has_keyboard(ui.ctx()) {
        let (all, up, down, left, right, shift, alt_up, alt_down) = ui.input(|i| {
            let arrows = !i.modifiers.alt && !i.modifiers.command && !i.modifiers.ctrl;
            let alt_arrows = i.modifiers.alt && !i.modifiers.command && !i.modifiers.ctrl;
            (
                i.modifiers.command && i.key_pressed(egui::Key::A),
                arrows && i.key_pressed(egui::Key::ArrowUp),
                arrows && i.key_pressed(egui::Key::ArrowDown),
                arrows && !i.modifiers.shift && i.key_pressed(egui::Key::ArrowLeft),
                arrows && !i.modifiers.shift && i.key_pressed(egui::Key::ArrowRight),
                i.modifiers.shift,
                alt_arrows && i.key_pressed(egui::Key::ArrowUp),
                alt_arrows && i.key_pressed(egui::Key::ArrowDown),
            )
        });
        if all {
            app.midi.selected = (0..sequence.notes.len()).collect();
        }
        if (alt_up || alt_down) && !app.midi.selected.is_empty() {
            let step: i32 = if shift { 1 } else { 5 } * if alt_up { 1 } else { -1 };
            for idx in app.midi.selected.clone() {
                if let Some(n) = sequence.notes.get(idx) {
                    let next = (i32::from(n.velocity) + step).clamp(1, 127) as u8;
                    let _ = app.run("midi.note_edit", json!({"clip": cid.0, "index": idx, "velocity": next}));
                }
            }
        }
        let semi = if up {
            1
        } else if down {
            -1
        } else {
            0
        } * if shift { 12 } else { 1 };
        let ticks = if right {
            grid_ticks
        } else if left {
            -grid_ticks
        } else {
            0
        };
        if (semi != 0 || ticks != 0) && !app.midi.selected.is_empty() {
            let preview = if semi != 0 {
                app.midi.selected.first().and_then(|&i| sequence.notes.get(i)).map(|n| ((i32::from(n.pitch) + semi).clamp(0, 127) as u8, n.velocity))
            } else {
                None
            };
            let moved = app.run("midi.notes_move", json!({"clip": cid.0, "indices": app.midi.selected, "ticks": ticks, "semitones": semi}));
            app.midi.selected = moved.ok().and_then(|v| serde_json::from_value(v["indices"].clone()).ok()).unwrap_or_default();
            if let Some((pitch, vel)) = preview {
                audition_note(app, track, pitch, vel);
            }
        }
    }
    if !app.midi.selected.is_empty()
        && !crate::framework::widget_has_keyboard(ui.ctx())
        && ui.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
    {
        let _ = app.run("midi.note_delete", json!({"clip": cid.0, "indices": app.midi.selected}));
        app.midi.selected.clear();
    }
}

/// The collapsible velocity lane under the roll: click or drag across stems to edit note volume.
fn velocity_lane(app: &mut SoundApp, ui: &mut Ui, g: &Roll<'_>, cid: ClipId, _base: Color32, label_x: f32) {
    let Roll { sequence, vel, .. } = *g;
    let t = Tokens::current();
    ui.painter().rect_filled(vel, 0.0, Color32::from_rgb(24, 25, 28));
    ui.painter().line_segment([pos2(vel.min.x, vel.min.y), pos2(vel.max.x, vel.min.y)], Stroke::new(1.0, t.border));
    for frac in [0.25_f32, 0.5, 0.75] {
        let gy = vel.max.y - 2.0 - (vel.height() - 6.0) * frac;
        ui.painter().line_segment([pos2(vel.min.x, gy), pos2(vel.max.x, gy)], Stroke::new(0.5, Color32::from_rgb(38, 40, 44)));
    }
    ui.painter().text(pos2(label_x, vel.center().y), Align2::LEFT_CENTER, crate::localization::text("Vel"), regular(10.0), t.text_dim);
    let vresp = ui.interact(vel, ui.scope_id().with(("vel", cid.0)), Sense::click_and_drag());
    for (i, n) in sequence.notes.iter().enumerate() {
        let x = g.x_of(n.start);
        if x < vel.min.x || x > vel.max.x {
            continue;
        }
        let h = (vel.height() - 6.0) * f32::from(n.velocity) / 127.0;
        let col = if app.midi.selected.contains(&i) { Color32::WHITE } else { velocity_color(n.velocity) };
        ui.painter().line_segment([pos2(x + 1.0, vel.max.y - 2.0), pos2(x + 1.0, vel.max.y - 2.0 - h)], Stroke::new(2.5, col));
        ui.painter().circle_filled(pos2(x + 1.0, vel.max.y - 2.0 - h), 3.0, col);
    }
    if (vresp.clicked() || vresp.dragged())
        && let Some(p) = vresp.interact_pointer_pos()
    {
        let v = (((vel.max.y - 2.0 - p.y) / (vel.height() - 6.0)) * 127.0).round().clamp(1.0, 127.0) as i64;
        let matching: Vec<usize> = sequence.notes.iter().enumerate().filter(|(_, n)| (g.x_of(n.start) - p.x).abs() <= 14.0).map(|(i, _)| i).collect();
        let targets: Vec<usize> = if matching.iter().any(|i| app.midi.selected.contains(i)) {
            matching.into_iter().filter(|i| app.midi.selected.contains(i)).collect()
        } else if !matching.is_empty() {
            matching
        } else if let Some((i, _)) = sequence
            .notes
            .iter()
            .enumerate()
            .min_by_key(|(_, n)| ((g.x_of(n.start) - p.x).abs() * 10.0) as i64)
            .filter(|(_, n)| (g.x_of(n.start) - p.x).abs() <= 24.0)
        {
            vec![i]
        } else {
            Vec::new()
        };
        for i in targets {
            let _ = app.engine.execute_merged("midi.note_edit", &json!({"clip": cid.0, "index": i, "velocity": v}), &format!("vel:{}", cid.0));
        }
    }
    if vresp.drag_stopped() {
        app.engine.end_merge();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_lines_are_bounded_by_the_roll_width_not_the_clip_length() {
        let sixteenth = TICKS_PER_QUARTER / 4;
        assert_eq!(grid_stride(sixteenth, 1000.0 / (16.0 * TICKS_PER_QUARTER as f32)), sixteenth);
        let (len, px_per_tick) = (1_000_000_000i64, 1000.0 / 1_000_000_000.0f32);
        let step = grid_stride(sixteenth, px_per_tick);
        assert_eq!(step % (TICKS_PER_QUARTER * 4), 0, "lines fall on bars");
        assert!((len / step) <= 251, "{} lines", len / step);
        let dotted = TICKS_PER_QUARTER * 3 / 2;
        let step = grid_stride(dotted, px_per_tick);
        assert_eq!((step % dotted, step % (TICKS_PER_QUARTER * 4)), (0, 0), "lines are snap positions on bars: {step}");
        assert!((len / step) <= 251, "{} lines", len / step);
        assert!(grid_stride(0, 0.0) >= TICKS_PER_QUARTER * 4, "a zero grid or width still advances");
    }

    #[test]
    fn a_trim_moves_only_the_dragged_end() {
        let (start, length, grid) = (960, 480, 120);
        for dx in [-2000, -240, 0, 240, 2000] {
            let (s, l) = trimmed(start, length, NoteEnd::Start, dx, grid, (0, i64::MAX));
            assert_eq!(s + l, start + length, "a start trim by {dx} keeps the end");
            assert!(s >= 0 && l >= grid, "a start trim by {dx} keeps the note on the timeline and at least a grid step long");
            let (s, l) = trimmed(start, length, NoteEnd::End, dx, grid, (0, i64::MAX));
            assert_eq!(s, start, "an end trim by {dx} keeps the start");
            assert!(l >= grid, "an end trim by {dx} keeps the note at least a grid step long");
        }
        let (s, l) = trimmed(100, 30, NoteEnd::Start, -50, 120, (0, i64::MAX));
        assert!(s < 100 && s + l == 130);
    }

    #[test]
    fn a_trim_stops_at_the_next_note_of_the_same_pitch() {
        let note = |pitch, start, length| soundcraft_midi::Note { pitch, velocity: 100, release_velocity: 64, channel: 0, start, length };
        let notes = [note(60, 0, 480), note(60, 960, 480), note(62, 0, 2000)];
        let (s, l) = trimmed(0, 480, NoteEnd::End, 5000, 120, trim_room(&notes, 0));
        assert!(s + l <= 960, "the first C stops before the second: ends at {}", s + l);
        assert!(s + l > 480, "but still grows");
        let (s, _) = trimmed(960, 480, NoteEnd::Start, -5000, 120, trim_room(&notes, 1));
        assert!((480..960).contains(&s), "the second C stops after the first: starts at {s}");
        let (_, l) = trimmed(0, 2000, NoteEnd::End, 500, 120, trim_room(&notes, 2));
        assert!(l > 2000, "other pitches don't limit a trim");
        let nested = [note(60, 0, 2000), note(60, 480, 480)];
        let (_, l) = trimmed(480, 480, NoteEnd::End, 500, 120, trim_room(&nested, 1));
        assert!(l <= 480, "a nested note's end adds no overlap: length {l}");
        let (s, _) = trimmed(480, 480, NoteEnd::Start, -500, 120, trim_room(&nested, 1));
        assert!(s >= 480, "nor does its start: starts at {s}");
    }

    #[test]
    fn the_other_selected_notes_stay_selected_after_a_re_sort() {
        let note = |start| soundcraft_midi::Note { pitch: 60, velocity: 100, release_velocity: 64, channel: 0, start, length: 10 };
        let notes = [note(50), note(100), note(200)];
        assert_eq!(reselected(&notes, &[note(200)], 0), [0, 2]);
    }

    #[test]
    fn every_note_keeps_a_middle_that_moves_it() {
        for width in [3.0f32, 10.0, 40.0, 400.0] {
            assert!(2.0 * trim_zone(width) < width, "a {width} pt note has a middle outside its trim zones");
        }
        assert!(trim_zone(400.0) > trim_zone(3.0), "wide notes get a larger zone than narrow ones");
    }

    #[test]
    fn switching_clip_drops_selection_and_gestures() {
        let mut st = MidiEditorState { selected: vec![0, 2], clip: Some(ClipId(1)), band: Some(pos2(1.0, 2.0)), ..Default::default() };
        st.switch_clip(ClipId(1));
        assert_eq!(st.selected, vec![0, 2]);
        st.switch_clip(ClipId(2));
        assert!(st.selected.is_empty());
        assert!(st.drag.is_none() && st.band.is_none());
        assert_eq!(st.clip, Some(ClipId(2)));
    }

    #[test]
    fn scale_quantize_snaps_notes_to_c_major() {
        // C#4 (61) snaps to C4 (60) or D4 (62) in C Major; E4 (64) stays E4 (64).
        let snapped = snap_pitch_to_scale(61, Some(0), ScaleKind::Major);
        assert!(snapped == 60 || snapped == 62);
        assert_eq!(snap_pitch_to_scale(64, Some(0), ScaleKind::Major), 64);
    }

    #[test]
    fn velocity_color_progresses_from_cool_blue_to_red() {
        let soft = velocity_color(10);
        let loud = velocity_color(127);
        assert!(soft.b() > soft.r(), "soft notes are blue-tinted");
        assert!(loud.r() > loud.b(), "loud notes are red-tinted");
    }
}
