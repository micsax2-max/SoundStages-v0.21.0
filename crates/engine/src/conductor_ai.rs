//! Embedded `micro-ai` Conductor inference for SoundStages.
//!
//! Embeds the quantized Int8 (`Q8`) `conductor_micro_q8.mai` transformer (~960 KB)
//! directly into the binary via `include_bytes!` and runs sub-25ms CPU inference
//! to translate natural-language musical directions + track context into an AIEP
//! [`ConductorDirective`].

use std::sync::OnceLock;

use micro_ai::MicroAi;
use serde::{Deserialize, Serialize};
use soundcraft_midi::conductor::ConductorDirective;

const MODEL_BYTES: &[u8] = include_bytes!("../../../assets/models/conductor_micro_q8.mai");

static MODEL: OnceLock<Option<MicroAi>> = OnceLock::new();

fn model() -> Option<&'static MicroAi> {
    MODEL.get_or_init(|| MicroAi::from_bytes(MODEL_BYTES).ok()).as_ref()
}

/// Result of running the embedded AI Conductor model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConductorInference {
    pub directive: ConductorDirective,
    pub raw_json: String,
    pub prompt_used: String,
    pub source: String,
}

/// Guess the closest conductor instrument family from a track name.
pub fn guess_instrument(track_name: &str) -> &'static str {
    let lower = track_name.to_ascii_lowercase();
    if lower.contains("violin") || lower.contains("fiddle") {
        "violin"
    } else if lower.contains("cello") {
        "cello"
    } else if lower.contains("string") || lower.contains("viola") {
        "strings"
    } else if lower.contains("flute") || lower.contains("piccolo") {
        "flute"
    } else if lower.contains("oboe") || lower.contains("clarinet") || lower.contains("wind") || lower.contains("bassoon") {
        "woodwinds"
    } else if lower.contains("brass") || lower.contains("horn") || lower.contains("trumpet") || lower.contains("trombone") {
        "brass"
    } else if lower.contains("guitar") || lower.contains("acoustic") || lower.contains("nylon") {
        "guitar"
    } else if lower.contains("harp") {
        "harp"
    } else if lower.contains("bass") {
        "bass"
    } else if lower.contains("synth") || lower.contains("pad") || lower.contains("lead") {
        "synth"
    } else if lower.contains("orch") || lower.contains("ensemble") {
        "orchestra"
    } else {
        "piano"
    }
}

/// Snap an arbitrary BPM to the nearest training bucket so the micro-AI conditioning stays in-distribution.
fn nearest_bpm_bucket(bpm: f64) -> u32 {
    const BUCKETS: [u32; 8] = [60, 72, 84, 96, 108, 120, 132, 148];
    let target = if bpm.is_finite() { bpm.clamp(40.0, 220.0) } else { 120.0 };
    let mut best = 120u32;
    let mut best_d = f64::MAX;
    for b in BUCKETS {
        let d = (b as f64 - target).abs();
        if d < best_d {
            best_d = d;
            best = b;
        }
    }
    best
}

/// Extract the first balanced JSON object `{...}` from model output, if present.
fn extract_json_object(s: &str) -> Option<&str> {
    let start = s.find('{')?;
    let mut depth = 0i32;
    for (off, ch) in s[start..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&s[start..start + off + 1]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Run the embedded `micro-ai` Conductor model on `prompt` with optional instrument & BPM context.
pub fn infer_directive(prompt: &str, instrument: Option<&str>, bpm: Option<f64>) -> ConductorInference {
    let clean = prompt.trim();
    let body = if clean.is_empty() { "romantic rubato" } else { clean };
    let full_prompt = match (instrument, bpm) {
        (Some(inst), Some(b)) if !inst.trim().is_empty() => {
            format!("inst={} bpm={} | {}", inst.trim().to_ascii_lowercase(), nearest_bpm_bucket(b), body)
        }
        _ => body.to_string(),
    };

    if let Some(ai) = model() {
        let raw = ai.complete(&full_prompt, 128, 0.0);
        if let Some(obj) = extract_json_object(&raw)
            && let Ok(parsed) = serde_json::from_str::<ConductorDirective>(obj)
        {
            let clamped = parsed.clamped();
            let canonical = serde_json::to_string(&clamped).unwrap_or_else(|_| obj.to_string());
            return ConductorInference {
                directive: clamped,
                raw_json: canonical,
                prompt_used: full_prompt,
                source: "micro-ai".to_string(),
            };
        }
    }

    let fallback = ConductorDirective::default().clamped();
    let raw_json = serde_json::to_string(&fallback).unwrap_or_default();
    ConductorInference {
        directive: fallback,
        raw_json,
        prompt_used: full_prompt,
        source: "fallback".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_conductor_model_loads_and_infers() {
        let res = infer_directive("romantic rubato, warm swell", Some("strings"), Some(76.0));
        assert_eq!(res.source, "micro-ai");
        assert_eq!(res.directive.style, "romantic_rubato");
        assert!(res.directive.rubato >= 0.45);
        assert!(res.directive.phrase_arch >= 0.65);

        let piano = infer_directive("romantic rubato, slow down at the end", Some("piano"), Some(72.0));
        assert_eq!(piano.source, "micro-ai");
        assert_eq!(piano.directive.style, "romantic_rubato");
        assert!(piano.directive.rit_end >= 0.14);

        let jazz = infer_directive("laid back jazz piano feel with rolled chords", Some("piano"), Some(110.0));
        assert_eq!(jazz.source, "micro-ai");
        assert_eq!(jazz.directive.style, "jazz_laidback");
        assert!(jazz.directive.push_ms >= 8);
        assert!(jazz.directive.chord_roll_ms >= 20);
    }
}
