//! Phrase-aware MIDI Conductor engine.
//!
//! Translates an AIEP [`ConductorDirective`] (typically produced by the embedded
//! `micro-ai` conductor model) into natural live-performance expression:
//! - Phrase boundary detection & melodic apex tracking
//! - Organic rubato (gentle push toward phrase climax, ritardando at cadences)
//! - Pocket push/pull and chord rolling/arpeggiation
//! - Phrase-arch velocity shaping, metric beat gravity, and melody voice-leading
//! - Singing legato / crisp staccato articulation and inter-phrase breaths
//! - Optional conductor tempo-map breathing points

use serde::{Deserialize, Serialize};

use crate::{Note, PPQ, XorShift};

/// Default seed for deterministic human micro-variation.
pub const DEFAULT_CONDUCTOR_SEED: u64 = 0xC0AD_0C70_50AD_0001;

fn default_style() -> String {
    "romantic_rubato".to_string()
}

fn default_legato() -> f32 {
    0.96
}

/// AIEP Conductor directive JSON schema — matches the output of the trained `micro-ai` model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConductorDirective {
    #[serde(default = "default_style")]
    pub style: String,
    #[serde(default)]
    pub rubato: f32,
    #[serde(default)]
    pub tempo_drift: f32,
    #[serde(default)]
    pub phrase_arch: f32,
    #[serde(default)]
    pub push_ms: i32,
    #[serde(default)]
    pub chord_roll_ms: i32,
    #[serde(default)]
    pub accent: f32,
    #[serde(default = "default_legato")]
    pub legato: f32,
    #[serde(default)]
    pub breath_ms: i32,
    #[serde(default)]
    pub jitter_ms: i32,
    #[serde(default)]
    pub rit_end: f32,
}

impl Default for ConductorDirective {
    fn default() -> Self {
        Self {
            style: default_style(),
            rubato: 0.45,
            tempo_drift: 0.05,
            phrase_arch: 0.60,
            push_ms: 4,
            chord_roll_ms: 14,
            accent: 0.50,
            legato: 0.98,
            breath_ms: 30,
            jitter_ms: 6,
            rit_end: 0.10,
        }
    }
}

impl ConductorDirective {
    /// Sanitize all fields into musically safe bounds.
    pub fn clamped(self) -> Self {
        Self {
            style: if self.style.trim().is_empty() { default_style() } else { self.style },
            rubato: finite_clamp(self.rubato, 0.0, 1.0, 0.4),
            tempo_drift: finite_clamp(self.tempo_drift, 0.0, 0.15, 0.04),
            phrase_arch: finite_clamp(self.phrase_arch, 0.0, 1.0, 0.5),
            push_ms: self.push_ms.clamp(-25, 25),
            chord_roll_ms: self.chord_roll_ms.clamp(0, 45),
            accent: finite_clamp(self.accent, 0.0, 1.0, 0.5),
            legato: finite_clamp(self.legato, 0.45, 1.15, 0.96),
            breath_ms: self.breath_ms.clamp(0, 90),
            jitter_ms: self.jitter_ms.clamp(0, 18),
            rit_end: finite_clamp(self.rit_end, 0.0, 0.30, 0.08),
        }
    }
}

/// Execution options for [`conduct_notes`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConductOptions {
    /// Overall scaling of expressive deviations (`0.0..=1.5`, default `1.0`).
    pub intensity: f32,
    pub apply_timing: bool,
    pub apply_velocity: bool,
    pub apply_articulation: bool,
    pub apply_tempo_map: bool,
    pub bpm: f64,
    pub beats_per_bar: u32,
    pub seed: u64,
}

impl Default for ConductOptions {
    fn default() -> Self {
        Self {
            intensity: 1.0,
            apply_timing: true,
            apply_velocity: true,
            apply_articulation: true,
            apply_tempo_map: false,
            bpm: 120.0,
            beats_per_bar: 4,
            seed: DEFAULT_CONDUCTOR_SEED,
        }
    }
}

/// Quantitative AIEP inspection report returned by [`conduct_notes`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConductReport {
    pub style: String,
    pub notes_conducted: usize,
    pub phrases_detected: usize,
    pub chords_rolled: usize,
    pub mean_timing_shift_ms: f32,
    pub max_timing_shift_ms: f32,
    pub velocity_min: u8,
    pub velocity_max: u8,
    /// Suggested `(clip_relative_tick, target_bpm)` points for session tempo-map breathing.
    pub tempo_points: Vec<(i64, f64)>,
}

#[derive(Debug, Clone, Copy)]
struct Phrase {
    start_tick: i64,
    end_tick: i64,
    apex_tick: i64,
}

fn finite_clamp(v: f32, lo: f32, hi: f32, fallback: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { fallback }
}

fn ticks_per_ms(bpm: f64) -> f64 {
    let safe_bpm = if bpm.is_finite() { bpm.clamp(20.0, 300.0) } else { 120.0 };
    safe_bpm * (PPQ as f64) / 60_000.0
}

fn detect_phrases(notes: &[Note], order: &[usize], bar_ticks: i64) -> (Vec<Phrase>, Vec<usize>) {
    let mut phrases = Vec::new();
    let mut note_phrase = vec![0usize; notes.len()];
    if order.is_empty() {
        return (phrases, note_phrase);
    }

    let gap_threshold = (PPQ as i64 * 3) / 4; // 0.75 beat rest starts a new phrase
    let max_phrase_span = bar_ticks.saturating_mul(4).max(PPQ as i64 * 8);

    let first_start = notes[order[0]].start;
    let mut p_start = first_start;
    let mut p_end = first_start.saturating_add(notes[order[0]].length);
    let mut p_indices: Vec<usize> = vec![order[0]];

    for &idx in &order[1..] {
        let n = notes[idx];
        let gap = n.start.saturating_sub(p_end);
        let span = n.start.saturating_sub(p_start);
        if gap >= gap_threshold || span >= max_phrase_span {
            let pid = phrases.len();
            phrases.push(finalize_phrase(notes, &p_indices, p_start, p_end));
            for &pi in &p_indices {
                note_phrase[pi] = pid;
            }
            p_indices.clear();
            p_start = n.start;
            p_end = n.start.saturating_add(n.length);
        } else {
            p_end = p_end.max(n.start.saturating_add(n.length));
        }
        p_indices.push(idx);
    }

    if !p_indices.is_empty() {
        let pid = phrases.len();
        phrases.push(finalize_phrase(notes, &p_indices, p_start, p_end));
        for &pi in &p_indices {
            note_phrase[pi] = pid;
        }
    }

    (phrases, note_phrase)
}

fn finalize_phrase(notes: &[Note], indices: &[usize], start_tick: i64, end_tick: i64) -> Phrase {
    let span = end_tick.saturating_sub(start_tick).max(1);
    let lo_t = start_tick.saturating_add(span / 5);
    let hi_t = start_tick.saturating_add((span * 17) / 20);
    let mut best_pitch = 0u8;
    let mut apex_tick = start_tick.saturating_add((span * 11) / 20);
    let mut found = false;
    for &idx in indices {
        let n = notes[idx];
        if n.start >= lo_t && n.start <= hi_t && (!found || n.pitch > best_pitch) {
            best_pitch = n.pitch;
            apex_tick = n.start;
            found = true;
        }
    }
    Phrase { start_tick, end_tick: end_tick.max(start_tick + 1), apex_tick }
}

/// Group notes whose starts are within 25 ticks into chords sorted low-to-high by pitch.
/// Returns `(chord_rank, chord_size)` per note index, plus count of multi-note chords.
fn analyze_chords(notes: &[Note], order: &[usize]) -> (Vec<(usize, usize)>, usize) {
    let mut info = vec![(0usize, 1usize); notes.len()];
    let mut multi_chords = 0usize;
    let mut i = 0;
    while i < order.len() {
        let base_t = notes[order[i]].start;
        let mut j = i + 1;
        while j < order.len() && notes[order[j]].start.saturating_sub(base_t) <= 25 {
            j += 1;
        }
        let size = j - i;
        if size > 1 {
            multi_chords += 1;
            let mut group: Vec<usize> = order[i..j].to_vec();
            group.sort_by_key(|&idx| notes[idx].pitch);
            for (rank, &idx) in group.iter().enumerate() {
                info[idx] = (rank, size);
            }
        }
        i = j;
    }
    (info, multi_chords)
}

/// Compute metric beat weight in `[-0.6, +1.0]` for a tick position.
fn metric_weight(tick: i64, beats_per_bar: u32) -> f32 {
    let ppq = PPQ as i64;
    let bpb = beats_per_bar.max(1) as i64;
    let bar_ticks = ppq * bpb;
    let in_bar = tick.rem_euclid(bar_ticks);
    let beat_idx = in_bar / ppq;
    let beat_rem = in_bar % ppq;
    let on_beat = beat_rem <= 60 || (ppq - beat_rem) <= 60;
    if !on_beat {
        let eighth_rem = (in_bar % (ppq / 2)).min((ppq / 2) - (in_bar % (ppq / 2)));
        return if eighth_rem <= 50 { -0.25 } else { -0.55 };
    }
    if beat_idx == 0 {
        1.0
    } else if bpb >= 4 && beat_idx == bpb / 2 {
        0.35
    } else if bpb == 3 && beat_idx == 1 {
        -0.15
    } else {
        -0.20
    }
}

/// Smooth phrase arch in `[-0.4, +1.0]`, peaking at `phrase.apex_tick`.
fn phrase_arch_value(tick: i64, phrase: Phrase) -> f32 {
    let span = (phrase.end_tick - phrase.start_tick).max(1) as f64;
    let apex_u = ((phrase.apex_tick - phrase.start_tick) as f64 / span).clamp(0.2, 0.85);
    let u = ((tick - phrase.start_tick) as f64 / span).clamp(0.0, 1.0);
    let shape = if u <= apex_u {
        let t = u / apex_u;
        (t * std::f64::consts::FRAC_PI_2).sin()
    } else {
        let t = (u - apex_u) / (1.0 - apex_u).max(1e-4);
        ((1.0 - t) * std::f64::consts::FRAC_PI_2).sin()
    };
    (shape as f32) * 1.35 - 0.35
}

/// Smooth phrase rubato timing offset in ms: slight push toward apex, gentle pull-back toward end.
fn phrase_rubato_ms(tick: i64, phrase: Phrase, rubato: f32) -> f64 {
    let span = (phrase.end_tick - phrase.start_tick).max(1) as f64;
    let u = ((tick - phrase.start_tick) as f64 / span).clamp(0.0, 1.0);
    // Negative (push ahead) around u=0.25..0.55, positive (pull back / ritardando) at phrase end
    let curve = -(u * std::f64::consts::TAU).sin() * 0.45 + u * u * 0.65;
    curve * (rubato as f64) * 38.0
}

fn build_tempo_points(
    phrases: &[Phrase],
    directive: &ConductorDirective,
    opts: &ConductOptions,
    clip_end_tick: i64,
    bar_ticks: i64,
) -> Vec<(i64, f64)> {
    let intensity = finite_clamp(opts.intensity, 0.0, 1.5, 1.0) as f64;
    let base_bpm = if opts.bpm.is_finite() { opts.bpm.clamp(20.0, 300.0) } else { 120.0 };
    if clip_end_tick <= 0 || intensity <= 0.001 {
        return Vec::new();
    }

    let step = (bar_ticks / 2).max(PPQ as i64);
    let mut points = Vec::new();
    let mut tick = 0i64;
    while tick <= clip_end_tick {
        let u_total = (tick as f64 / clip_end_tick.max(1) as f64).clamp(0.0, 1.0);
        // Organic bar-to-bar breathing wave
        let breath = (u_total * std::f64::consts::TAU * 1.5).sin() * (directive.tempo_drift as f64);

        // Phrase-internal rubato push/pull
        let mut rubato_mod = 0.0f64;
        if let Some(p) = phrases.iter().find(|p| tick >= p.start_tick && tick <= p.end_tick) {
            let span = (p.end_tick - p.start_tick).max(1) as f64;
            let u = ((tick - p.start_tick) as f64 / span).clamp(0.0, 1.0);
            rubato_mod = ((u * std::f64::consts::PI).sin() * 0.04 - u * u * 0.05) * (directive.rubato as f64);
        }

        // Final cadence ritardando over last 25% of clip
        let rit = if u_total > 0.75 {
            let r = (u_total - 0.75) / 0.25;
            -(r * r) * (directive.rit_end as f64)
        } else {
            0.0
        };

        let factor = (1.0 + (breath + rubato_mod + rit) * intensity).clamp(0.55, 1.35);
        let bpm = (base_bpm * factor * 10.0).round() / 10.0;
        points.push((tick, bpm.clamp(20.0, 300.0)));
        tick = tick.saturating_add(step);
    }
    points
}

/// Apply a [`ConductorDirective`] to `notes` in place, returning quantitative AIEP metrics.
pub fn conduct_notes(
    notes: &mut [Note],
    directive: &ConductorDirective,
    opts: &ConductOptions,
) -> ConductReport {
    let dir = directive.clone().clamped();
    let intensity = finite_clamp(opts.intensity, 0.0, 1.5, 1.0);
    if notes.is_empty() || intensity <= 0.001 {
        return ConductReport {
            style: dir.style,
            notes_conducted: 0,
            phrases_detected: 0,
            chords_rolled: 0,
            mean_timing_shift_ms: 0.0,
            max_timing_shift_ms: 0.0,
            velocity_min: 0,
            velocity_max: 0,
            tempo_points: Vec::new(),
        };
    }

    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_by_key(|&i| (notes[i].start, notes[i].pitch));

    let bar_ticks = (PPQ as i64).saturating_mul(opts.beats_per_bar.max(1) as i64);
    let (phrases, note_phrase) = detect_phrases(notes, &order, bar_ticks);
    let (chord_info, chords_rolled) = analyze_chords(notes, &order);
    let clip_end_tick = notes.iter().map(|n| n.start.saturating_add(n.length)).max().unwrap_or(1).max(1);
    let tpms = ticks_per_ms(opts.bpm);

    let mut rng = XorShift::new(opts.seed);
    let mut smooth_jitter_ms = 0.0f64;
    let mut smooth_vel_jitter = 0.0f32;
    let mut sum_abs_shift_ms = 0.0f64;
    let mut max_abs_shift_ms = 0.0f64;
    let mut vel_min = 127u8;
    let mut vel_max = 1u8;

    for (pos, &idx) in order.iter().enumerate() {
        let orig = notes[idx];
        let phrase = phrases[note_phrase[idx]];
        let (chord_rank, chord_size) = chord_info[idx];

        // Correlated AR(1) micro-humanization (smooth, natural drift instead of white noise)
        let raw_t = rng.next_signed() * (dir.jitter_ms as f64);
        smooth_jitter_ms = smooth_jitter_ms * 0.55 + raw_t * 0.45;
        let raw_v = rng.next_signed() as f32 * 5.0;
        smooth_vel_jitter = smooth_vel_jitter * 0.50 + raw_v * 0.50;

        // 1. Timing: pocket push + phrase rubato + final ritardando + chord roll + human micro-drift
        if opts.apply_timing {
            let u_total = (orig.start as f64 / clip_end_tick as f64).clamp(0.0, 1.0);
            let rit_ms = if u_total > 0.75 {
                let r = (u_total - 0.75) / 0.25;
                r * r * (dir.rit_end as f64) * 140.0
            } else {
                0.0
            };
            let roll_ms = if chord_size > 1 && dir.chord_roll_ms > 0 {
                let frac = chord_rank as f64 / (chord_size - 1) as f64;
                (frac - 0.35) * (dir.chord_roll_ms as f64)
            } else {
                0.0
            };
            let rubato_ms = phrase_rubato_ms(orig.start, phrase, dir.rubato);
            let total_ms = (dir.push_ms as f64 + rubato_ms + rit_ms + roll_ms + smooth_jitter_ms) * (intensity as f64);
            let delta_ticks = (total_ms * tpms).round() as i64;
            notes[idx].start = orig.start.saturating_add(delta_ticks).max(0);

            let abs_ms = total_ms.abs();
            sum_abs_shift_ms += abs_ms;
            if abs_ms > max_abs_shift_ms {
                max_abs_shift_ms = abs_ms;
            }
        }

        // 2. Dynamics: phrase arch + metric accent + chord voice-leading + subtle velocity nuance
        if opts.apply_velocity {
            let arch = phrase_arch_value(orig.start, phrase) * dir.phrase_arch * 20.0;
            let metric = metric_weight(orig.start, opts.beats_per_bar) * dir.accent * 14.0;
            let voice_lead = if chord_size > 1 {
                if chord_rank + 1 == chord_size {
                    6.0 * dir.accent
                } else if chord_rank == 0 {
                    1.5 * dir.accent
                } else {
                    -4.5 * dir.accent
                }
            } else {
                0.0
            };
            let delta_v = (arch + metric + voice_lead + smooth_vel_jitter) * intensity;
            let next_v = (orig.velocity as f32 + delta_v).round().clamp(1.0, 127.0) as u8;
            notes[idx].velocity = next_v;
        }

        vel_min = vel_min.min(notes[idx].velocity);
        vel_max = vel_max.max(notes[idx].velocity);

        // 3. Articulation: legato scaling + inter-phrase breath gap
        if opts.apply_articulation {
            let blended_legato = 1.0 + (dir.legato - 1.0) * intensity;
            let mut new_len = ((orig.length as f64) * (blended_legato as f64)).round() as i64;

            let is_phrase_end = pos + 1 == order.len()
                || note_phrase[order[pos + 1]] != note_phrase[idx];
            if is_phrase_end && dir.breath_ms > 0 {
                let breath_ticks = ((dir.breath_ms as f64) * (intensity as f64) * tpms).round() as i64;
                new_len = new_len.saturating_sub(breath_ticks);
            }
            notes[idx].length = new_len.max(30);
        }
    }

    let tempo_points = if opts.apply_tempo_map {
        build_tempo_points(&phrases, &dir, opts, clip_end_tick, bar_ticks)
    } else {
        Vec::new()
    };

    ConductReport {
        style: dir.style,
        notes_conducted: notes.len(),
        phrases_detected: phrases.len(),
        chords_rolled,
        mean_timing_shift_ms: (sum_abs_shift_ms / notes.len() as f64) as f32,
        max_timing_shift_ms: max_abs_shift_ms as f32,
        velocity_min: vel_min,
        velocity_max: vel_max,
        tempo_points,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(pitch: u8, start: i64, len: i64, vel: u8) -> Note {
        Note { pitch, start, length: len, velocity: vel, release_velocity: 0, channel: 0 }
    }

    #[test]
    fn romantic_rubato_shapes_timing_velocity_and_chords() {
        let mut notes = vec![
            mk(60, 0, 960, 80),
            mk(64, 0, 960, 80),
            mk(67, 0, 960, 80),
            mk(69, 960, 960, 80),
            mk(72, 1920, 960, 80),
            mk(67, 2880, 960, 80),
        ];
        let dir = ConductorDirective {
            style: "romantic_rubato".into(),
            rubato: 0.65,
            tempo_drift: 0.08,
            phrase_arch: 0.75,
            push_ms: 4,
            chord_roll_ms: 20,
            accent: 0.5,
            legato: 1.05,
            breath_ms: 40,
            jitter_ms: 6,
            rit_end: 0.16,
        };
        let opts = ConductOptions { apply_tempo_map: true, bpm: 90.0, ..Default::default() };
        let report = conduct_notes(&mut notes, &dir, &opts);

        assert_eq!(report.notes_conducted, 6);
        assert_eq!(report.phrases_detected, 1);
        assert_eq!(report.chords_rolled, 1);
        assert!(report.mean_timing_shift_ms > 0.5);
        assert!(notes[2].start > notes[0].start, "chord should roll low-to-high");
        assert!(notes[2].velocity > notes[1].velocity, "melody top note should voice-lead above inner harmony");
        assert!(!report.tempo_points.is_empty(), "tempo map points should be generated when enabled");
    }

    #[test]
    fn zero_intensity_is_noop() {
        let orig = vec![mk(60, 0, 480, 90), mk(64, 480, 480, 90)];
        let mut notes = orig.clone();
        let report = conduct_notes(
            &mut notes,
            &ConductorDirective::default(),
            &ConductOptions { intensity: 0.0, ..Default::default() },
        );
        assert_eq!(notes, orig);
        assert_eq!(report.notes_conducted, 0);
    }
}
