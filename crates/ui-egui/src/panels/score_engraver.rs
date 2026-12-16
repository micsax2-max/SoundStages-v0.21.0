//! Music notation engraving engine for the Score Editor.
//!
//! Combines bundled `LASSUS.TTF` music font glyphs (clefs, naturals, note symbols) with
//! publication-grade vector engraving for angled noteheads, stems, sloped/horizontal beams,
//! flags, rests, accidentals, key signatures, time signatures, ledger lines, and barlines.

use crate::fonts::music;
use crate::theme::{bold, regular};
use egui::{Align2, Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};
use soundcraft_midi::Note;
use soundcraft_time::TICKS_PER_QUARTER;

/// Half the distance between adjacent staff lines (one diatonic step).
pub(super) const STEP: f32 = 5.0;
/// Distance between two adjacent staff lines (`2 * STEP`).
pub(super) const LINE_SP: f32 = STEP * 2.0;
/// Horizontal breathing room after every barline before beat 1 (keeps notes & accidentals clear of barlines).
pub(super) const BAR_LEFT_PAD: f32 = 16.0;
/// Horizontal breathing room at the end of every bar before the next barline.
pub(super) const BAR_RIGHT_PAD: f32 = 10.0;
/// `LASSUS.TTF` font size calibrated to `LINE_SP = 10.0` (notehead ~8.5 px, stem ~37 px).
const STAFF_MUSIC_SIZE: f32 = 108.0;
/// `LASSUS.TTF` baseline offset from `Align2::LEFT_TOP` (`hhea.ascender / upm = 586 / 1000`).
pub(super) const LASSUS_BASELINE: f32 = 0.586;

/// One measure's tick and horizontal geometry, supporting mid-score time & key signature changes.
#[derive(Clone, Copy, Debug)]
pub(super) struct BarSpan {
    pub(super) start_tick: i64,
    pub(super) len_ticks: i64,
    pub(super) x_barline: f32,
    pub(super) x_content: f32,
    pub(super) x_end: f32,
    pub(super) bar_num: i64,
    pub(super) num: u32,
    pub(super) den: u32,
    pub(super) key: KeySig,
    /// True when this bar changes meter from the preceding bar (draw mid-score time signature).
    pub(super) show_meter: bool,
    /// True when this bar changes key signature from the preceding bar (draw mid-score key signature).
    pub(super) show_key: bool,
}

/// Maps musical ticks to horizontal X coordinates across variable-meter/key bars with barline padding.
#[derive(Clone, Debug)]
pub(super) struct BarLayout {
    pub(super) left: f32,
    pub(super) px_per_tick: f32,
    pub(super) bars: Vec<BarSpan>,
}

impl BarLayout {
    /// Build a variable-meter/key bar layout from `tempo` and `key_changes` starting at `base_tick`.
    pub(super) fn build(
        tempo: &soundcraft_time::TempoMap,
        key_changes: &[(i64, KeySig)],
        default_key: KeySig,
        base_tick: i64,
        min_ticks: i64,
        left: f32,
        px_per_tick: f32,
    ) -> Self {
        let key_at = |abs_tick: i64| -> KeySig { key_changes.iter().rev().find(|(t, _)| *t <= abs_tick).map_or(default_key, |(_, k)| *k) };
        let mut bars = Vec::new();
        let mut tick = 0i64;
        let mut x = left;
        let mut prev_meter: Option<(u32, u32)> = None;
        let mut prev_key: Option<KeySig> = None;
        let mut guard = 0;
        while (tick < min_ticks || bars.len() < 4) && guard < 2000 {
            let abs_tick = base_tick + tick;
            let m = tempo.meter_at_tick(abs_tick);
            let bb = tempo.bar_beat_at_tick(abs_tick);
            let cur_key = key_at(abs_tick);
            let len_ticks = m.ticks_per_bar().max(TICKS_PER_QUARTER);
            let show_meter = prev_meter.is_some_and(|pm| pm != (m.numerator, m.denominator));
            let show_key = prev_key.is_some_and(|pk| pk != cur_key);
            prev_meter = Some((m.numerator, m.denominator));
            prev_key = Some(cur_key);
            let key_pad = if show_key { key_sig_width(cur_key).max(20.0) + 6.0 } else { 0.0 };
            let meter_pad = if show_meter { 28.0 } else { 0.0 };
            let left_pad = if show_key || show_meter { BAR_LEFT_PAD + key_pad + meter_pad } else { BAR_LEFT_PAD };
            let x_content = x + left_pad;
            let x_end = x_content + len_ticks as f32 * px_per_tick + BAR_RIGHT_PAD;
            bars.push(BarSpan {
                start_tick: tick,
                len_ticks,
                x_barline: x,
                x_content,
                x_end,
                bar_num: bb.bar,
                num: m.numerator,
                den: m.denominator,
                key: cur_key,
                show_meter,
                show_key,
            });
            tick += len_ticks;
            x = x_end;
            guard += 1;
        }
        Self { left, px_per_tick, bars }
    }

    /// Active key signature at clip-relative `tick`.
    pub(super) fn key_at_tick(&self, tick: i64, fallback: KeySig) -> KeySig {
        self.bars.iter().find(|b| tick >= b.start_tick && tick < b.start_tick + b.len_ticks).or_else(|| self.bars.last()).map_or(fallback, |b| b.key)
    }

    /// Rightmost X coordinate (end of the last bar).
    pub(super) fn total_right(&self) -> f32 {
        self.bars.last().map_or(self.left, |b| b.x_end)
    }

    /// Total clip-relative ticks covered by all bars.
    pub(super) fn total_ticks(&self) -> i64 {
        self.bars.last().map_or(0, |b| b.start_tick + b.len_ticks)
    }

    /// X coordinate of a clip-relative musical `tick`.
    pub(super) fn x_of_tick(&self, tick: i64) -> f32 {
        if let Some(b) = self.bars.iter().find(|b| tick >= b.start_tick && tick < b.start_tick + b.len_ticks) {
            return b.x_content + (tick - b.start_tick) as f32 * self.px_per_tick;
        }
        if tick < 0 {
            return self.left + BAR_LEFT_PAD + tick as f32 * self.px_per_tick;
        }
        let end_t = self.total_ticks();
        self.total_right() + (tick - end_t) as f32 * self.px_per_tick
    }

    /// Inverse of `x_of_tick`: convert an X coordinate back to a clip-relative tick.
    pub(super) fn tick_of_x(&self, x: f32) -> i64 {
        if let Some(b) = self.bars.iter().find(|b| x >= b.x_barline && x < b.x_end) {
            let rel_px = (x - b.x_content).clamp(0.0, b.len_ticks as f32 * self.px_per_tick);
            return b.start_tick + (rel_px / self.px_per_tick.max(1e-4)).round() as i64;
        }
        if x < self.left {
            return 0;
        }
        self.total_ticks()
    }

    /// Find the bar containing horizontal coordinate `x`.
    pub(super) fn bar_at_x(&self, x: f32) -> Option<&BarSpan> {
        self.bars.iter().find(|b| x >= b.x_barline && x < b.x_end).or_else(|| self.bars.last())
    }
}

/// Selected note highlight color (Logic-style green).
pub(super) const SELECT_GREEN: Color32 = Color32::from_rgb(58, 166, 74);
/// Crisp black ink for engraved notation.
pub(super) const INK: Color32 = Color32::from_rgb(18, 18, 22);

/// Staff style / clef layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum StaffStyle {
    #[default]
    Grand,
    Treble,
    Bass,
    Alto,
    Tenor,
}

impl StaffStyle {
    pub(super) const ALL: [Self; 5] = [Self::Grand, Self::Treble, Self::Bass, Self::Alto, Self::Tenor];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Grand => "Piano (Grand)",
            Self::Treble => "Treble",
            Self::Bass => "Bass",
            Self::Alto => "Alto",
            Self::Tenor => "Tenor",
        }
    }

    /// Diatonic step (C4 = 0) of the 5 staff lines for a single-staff style, or the treble/bass pair.
    pub(super) fn staff_lines(self) -> &'static [i32] {
        match self {
            Self::Grand => &[2, 4, 6, 8, 10, -2, -4, -6, -8, -10],
            Self::Treble => &[2, 4, 6, 8, 10],
            Self::Bass => &[-10, -8, -6, -4, -2],
            Self::Alto => &[-4, -2, 0, 2, 4],
            Self::Tenor => &[-6, -4, -2, 0, 2],
        }
    }

    /// Middle line diatonic step (used for stem direction and rest centering).
    pub(super) fn mid_step(self, note_step: i32) -> i32 {
        match self {
            Self::Grand => {
                if note_step >= 0 {
                    6
                } else {
                    -6
                }
            }
            Self::Treble => 6,
            Self::Bass => -6,
            Self::Alto => 0,
            Self::Tenor => -2,
        }
    }

    /// Y coordinate of diatonic step `step` relative to `ref_y` (center of the staff system).
    pub(super) fn y_of(self, ref_y: f32, step: i32) -> f32 {
        let center_step = match self {
            Self::Grand => 0,
            Self::Treble => 6,
            Self::Bass => -6,
            Self::Alto => 0,
            Self::Tenor => -2,
        };
        ref_y - (step - center_step) as f32 * STEP
    }

    /// Inverse of `y_of`: convert a Y coordinate back to the nearest diatonic step.
    pub(super) fn step_of_y(self, ref_y: f32, y: f32) -> i32 {
        let center_step = match self {
            Self::Grand => 0,
            Self::Treble => 6,
            Self::Bass => -6,
            Self::Alto => 0,
            Self::Tenor => -2,
        };
        center_step + ((ref_y - y) / STEP).round() as i32
    }

    /// Top and bottom staff line Y coordinates (for barlines and left bracket).
    pub(super) fn barline_span(self, ref_y: f32) -> (f32, f32) {
        let lines = self.staff_lines();
        let hi = lines.iter().copied().max().unwrap_or(10);
        let lo = lines.iter().copied().min().unwrap_or(-10);
        (self.y_of(ref_y, hi), self.y_of(ref_y, lo))
    }

    /// Ledger line diatonic steps needed for a note at `step`.
    pub(super) fn ledgers(self, step: i32) -> Vec<i32> {
        match self {
            Self::Grand => {
                if step >= 12 {
                    (12..=step).step_by(2).collect()
                } else if step <= -12 {
                    (step..=-12).filter(|s| s % 2 == 0).collect()
                } else if step == 0 {
                    vec![0]
                } else {
                    Vec::new()
                }
            }
            _ => {
                let lines = self.staff_lines();
                let hi = lines.iter().copied().max().unwrap_or(10);
                let lo = lines.iter().copied().min().unwrap_or(-10);
                if step >= hi + 2 {
                    ((hi + 2)..=step).step_by(2).collect()
                } else if step <= lo - 2 {
                    (step..=(lo - 2)).filter(|s| (s - lo).rem_euclid(2) == 0).collect()
                } else {
                    Vec::new()
                }
            }
        }
    }
}

/// Key signature (number of sharps > 0 or flats < 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) struct KeySig(pub(super) i8);

impl KeySig {
    pub(super) const ALL: [Self; 11] = [Self(0), Self(1), Self(2), Self(3), Self(4), Self(5), Self(-1), Self(-2), Self(-3), Self(-4), Self(-5)];

    pub(super) fn label(self) -> &'static str {
        match self.0 {
            0 => "C maj / A min",
            1 => "G maj (1#)",
            2 => "D maj (2#)",
            3 => "A maj (3#)",
            4 => "E maj (4#)",
            5 => "B maj (5#)",
            -1 => "F maj (1b)",
            -2 => "Bb maj (2b)",
            -3 => "Eb maj (3b)",
            -4 => "Ab maj (4b)",
            -5 => "Db maj (5b)",
            _ => "C maj",
        }
    }

    /// Canonical key string stored in `session.key_signatures` via `event.add_key_change`.
    pub(super) fn canonical(self) -> &'static str {
        match self.0 {
            0 => "C major",
            1 => "G major",
            2 => "D major",
            3 => "A major",
            4 => "E major",
            5 => "B major",
            -1 => "F major",
            -2 => "Bb major",
            -3 => "Eb major",
            -4 => "Ab major",
            -5 => "Db major",
            _ => "C major",
        }
    }

    /// Parse a stored key signature string (e.g. `"G major"`, `"Eb major"`, `"D minor"`).
    pub(super) fn parse(name: &str) -> Self {
        let lower = name.trim().to_ascii_lowercase();
        match lower.as_str() {
            "g major" | "e minor" => Self(1),
            "d major" | "b minor" => Self(2),
            "a major" | "f# minor" => Self(3),
            "e major" | "c# minor" => Self(4),
            "b major" | "g# minor" => Self(5),
            "f major" | "d minor" => Self(-1),
            "bb major" | "g minor" => Self(-2),
            "eb major" | "c minor" => Self(-3),
            "ab major" | "f minor" => Self(-4),
            "db major" | "bb minor" => Self(-5),
            _ => Self(0),
        }
    }

    /// Default alteration (-1 flat, 0 natural, +1 sharp) for a diatonic pitch class (0=C..6=B).
    pub(super) fn default_alt(self, pc_diatonic: usize) -> i8 {
        const SHARP_ORDER: [usize; 7] = [3, 0, 4, 1, 5, 2, 6]; // F C G D A E B
        const FLAT_ORDER: [usize; 7] = [6, 2, 5, 1, 4, 0, 3]; // B E A D G C F
        if self.0 > 0 {
            if SHARP_ORDER.iter().take(self.0 as usize).any(|&x| x == pc_diatonic) { 1 } else { 0 }
        } else if self.0 < 0 {
            if FLAT_ORDER.iter().take((-self.0) as usize).any(|&x| x == pc_diatonic) { -1 } else { 0 }
        } else {
            0
        }
    }

    pub(super) fn uses_flats(self) -> bool {
        self.0 < 0
    }
}

/// Accidental symbol to draw before a notehead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Accidental {
    Sharp,
    Flat,
    Natural,
}

/// Diatonic step (C4 = 0) and accidental alteration (-1, 0, +1) for a MIDI pitch.
pub(super) fn spell_pitch(pitch: u8, key: KeySig) -> (i32, i8) {
    let p = i32::from(pitch);
    let oct = p.div_euclid(12) - 5;
    let flats = key.uses_flats();
    let (step, alt) = match p.rem_euclid(12) {
        0 => (0, 0),
        1 => {
            if flats {
                (1, -1)
            } else {
                (0, 1)
            }
        }
        2 => (1, 0),
        3 => {
            if flats {
                (2, -1)
            } else {
                (1, 1)
            }
        }
        4 => (2, 0),
        5 => (3, 0),
        6 => {
            if flats {
                (4, -1)
            } else {
                (3, 1)
            }
        }
        7 => (4, 0),
        8 => {
            if flats {
                (5, -1)
            } else {
                (4, 1)
            }
        }
        9 => (5, 0),
        10 => {
            if flats {
                (6, -1)
            } else {
                (5, 1)
            }
        }
        _ => (6, 0),
    };
    (oct * 7 + step, alt)
}

/// Convert a diatonic step (C4 = 0) to its natural MIDI pitch (applying key signature).
pub(super) fn step_to_midi(step: i32, key: KeySig) -> u8 {
    const NAT: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
    let oct = step.div_euclid(7);
    let d = step.rem_euclid(7) as usize;
    let alt = i32::from(key.default_alt(d));
    ((oct + 5) * 12 + NAT[d] + alt).clamp(0, 127) as u8
}

/// Human-readable MIDI note name (e.g. `D3`, `F#4`).
pub(super) fn pitch_name(pitch: u8, key: KeySig) -> String {
    const NAMES_SHARP: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    const NAMES_FLAT: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];
    let oct = i32::from(pitch) / 12 - 1;
    let pc = (pitch % 12) as usize;
    let name = if key.uses_flats() { NAMES_FLAT[pc] } else { NAMES_SHARP[pc] };
    format!("{name}{oct}")
}

/// Display quantize grid (visual engraving grid).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum DisplayQuantize {
    Off,
    Q4,
    Q8,
    #[default]
    Q16,
    Q32,
    Q8T,
    Q16T,
}

impl DisplayQuantize {
    pub(super) const ALL: [Self; 7] = [Self::Off, Self::Q4, Self::Q8, Self::Q16, Self::Q32, Self::Q8T, Self::Q16T];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Q4 => "4",
            Self::Q8 => "8",
            Self::Q16 => "16,24",
            Self::Q32 => "32",
            Self::Q8T => "8T",
            Self::Q16T => "16T",
        }
    }

    pub(super) fn ticks(self) -> i64 {
        match self {
            Self::Off => 1,
            Self::Q4 => TICKS_PER_QUARTER,
            Self::Q8 => TICKS_PER_QUARTER / 2,
            Self::Q16 => TICKS_PER_QUARTER / 4,
            Self::Q32 => TICKS_PER_QUARTER / 8,
            Self::Q8T => TICKS_PER_QUARTER / 3,
            Self::Q16T => TICKS_PER_QUARTER / 6,
        }
    }
}

/// Rhythmic duration value for notation and Part Box insertion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NoteDur {
    /// Base value: 1=whole, 2=half, 4=quarter, 8=eighth, 16=sixteenth, 32=thirty-second.
    pub(super) base: u8,
    pub(super) dotted: bool,
    pub(super) triplet: bool,
}

impl Default for NoteDur {
    fn default() -> Self {
        Self { base: 4, dotted: false, triplet: false }
    }
}

impl NoteDur {
    pub(super) fn ticks(self) -> i64 {
        let base_ticks = match self.base {
            1 => TICKS_PER_QUARTER * 4,
            2 => TICKS_PER_QUARTER * 2,
            4 => TICKS_PER_QUARTER,
            8 => TICKS_PER_QUARTER / 2,
            16 => TICKS_PER_QUARTER / 4,
            _ => TICKS_PER_QUARTER / 8,
        };
        let t = if self.triplet { (base_ticks * 2) / 3 } else { base_ticks };
        if self.dotted { (t * 3) / 2 } else { t }
    }

    pub(super) fn beams(self) -> u8 {
        match self.base {
            8 => 1,
            16 => 2,
            32 => 3,
            _ => 0,
        }
    }

    pub(super) fn is_hollow(self) -> bool {
        self.base <= 2
    }

    pub(super) fn has_stem(self) -> bool {
        self.base >= 2
    }

    /// Classify a tick duration into the closest standard engraving duration.
    pub(super) fn from_ticks(ticks: i64, max_dots: u8) -> Self {
        let q = ticks as f32 / TICKS_PER_QUARTER as f32;
        let allow_dot = max_dots > 0;
        if q >= 3.5 {
            Self { base: 1, dotted: false, triplet: false }
        } else if allow_dot && q >= 2.6 {
            Self { base: 2, dotted: true, triplet: false }
        } else if q >= 1.75 {
            Self { base: 2, dotted: false, triplet: false }
        } else if allow_dot && q >= 1.3 {
            Self { base: 4, dotted: true, triplet: false }
        } else if q >= 0.82 {
            Self { base: 4, dotted: false, triplet: false }
        } else if allow_dot && q >= 0.64 {
            Self { base: 8, dotted: true, triplet: false }
        } else if q >= 0.42 {
            Self { base: 8, dotted: false, triplet: false }
        } else if allow_dot && q >= 0.31 {
            Self { base: 16, dotted: true, triplet: false }
        } else if q >= 0.19 {
            Self { base: 16, dotted: false, triplet: false }
        } else {
            Self { base: 32, dotted: false, triplet: false }
        }
    }
}

/// Prepared engraved note ready for beaming, drawing, and hit-testing.
#[derive(Clone, Copy, Debug)]
pub(super) struct EngravedNote {
    pub(super) index: usize,
    pub(super) pitch: u8,
    pub(super) start: i64,
    pub(super) len: i64,
    pub(super) dur: NoteDur,
    pub(super) step: i32,
    pub(super) accidental: Option<Accidental>,
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) stem_up: bool,
    pub(super) selected: bool,
}

/// Options controlling display quantization and engraving.
#[derive(Clone, Copy, Debug)]
pub(super) struct EngraveOpts {
    pub(super) style: StaffStyle,
    pub(super) key: KeySig,
    pub(super) quantize: DisplayQuantize,
    pub(super) interpretation: bool,
    pub(super) no_overlap: bool,
    pub(super) max_dots: u8,
    pub(super) ticks_per_bar: i64,
}

/// Prepare display-quantized engraved notes with per-bar accidental tracking and barline padding.
pub(super) fn prepare_notes(notes: &[Note], selected: &[usize], opts: EngraveOpts, layout: &BarLayout, ref_y: f32) -> Vec<EngravedNote> {
    let q = opts.quantize.ticks().max(1);
    let snap = |t: i64| if opts.quantize == DisplayQuantize::Off { t } else { ((t + q / 2) / q) * q };
    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_by_key(|&i| (notes[i].start, notes[i].pitch));

    let mut out = Vec::with_capacity(notes.len());
    let mut cur_bar = i64::MIN;
    let mut bar_acc: std::collections::HashMap<i32, i8> = std::collections::HashMap::new();

    for (pos_i, &idx) in order.iter().enumerate() {
        let n = &notes[idx];
        let start = snap(n.start).max(0);
        let mut len = if opts.interpretation { snap(n.length).max(q) } else { n.length.max(1) };
        if opts.no_overlap
            && let Some(&next_idx) = order.get(pos_i + 1)
        {
            let next_start = snap(notes[next_idx].start).max(0);
            if next_start > start && start + len > next_start {
                len = next_start - start;
            }
        }
        let bar = start / opts.ticks_per_bar.max(1);
        if bar != cur_bar {
            cur_bar = bar;
            bar_acc.clear();
        }
        let bar_key = layout.key_at_tick(start, opts.key);
        let (step, alt) = spell_pitch(n.pitch, bar_key);
        let d_pc = step.rem_euclid(7) as usize;
        let expected = bar_acc.get(&step).copied().unwrap_or_else(|| bar_key.default_alt(d_pc));
        let accidental = if alt != expected {
            bar_acc.insert(step, alt);
            Some(match alt {
                1 => Accidental::Sharp,
                -1 => Accidental::Flat,
                _ => Accidental::Natural,
            })
        } else {
            None
        };
        let dur = NoteDur::from_ticks(len, opts.max_dots);
        let x = layout.x_of_tick(start);
        let y = opts.style.y_of(ref_y, step);
        let stem_up = step < opts.style.mid_step(step);
        out.push(EngravedNote { index: idx, pitch: n.pitch, start, len, dur, step, accidental, x, y, stem_up, selected: selected.contains(&idx) });
    }
    out
}

/// Draw a clef at `(x, ref_y)` using `LASSUS.TTF` for Bass/Alto/Tenor and smooth curves for Treble.
pub(super) fn draw_clef(p: &Painter, style: StaffStyle, x: f32, ref_y: f32, col: Color32) {
    match style {
        StaffStyle::Grand => {
            draw_treble_clef(p, x, style.y_of(ref_y, 6), col);
            draw_bass_clef(p, x, style.y_of(ref_y, -6), col);
            let (top, bot) = style.barline_span(ref_y);
            draw_brace(p, x - 16.0, top, bot, col);
        }
        StaffStyle::Treble => draw_treble_clef(p, x, style.y_of(ref_y, 6), col),
        StaffStyle::Bass => draw_bass_clef(p, x, style.y_of(ref_y, -6), col),
        StaffStyle::Alto | StaffStyle::Tenor => {
            let sz = 104.0;
            p.text(pos2(x - 11.0, ref_y - 0.406 * sz), Align2::LEFT_TOP, "\u{00F0}", music(sz), col);
        }
    }
}

/// Engraved Bass Clef from `LASSUS.TTF` (`\u{00D0}`).
fn draw_bass_clef(p: &Painter, x: f32, mid_y: f32, col: Color32) {
    let sz = 104.0;
    p.text(pos2(x - 12.0, mid_y - 4.0 - 0.367 * sz), Align2::LEFT_TOP, "\u{00D0}", music(sz), col);
}

/// Smooth calligraphic Treble Clef (G-clef) centered on the middle line (B4).
fn draw_treble_clef(p: &Painter, x: f32, mid_y: f32, col: Color32) {
    let g_y = mid_y + LINE_SP;
    let mut spiral = Vec::with_capacity(32);
    for i in 0..=30 {
        let t = i as f32 / 30.0;
        let a = -0.35 + t * 5.05;
        let r = 2.4 + t * 8.4;
        spiral.push(pos2(x + a.cos() * r * 0.90, g_y + a.sin() * r * 0.96));
    }
    p.add(Shape::line(spiral, Stroke::new(2.1, col)));
    let top_y = mid_y - LINE_SP * 3.0;
    let bot_y = mid_y + LINE_SP * 2.85;
    let mut loop_pts = Vec::with_capacity(20);
    for i in 0..=16 {
        let t = i as f32 / 16.0;
        let a = -std::f32::consts::FRAC_PI_2 + t * std::f32::consts::TAU * 0.85;
        let lx = x + 1.8 + a.cos() * 4.2 * (0.4 + 0.6 * t);
        let ly = top_y + 9.0 + a.sin() * 9.5;
        loop_pts.push(pos2(lx, ly));
    }
    p.add(Shape::line(loop_pts, Stroke::new(1.9, col)));
    let spine = vec![
        pos2(x - 1.5, top_y + 10.0),
        pos2(x + 0.5, mid_y),
        pos2(x + 1.5, bot_y - 6.0),
        pos2(x - 0.5, bot_y - 0.5),
        pos2(x - 4.2, bot_y + 0.8),
        pos2(x - 6.2, bot_y - 2.2),
    ];
    p.add(Shape::line(spine, Stroke::new(1.8, col)));
    p.circle_filled(pos2(x - 5.8, bot_y - 2.4), 2.4, col);
}

/// Grand-staff curly brace connecting treble and bass staves.
fn draw_brace(p: &Painter, x: f32, top: f32, bot: f32, col: Color32) {
    let mid = (top + bot) * 0.5;
    let pts = vec![
        pos2(x + 5.0, top),
        pos2(x + 1.0, top + 6.0),
        pos2(x + 2.5, mid - 8.0),
        pos2(x - 3.0, mid),
        pos2(x + 2.5, mid + 8.0),
        pos2(x + 1.0, bot - 6.0),
        pos2(x + 5.0, bot),
    ];
    p.add(Shape::line(pts, Stroke::new(2.0, col)));
}

/// Width consumed by `key`'s accidentals in the clef header (including trailing gap).
pub(super) fn key_sig_width(key: KeySig) -> f32 {
    let n = key.0.unsigned_abs().min(5);
    if n == 0 { 0.0 } else { f32::from(n) * 11.0 + 14.0 }
}

/// Draw key signature accidentals after the clef; returns the horizontal width consumed.
pub(super) fn draw_key_signature(p: &Painter, style: StaffStyle, key: KeySig, x0: f32, ref_y: f32, col: Color32) -> f32 {
    if key.0 == 0 {
        return 0.0;
    }
    const TREBLE_SHARPS: [i32; 5] = [10, 7, 11, 8, 5]; // F5 C5 G5 D5 A4
    const TREBLE_FLATS: [i32; 5] = [6, 9, 5, 8, 4]; // B4 E5 A4 D5 G4
    const BASS_SHARPS: [i32; 5] = [-4, -7, -3, -6, -9]; // F3 C3 G3 D3 A2
    const BASS_FLATS: [i32; 5] = [-8, -5, -9, -6, -10]; // B2 E3 A2 D3 G2
    let n = key.0.unsigned_abs().min(5) as usize;
    let acc = if key.0 > 0 { Accidental::Sharp } else { Accidental::Flat };
    let draw_set = |steps: &[i32; 5]| {
        for (i, &st) in steps.iter().take(n).enumerate() {
            draw_accidental(p, acc, x0 + i as f32 * 11.0, style.y_of(ref_y, st), col);
        }
    };
    match style {
        StaffStyle::Grand => {
            draw_set(if key.0 > 0 { &TREBLE_SHARPS } else { &TREBLE_FLATS });
            draw_set(if key.0 > 0 { &BASS_SHARPS } else { &BASS_FLATS });
        }
        StaffStyle::Bass => draw_set(if key.0 > 0 { &BASS_SHARPS } else { &BASS_FLATS }),
        _ => draw_set(if key.0 > 0 { &TREBLE_SHARPS } else { &TREBLE_FLATS }),
    }
    key_sig_width(key)
}

/// Draw stacked time signature digits (e.g. `4/4`, `3/4`, `6/8`) on the staff.
pub(super) fn draw_time_signature(p: &Painter, style: StaffStyle, num: u32, den: u32, x: f32, ref_y: f32, col: Color32) {
    let draw_one = |mid_y: f32| {
        p.text(pos2(x, mid_y - LINE_SP * 0.95), Align2::CENTER_CENTER, num.to_string(), bold(17.0), col);
        p.text(pos2(x, mid_y + LINE_SP * 1.05), Align2::CENTER_CENTER, den.to_string(), bold(17.0), col);
    };
    match style {
        StaffStyle::Grand => {
            draw_one(style.y_of(ref_y, 6));
            draw_one(style.y_of(ref_y, -6));
        }
        _ => draw_one(ref_y),
    }
}

/// Draw a Sharp, Flat, or Natural (`LASSUS.TTF` `\u{00FD}`) accidental centered at `(x, y)`.
pub(super) fn draw_accidental(p: &Painter, acc: Accidental, x: f32, y: f32, col: Color32) {
    match acc {
        Accidental::Sharp => {
            for dx in [-2.2, 2.0] {
                p.line_segment([pos2(x + dx, y - 6.5), pos2(x + dx, y + 6.5)], Stroke::new(1.15, col));
            }
            for dy in [-2.2, 2.2] {
                p.line_segment([pos2(x - 4.4, y + dy + 1.0), pos2(x + 4.4, y + dy - 1.2)], Stroke::new(1.8, col));
            }
        }
        Accidental::Flat => {
            p.line_segment([pos2(x - 2.2, y - 8.5), pos2(x - 2.2, y + 4.5)], Stroke::new(1.3, col));
            let belly = vec![pos2(x - 2.2, y - 0.5), pos2(x + 1.5, y - 2.2), pos2(x + 3.2, y), pos2(x + 1.8, y + 2.8), pos2(x - 2.2, y + 4.5)];
            p.add(Shape::line(belly, Stroke::new(1.5, col)));
        }
        Accidental::Natural => {
            let sz = 68.0;
            p.text(pos2(x - 2.5, y - LASSUS_BASELINE * sz), Align2::LEFT_TOP, "\u{00FD}", music(sz), col);
        }
    }
}

/// Draw a `LASSUS.TTF` whole/single note glyph aligned to the staff baseline, returning true if drawn.
fn draw_lassus_single_note(p: &Painter, n: EngravedNote, col: Color32) -> bool {
    let glyph = match (n.dur.base, n.stem_up) {
        (1, _) => "\u{0161}",     // Whole note
        (2, true) => "\u{0160}",  // Half note stem up
        (4, true) => "\u{0141}",  // Quarter note stem up
        (4, false) => "\u{00FE}", // Quarter note stem down
        (8, true) => "\u{00DD}",  // Eighth note stem up
        (8, false) => "\u{00DE}", // Eighth note stem down
        _ => return false,
    };
    let half_w = if n.dur.base == 1 { 7.2 } else { 5.4 };
    p.text(pos2(n.x - half_w, n.y - LASSUS_BASELINE * STAFF_MUSIC_SIZE), Align2::LEFT_TOP, glyph, music(STAFF_MUSIC_SIZE), col);
    if n.dur.dotted {
        p.circle_filled(pos2(n.x + half_w + 4.5, n.y - 1.5), 1.8, col);
    }
    true
}

/// Draw a tilted oval notehead (used for beamed groups, chords, and stem-down half notes).
pub(super) fn draw_notehead(p: &Painter, pos: Pos2, dur: NoteDur, col: Color32) {
    if dur.base == 1 {
        p.text(pos2(pos.x - 7.2, pos.y - LASSUS_BASELINE * STAFF_MUSIC_SIZE), Align2::LEFT_TOP, "\u{0161}", music(STAFF_MUSIC_SIZE), col);
        if dur.dotted {
            p.circle_filled(pos2(pos.x + 11.0, pos.y - 1.5), 1.8, col);
        }
        return;
    }
    let rx = 5.4;
    let ry = 3.8;
    let tilt = -0.32_f32;
    let (s, c) = tilt.sin_cos();
    let pts: Vec<Pos2> = (0..16)
        .map(|i| {
            let a = i as f32 * std::f32::consts::TAU / 16.0;
            let ex = a.cos() * rx;
            let ey = a.sin() * ry;
            pos2(pos.x + ex * c - ey * s, pos.y + ex * s + ey * c)
        })
        .collect();
    if dur.is_hollow() {
        p.add(Shape::closed_line(pts, Stroke::new(1.75, col)));
    } else {
        p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
    }
    if dur.dotted {
        p.circle_filled(pos2(pos.x + rx + 4.2, pos.y - 1.2), 1.8, col);
    }
}

/// Draw a rest of duration `dur` centered on the staff at `(x, mid_y)`.
pub(super) fn draw_rest(p: &Painter, dur: NoteDur, x: f32, mid_y: f32, col: Color32) {
    match dur.base {
        1 => {
            // Whole rest: solid rectangle hanging below line 4 (one space above middle line).
            let line4_y = mid_y - LINE_SP;
            p.rect_filled(Rect::from_min_size(pos2(x - 5.5, line4_y), vec2(11.0, 4.6)), 0.0, col);
        }
        2 => {
            // Half rest: solid rectangle sitting on top of middle line (line 3).
            p.rect_filled(Rect::from_min_size(pos2(x - 5.5, mid_y - 4.6), vec2(11.0, 4.6)), 0.0, col);
        }
        4 => {
            // Quarter rest: classic engraved lightning squiggle.
            let pts = vec![
                pos2(x - 2.0, mid_y - 11.0),
                pos2(x + 3.2, mid_y - 5.0),
                pos2(x - 2.5, mid_y + 0.5),
                pos2(x + 2.8, mid_y + 6.5),
                pos2(x - 2.0, mid_y + 9.5),
                pos2(x + 0.5, mid_y + 12.5),
            ];
            p.add(Shape::line(pts, Stroke::new(2.2, col)));
        }
        8 => {
            // Eighth rest: diagonal stem + single round flag.
            p.circle_filled(pos2(x - 2.5, mid_y - 3.0), 2.3, col);
            p.line_segment([pos2(x - 1.5, mid_y - 2.0), pos2(x + 3.2, mid_y - 4.5)], Stroke::new(1.5, col));
            p.line_segment([pos2(x + 3.2, mid_y - 4.5), pos2(x - 1.5, mid_y + 9.5)], Stroke::new(1.5, col));
        }
        _ => {
            // Sixteenth / 32nd rest: diagonal stem + two flags.
            for dy in [-5.0, 0.5] {
                p.circle_filled(pos2(x - 2.8, mid_y + dy), 2.0, col);
                p.line_segment([pos2(x - 1.8, mid_y + dy + 0.8), pos2(x + 3.0, mid_y + dy - 1.5)], Stroke::new(1.4, col));
            }
            p.line_segment([pos2(x + 3.0, mid_y - 6.5), pos2(x - 2.0, mid_y + 10.5)], Stroke::new(1.5, col));
        }
    }
    if dur.dotted {
        p.circle_filled(pos2(x + 8.0, mid_y - 3.5), 1.6, col);
    }
}

/// Fill gaps in a measure (or an entire empty measure) with standard engraved rests, using `BarSpan`.
pub(super) fn draw_measure_rests(p: &Painter, notes: &[EngravedNote], bar: &BarSpan, layout: &BarLayout, mid_y: f32, col: Color32) {
    let bar_start = bar.start_tick;
    let bar_end = bar_start + bar.len_ticks;
    let in_bar: Vec<&EngravedNote> = notes.iter().filter(|n| n.start >= bar_start && n.start < bar_end).collect();
    if in_bar.is_empty() {
        let cx = (bar.x_content + bar.x_end) * 0.5;
        draw_rest(p, NoteDur { base: 1, dotted: false, triplet: false }, cx, mid_y, col);
        return;
    }
    let mut cursor = bar_start;
    for n in &in_bar {
        if n.start > cursor {
            fill_rest_span(p, cursor, n.start - cursor, layout, mid_y, col);
        }
        cursor = cursor.max((n.start + n.len).min(bar_end));
    }
    if bar_end > cursor {
        fill_rest_span(p, cursor, bar_end - cursor, layout, mid_y, col);
    }
}

fn fill_rest_span(p: &Painter, mut at: i64, mut rem: i64, layout: &BarLayout, mid_y: f32, col: Color32) {
    let min_rest = TICKS_PER_QUARTER / 4;
    let table: [(i64, u8); 4] = [(TICKS_PER_QUARTER * 2, 2), (TICKS_PER_QUARTER, 4), (TICKS_PER_QUARTER / 2, 8), (TICKS_PER_QUARTER / 4, 16)];
    let mut guard = 0;
    while rem >= min_rest && guard < 16 {
        let Some(&(t, base)) = table.iter().find(|&&(t, _)| rem >= t) else { break };
        let x = layout.x_of_tick(at) + (t as f32 * 0.35) * layout.px_per_tick;
        draw_rest(p, NoteDur { base, dotted: false, triplet: false }, x, mid_y, col);
        at += t;
        rem -= t;
        guard += 1;
    }
}

/// Draw all notes in `notes` with `LASSUS.TTF` note glyphs for single notes, shared stems for chords,
/// automatic beat-grouped beaming for 8th/16th/32nd notes, ledger lines, accidentals, and markings.
pub(super) fn draw_notes_and_beams(
    p: &Painter,
    notes: &[EngravedNote],
    style: StaffStyle,
    ref_y: f32,
    markings: &std::collections::HashMap<usize, (&'static str, &'static str)>,
) {
    // 1. Draw ledger lines, accidentals, and per-note markings for every note.
    for n in notes {
        let col = if n.selected { SELECT_GREEN } else { INK };
        for l in style.ledgers(n.step) {
            let ly = style.y_of(ref_y, l);
            p.line_segment([pos2(n.x - 8.5, ly), pos2(n.x + 8.5, ly)], Stroke::new(1.1, col));
        }
        if let Some(acc) = n.accidental {
            draw_accidental(p, acc, n.x - 13.5, n.y, col);
        }
        if let Some(&(dyn_mark, art_mark)) = markings.get(&n.index) {
            if !dyn_mark.is_empty() {
                let dy = style.barline_span(ref_y).1 + 14.0;
                p.text(pos2(n.x, dy), Align2::CENTER_CENTER, dyn_mark, bold(11.0), col);
            }
            if !art_mark.is_empty() {
                let ay = if n.stem_up { n.y + 11.0 } else { n.y - 11.0 };
                p.text(pos2(n.x, ay), Align2::CENTER_CENTER, art_mark, bold(12.0), col);
            }
        }
    }

    // 2. Group simultaneous chords and consecutive beat-grouped beamable notes.
    let mut i = 0;
    while i < notes.len() {
        let n = notes[i];
        let staff_half = style == StaffStyle::Grand && n.step >= 0;

        // Check for a chord (2+ notes at the exact same tick on the same staff half).
        let mut chord_end = i + 1;
        while chord_end < notes.len()
            && notes[chord_end].start == n.start
            && ((style == StaffStyle::Grand && notes[chord_end].step >= 0) == staff_half)
        {
            chord_end += 1;
        }
        if chord_end - i >= 2 {
            draw_chord(p, &notes[i..chord_end]);
            i = chord_end;
            continue;
        }

        // Check for a beamable run of single notes within the same beat.
        if n.dur.beams() > 0 {
            let beat = n.start / TICKS_PER_QUARTER;
            let mut j = i + 1;
            while j < notes.len() {
                let nxt = notes[j];
                let same_half = (style == StaffStyle::Grand && nxt.step >= 0) == staff_half;
                let same_beat = nxt.start / TICKS_PER_QUARTER == beat;
                let close_enough = (nxt.x - notes[j - 1].x) < 110.0;
                let is_chord_next = j + 1 < notes.len() && notes[j + 1].start == nxt.start;
                if nxt.dur.beams() > 0 && same_beat && same_half && close_enough && nxt.start > notes[j - 1].start && !is_chord_next {
                    j += 1;
                } else {
                    break;
                }
            }
            if j - i >= 2 {
                for &bn in &notes[i..j] {
                    draw_notehead(p, pos2(bn.x, bn.y), bn.dur, if bn.selected { SELECT_GREEN } else { INK });
                }
                draw_beamed_group(p, &notes[i..j]);
                i = j;
                continue;
            }
        }

        // Single standalone note: use `LASSUS.TTF` music glyph directly when available!
        let col = if n.selected { SELECT_GREEN } else { INK };
        if !draw_lassus_single_note(p, n, col) {
            draw_notehead(p, pos2(n.x, n.y), n.dur, col);
            if n.dur.has_stem() {
                draw_single_stem(p, n);
            }
        }
        i += 1;
    }
}

/// Draw a chord (2+ notes at the same tick on the same staff half) sharing one clean vertical stem.
fn draw_chord(p: &Painter, chord: &[EngravedNote]) {
    for &n in chord {
        draw_notehead(p, pos2(n.x, n.y), n.dur, if n.selected { SELECT_GREEN } else { INK });
    }
    if !chord.iter().any(|n| n.dur.has_stem()) {
        return;
    }
    let up = chord.iter().filter(|n| n.stem_up).count() * 2 >= chord.len();
    let top_y = chord.iter().map(|n| n.y).fold(f32::INFINITY, f32::min);
    let bot_y = chord.iter().map(|n| n.y).fold(f32::NEG_INFINITY, f32::max);
    let sx = chord[0].x + if up { 4.8 } else { -4.8 };
    let col = if chord.iter().all(|n| n.selected) { SELECT_GREEN } else { INK };
    let (sy0, sy1) = if up { (bot_y - 1.0, top_y - 28.0) } else { (top_y + 1.0, bot_y + 28.0) };
    p.line_segment([pos2(sx, sy0), pos2(sx, sy1)], Stroke::new(1.35, col));
    let flags = chord.iter().map(|n| n.dur.beams()).max().unwrap_or(0);
    for f in 0..flags {
        let fy = sy1 + if up { f as f32 * 5.5 } else { -(f as f32) * 5.5 };
        let dir = if up { 1.0 } else { -1.0 };
        let pts = vec![pos2(sx, fy), pos2(sx + 6.5, fy + dir * 5.0), pos2(sx + 8.0, fy + dir * 11.5), pos2(sx + 5.0, fy + dir * 15.0)];
        p.add(Shape::line(pts, Stroke::new(1.9, col)));
    }
}

fn draw_single_stem(p: &Painter, n: EngravedNote) {
    let col = if n.selected { SELECT_GREEN } else { INK };
    let stem_len = 28.0;
    let (sx, sy0, sy1) = if n.stem_up { (n.x + 4.8, n.y - 1.0, n.y - stem_len) } else { (n.x - 4.8, n.y + 1.0, n.y + stem_len) };
    p.line_segment([pos2(sx, sy0), pos2(sx, sy1)], Stroke::new(1.3, col));
    let flags = n.dur.beams();
    for f in 0..flags {
        let fy = sy1 + if n.stem_up { f as f32 * 5.5 } else { -(f as f32) * 5.5 };
        let dir = if n.stem_up { 1.0 } else { -1.0 };
        let pts = vec![pos2(sx, fy), pos2(sx + 6.5, fy + dir * 5.0), pos2(sx + 8.0, fy + dir * 11.5), pos2(sx + 5.0, fy + dir * 15.0)];
        p.add(Shape::line(pts, Stroke::new(1.9, col)));
    }
}

fn draw_beamed_group(p: &Painter, group: &[EngravedNote]) {
    let avg_up = group.iter().filter(|n| n.stem_up).count() * 2 >= group.len();
    let stem_dx = if avg_up { 4.8 } else { -4.8 };
    let stem_len = 29.0;
    let beam_y = if avg_up {
        group.iter().map(|n| n.y - stem_len).fold(f32::INFINITY, f32::min)
    } else {
        group.iter().map(|n| n.y + stem_len).fold(f32::NEG_INFINITY, f32::max)
    };
    let all_sel = group.iter().all(|n| n.selected);
    let beam_col = if all_sel { SELECT_GREEN } else { INK };
    // Stems up/down to the shared beam line.
    for n in group {
        let col = if n.selected { SELECT_GREEN } else { INK };
        let sx = n.x + stem_dx;
        let sy0 = if avg_up { n.y - 1.0 } else { n.y + 1.0 };
        p.line_segment([pos2(sx, sy0), pos2(sx, beam_y)], Stroke::new(1.3, col));
    }
    let first_x = group[0].x + stem_dx;
    let last_x = group[group.len() - 1].x + stem_dx;
    let dir = if avg_up { 1.0 } else { -1.0 };
    // Primary beam (8th).
    p.rect_filled(
        Rect::from_min_max(pos2(first_x - 0.5, beam_y.min(beam_y + dir * 4.0)), pos2(last_x + 0.5, beam_y.max(beam_y + dir * 4.0))),
        0.0,
        beam_col,
    );
    // Secondary (16th) and tertiary (32nd) beams.
    for level in 2u8..=3u8 {
        let off = dir * f32::from(level - 1) * 5.8;
        let by0 = beam_y + off;
        let by1 = by0 + dir * 3.4;
        let mut k = 0;
        while k < group.len() {
            if group[k].dur.beams() >= level {
                let mut m = k + 1;
                while m < group.len() && group[m].dur.beams() >= level {
                    m += 1;
                }
                let x0 = group[k].x + stem_dx;
                let x1 = if m - k >= 2 {
                    group[m - 1].x + stem_dx
                } else if k + 1 < group.len() {
                    x0 + 9.0
                } else {
                    x0 - 9.0
                };
                p.rect_filled(Rect::from_min_max(pos2(x0.min(x1), by0.min(by1)), pos2(x0.max(x1), by0.max(by1))), 0.0, beam_col);
                k = m;
            } else {
                k += 1;
            }
        }
    }
}

/// Draw a small bar number above the staff.
pub(super) fn draw_bar_number(p: &Painter, x: f32, top_y: f32, bar: i64) {
    p.text(pos2(x, top_y - 14.0), Align2::CENTER_BOTTOM, bar.to_string(), regular(11.0), Color32::from_rgb(35, 35, 40));
}
