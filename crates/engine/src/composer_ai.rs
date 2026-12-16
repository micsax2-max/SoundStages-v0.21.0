//! Embedded Wuerfel Dual-AI Composer bridge for SoundStages.
//!
//! Combines Wuerfel's:
//! 1. **Command AI (`wuerfel_10m_q8.mai`)** — compiles natural-language prompts into Wuerfel AIEP commands
//!    (style, key, mode, meter, bars, modulations, variations, canons/fugues).
//! 2. **Combinatorial & Proportional Harmony Solver (`wuerfel-engine`)** — 14 style DNA libraries
//!    (`Maestro`, `Fusion`, `Bach`, `Beethoven`, `Chopin`, `Mendelssohn`, `Debussy`, `Tchaikovsky`,
//!    `Puccini`, `Classical`, `Romantic`, `Baroque`, `Jazz`, `Ambient`) with Golden Ratio tension arcs,
//!    voiced accompaniment chords, and bass lines.
//! 3. **Piano Melody AI (`wuerfel_piano_10m_q8.mai`)** — 10M neural melody generator trained on
//!    2,730 Piano-e-Competition performances, generating singing stepwise melodies locked to the
//!    active chord progression and accompaniment register.

use std::path::PathBuf;
use std::sync::OnceLock;

use aiep_core::AiEngine;
use serde::{Deserialize, Serialize};
use soundcraft_midi::{Note, PPQ};
use wuerfel_aiep::{
    PianoGenOptions, WuerfelAiCompiler, WuerfelAiepEngine, WuerfelCommand, WuerfelPianoGenerator,
    apply_dynamic_phrasing,
};
use wuerfel_engine::{PPQN, SolvedBar, VoiceRole};

static COMMAND_AI: OnceLock<Option<WuerfelAiCompiler>> = OnceLock::new();
static PIANO_AI: OnceLock<Option<WuerfelPianoGenerator>> = OnceLock::new();

fn candidate_model_paths(filename: &str, env_var: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(p) = std::env::var(env_var) {
        out.push(PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        out.push(dir.join(filename));
        out.push(dir.join("models").join(filename));
        out.push(dir.join("../Resources").join(filename));
        out.push(dir.join("../Resources/models").join(filename));
        out.push(dir.join("../Resources/assets/models").join(filename));
        out.push(dir.join("assets/models").join(filename));
    }
    out.push(PathBuf::from("assets/models").join(filename));
    out.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/models").join(filename));
    out.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../wuerfel/models").join(filename));
    out
}

fn command_ai() -> Option<&'static WuerfelAiCompiler> {
    COMMAND_AI
        .get_or_init(|| {
            for p in candidate_model_paths("wuerfel_10m_q8.mai", "WUERFEL_MODEL") {
                if p.exists()
                    && let Ok(c) = WuerfelAiCompiler::load_from_path(&p)
                {
                    return Some(c);
                }
            }
            None
        })
        .as_ref()
}

fn piano_ai() -> Option<&'static WuerfelPianoGenerator> {
    PIANO_AI
        .get_or_init(|| {
            for p in candidate_model_paths("wuerfel_piano_10m_q8.mai", "WUERFEL_PIANO_MODEL") {
                if p.exists()
                    && let Ok(g) = WuerfelPianoGenerator::load_from_path(&p)
                {
                    return Some(g);
                }
            }
            None
        })
        .as_ref()
}

/// Which voices to sketch onto the SoundStages Piano Roll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ComposeParts {
    /// Melody + Harmony/Chords + Bass.
    #[default]
    Full,
    /// Melody + Harmony/Chords (without bass).
    MelodyAndChords,
    /// Singing Melody only (locked to the generated chord progression).
    MelodyOnly,
    /// Harmony/Chords + Bass (chord bed to write your own melody over).
    ChordsAndBass,
    /// Harmony/Chords (accompaniment voice only).
    ChordsOnly,
    /// Bass line only.
    BassOnly,
}

impl ComposeParts {
    pub fn includes_melody(self) -> bool {
        matches!(self, Self::Full | Self::MelodyAndChords | Self::MelodyOnly)
    }
    pub fn includes_chords(self) -> bool {
        matches!(self, Self::Full | Self::MelodyAndChords | Self::ChordsAndBass | Self::ChordsOnly)
    }
    pub fn includes_bass(self) -> bool {
        matches!(self, Self::Full | Self::ChordsAndBass | Self::BassOnly)
    }
}

/// Request parameters for composing a melody / harmony sketch via Wuerfel.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ComposeRequest {
    /// Optional natural-language prompt (e.g. "8-bar Chopin nocturne in E minor 6/8 at 72 bpm").
    /// When empty, explicit `style`/`key`/`mode`/`bars`/`time_sig` controls are used.
    pub prompt: String,
    pub style: String,
    pub key: String,
    pub mode: String,
    pub bars: usize,
    pub time_sig: String,
    pub bpm: Option<u16>,
    pub parts: ComposeParts,
    /// Use the 10M Piano-e-Competition Melody AI (`wuerfel_piano_10m_q8.mai`) for the melody voice.
    pub use_neural_melody: bool,
    /// Ornament density for neural melody (`0.0` = pure legato, `0.45` = balanced, `1.0` = virtuoso).
    pub ornament_density: f32,
    /// Apply Golden Ratio crescendo/diminuendo & 4-bar phrase swells.
    pub dynamic_phrasing: bool,
    /// Deterministic seed (increment to roll a fresh musical idea).
    pub seed: u64,
}

impl Default for ComposeRequest {
    fn default() -> Self {
        Self {
            prompt: String::new(),
            style: "maestro".to_string(),
            key: "C".to_string(),
            mode: "major".to_string(),
            bars: 8,
            time_sig: "4/4".to_string(),
            bpm: None,
            parts: ComposeParts::Full,
            use_neural_melody: true,
            ornament_density: 0.40,
            dynamic_phrasing: true,
            seed: 1787,
        }
    }
}

/// Output of [`compose_sketch`], ready to insert into a SoundStages MIDI clip.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposeResult {
    pub notes: Vec<Note>,
    pub total_ticks: i64,
    pub bars: usize,
    pub bpm: u16,
    pub style: String,
    pub key_label: String,
    pub chords: Vec<String>,
    pub command_ai_used: bool,
    pub melody_ai_used: bool,
    pub melody_notes: usize,
    pub chord_notes: usize,
    pub bass_notes: usize,
}

/// Returns `(command_ai_available, piano_melody_ai_available)`.
pub fn models_available() -> (bool, bool) {
    (command_ai().is_some(), piano_ai().is_some())
}

fn build_explicit_engine(req: &ComposeRequest) -> Result<WuerfelAiepEngine, String> {
    let mut eng = WuerfelAiepEngine::new();
    eng.exec_command(WuerfelCommand::Compose {
        style: Some(req.style.clone()),
        key: Some(req.key.clone()),
        mode: Some(req.mode.clone()),
        time_sig: Some(req.time_sig.clone()),
        bpm: req.bpm,
        bars: Some(req.bars.clamp(2, 32)),
        curve: Some("golden_ratio".to_string()),
        seed: Some(req.seed),
        temperature: Some(0.35),
    })
    .map_err(|e| format!("Wuerfel composer failed: {e}"))?;
    Ok(eng)
}

/// Compose a melody and/or harmony/chords sketch using Wuerfel's Dual-AI engine.
pub fn compose_sketch(req: &ComposeRequest) -> Result<ComposeResult, String> {
    let mut command_ai_used = false;
    let mut eng = if !req.prompt.trim().is_empty() {
        if let Some(compiler) = command_ai() {
            match compiler.compile_prompt(req.prompt.trim()) {
                Ok(compiled) => {
                    let mut e = WuerfelAiepEngine::new();
                    let mut any_ok = false;
                    for (_, cmd, _) in compiled {
                        if e.exec_command(cmd).is_ok() {
                            any_ok = true;
                        }
                    }
                    if any_ok {
                        command_ai_used = true;
                        // Re-seed so clicking "New Idea" varies the composition for the same prompt.
                        let _ = e.exec_command(WuerfelCommand::Compose {
                            style: None,
                            key: None,
                            mode: None,
                            time_sig: None,
                            bpm: None,
                            bars: None,
                            curve: None,
                            seed: Some(req.seed),
                            temperature: Some(0.35),
                        });
                        e
                    } else {
                        build_explicit_engine(req)?
                    }
                }
                Err(_) => build_explicit_engine(req)?,
            }
        } else {
            build_explicit_engine(req)?
        }
    } else {
        build_explicit_engine(req)?
    };

    let mut melody_ai_used = false;
    let sec_idx = eng.active_section.min(eng.sections.len().saturating_sub(1));
    if let Some(sec) = eng.sections.get_mut(sec_idx) {
        // Generate neural concert-piano melody locked to the solved harmony & accompaniment register.
        if req.use_neural_melody
            && req.parts.includes_melody()
            && let Some(piano_gen) = piano_ai()
        {
            let opts = PianoGenOptions {
                temperature: 0.62,
                ornament_density: req.ornament_density.clamp(0.0, 1.0),
                dynamic_phrasing: req.dynamic_phrasing,
            };
            let neural_bars = piano_gen.generate_melody_bars(&sec.template, Some(&sec.composition), opts);
            let mel_track = sec.composition.tracks.entry(VoiceRole::Melody).or_default();
            for (b_idx, bar_notes) in neural_bars.into_iter().enumerate() {
                if let Some(existing) = mel_track.get_mut(b_idx) {
                    existing.notes = bar_notes;
                    existing.fragment_id = format!("neural_piano_b{b_idx}");
                } else {
                    mel_track.push(SolvedBar {
                        bar_index: b_idx,
                        fragment_id: format!("neural_piano_b{b_idx}"),
                        octave_shift: 0,
                        target_tension: 0.5,
                        actual_tension: 0.5,
                        allow_tail_glue: false,
                        notes: bar_notes,
                    });
                }
            }
            melody_ai_used = true;
        }
        if req.dynamic_phrasing {
            apply_dynamic_phrasing(&mut sec.composition);
        }
    }

    // Convert all sections into SoundStages MIDI notes (scaling 480 PPQN -> 960 PPQ).
    let tick_scale = (PPQ as i64) / (PPQN as i64).max(1);
    let mut notes = Vec::new();
    let mut cursor_wuerfel_ticks = 0i64;
    let mut total_bars = 0usize;
    let mut melody_notes = 0usize;
    let mut chord_notes = 0usize;
    let mut bass_notes = 0usize;
    let mut chords = Vec::new();

    for sec in &eng.sections {
        let bar_ticks = sec.template.time_signature.bar_ticks() as i64;
        for slot in &sec.template.bars {
            chords.push(format!("{:?}", slot.chord.quality));
        }
        let roles: &[(VoiceRole, bool)] = &[
            (VoiceRole::Melody, req.parts.includes_melody()),
            (VoiceRole::Accompaniment, req.parts.includes_chords()),
            (VoiceRole::Bass, req.parts.includes_bass()),
        ];
        for &(role, include) in roles {
            if !include {
                continue;
            }
            if let Some(bars) = sec.composition.tracks.get(&role) {
                for (b_idx, bar) in bars.iter().enumerate() {
                    let bar_start = cursor_wuerfel_ticks.saturating_add((b_idx as i64).saturating_mul(bar_ticks));
                    for ev in &bar.notes {
                        let start = bar_start.saturating_add(ev.offset as i64).saturating_mul(tick_scale).max(0);
                        let length = (ev.duration as i64).saturating_mul(tick_scale).max(30);
                        notes.push(Note {
                            pitch: ev.midi.min(127),
                            velocity: ev.velocity.clamp(1, 127),
                            release_velocity: 64,
                            channel: 0,
                            start,
                            length,
                        });
                        match role {
                            VoiceRole::Melody => melody_notes += 1,
                            VoiceRole::Accompaniment => chord_notes += 1,
                            VoiceRole::Bass => bass_notes += 1,
                        }
                    }
                }
            }
        }
        let sec_bars = sec.template.bars.len();
        total_bars += sec_bars;
        cursor_wuerfel_ticks = cursor_wuerfel_ticks.saturating_add((sec_bars as i64).saturating_mul(bar_ticks));
    }

    notes.sort_by_key(|n| (n.start, n.pitch));

    let first = eng.sections.first();
    let bpm = first.map_or(110, |s| s.template.bpm);
    let style = first.map_or_else(|| req.style.clone(), |s| format!("{:?}", s.style));
    let key_label = first.map_or_else(
        || format!("{} {}", req.key, req.mode),
        |s| format!("{:?} {:?}", s.template.key.tonic, s.template.key.mode),
    );

    Ok(ComposeResult {
        notes,
        total_ticks: cursor_wuerfel_ticks.saturating_mul(tick_scale),
        bars: total_bars,
        bpm,
        style,
        key_label,
        chords,
        command_ai_used,
        melody_ai_used,
        melody_notes,
        chord_notes,
        bass_notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wuerfel_composer_generates_melody_and_chords() {
        let req = ComposeRequest {
            prompt: "8-bar Chopin nocturne in E minor".to_string(),
            parts: ComposeParts::Full,
            use_neural_melody: true,
            seed: 1787,
            ..Default::default()
        };
        let res = compose_sketch(&req).expect("compose_sketch should succeed");
        assert!(res.command_ai_used, "expected wuerfel_10m_q8.mai to load");
        assert!(res.melody_ai_used, "expected wuerfel_piano_10m_q8.mai to load");
        assert!(res.melody_notes > 0, "should generate melody notes");
        assert!(res.chord_notes > 0, "should generate harmony/chord notes");
        assert!(res.bass_notes > 0, "should generate bass notes");
        assert!(!res.notes.is_empty());
    }
}
