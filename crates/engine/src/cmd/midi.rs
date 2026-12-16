//! MIDI note editing (MIDI Editor, pencil on MIDI tracks).
use super::{CommandSpec, always, bad, clip_id, has_tracks, i64_or, range_param, tracks_required};

use crate::{Engine, Result, cmd};
use serde_json::{Value, json};
use soundcraft_midi::{Note, Sequence};
use soundcraft_model::{Clip, ClipContent, ClipId};
use soundcraft_time::TICKS_PER_QUARTER;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(query "midi.notes", "List MIDI Notes", [], None, "{clip}", always, notes),
        cmd!(
            "midi.new_clip",
            "New MIDI Clip",
            ["Clip"],
            None,
            "{track, start?, end?|length?} (default: the edit selection, or 1 bar)",
            has_tracks,
            new_clip
        ),
        cmd!("midi.note_add", "Add Note", [], None, "{clip, pitch, start_ticks, length_ticks?: 480, velocity?: 100, channel?: 0}", always, note_add),
        cmd!("midi.note_edit", "Edit Note", [], None, "{clip, index, pitch?, start_ticks?, length_ticks?, velocity?}", always, note_edit),
        cmd!("midi.note_delete", "Delete Notes", [], None, "{clip, indices: [n]}", always, note_delete),
        cmd!("midi.notes_move", "Move Notes", [], None, "{clip, indices: [n], ticks?: 0, semitones?: 0}", always, notes_move),
        cmd!(
            "midi.notes_paste",
            "Paste Notes",
            [],
            None,
            "{clip, notes: [{pitch, start_ticks, length_ticks, velocity?, channel?}], extend_clip?: true}",
            always,
            notes_paste
        ),
        cmd!(
            query "midi.conduct_infer",
            "Infer AI Conductor Directive",
            [],
            None,
            "{prompt, instrument?, bpm?}",
            always,
            conduct_infer
        ),
        cmd!(
            "midi.conduct",
            "AI Conduct MIDI Clip",
            [],
            None,
            "{clip, prompt?, directive?, instrument?, intensity?: 1.0, apply_timing?: true, apply_velocity?: true, apply_articulation?: true, apply_tempo_map?: false, seed?}",
            always,
            conduct
        ),
        cmd!(
            "midi.compose",
            "AI Compose MIDI Sketch (Wuerfel)",
            [],
            None,
            "{clip, prompt?, style?, key?, mode?, bars?, time_sig?, parts?: 'full'|'melody_and_chords'|'melody_only'|'chords_and_bass'|'chords_only'|'bass_only', use_neural_melody?: true, ornament_density?: 0.4, dynamic_phrasing?: true, insert_mode?: 'replace'|'layer'|'append', start_tick?: 0, seed?}",
            always,
            compose
        ),
    ]
}

fn seq_mut<'a>(e: &'a mut Engine, id: ClipId, cmd: &str) -> Result<&'a mut Sequence> {
    match e.session_mut().find_clip_mut(id).map(|c| &mut c.content) {
        Some(ClipContent::Midi { sequence }) => Ok(sequence),
        Some(_) => Err(bad(cmd, "not a MIDI clip")),
        None => Err(bad(cmd, "no such clip")),
    }
}

fn notes(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = clip_id(p, "midi.notes")?;
    match e.session().find_clip(id).map(|(_, c)| &c.content) {
        Some(ClipContent::Midi { sequence }) => Ok(json!({"notes": sequence.notes})),
        _ => Err(bad("midi.notes", "not a MIDI clip")),
    }
}

fn new_clip(e: &mut Engine, p: &Value) -> Result<Value> {
    let t = tracks_required(e, "midi.new_clip", p)?.first().copied().ok_or_else(|| bad("midi.new_clip", "no track"))?;
    if !e.session().track(t).is_some_and(|x| x.kind.is_midi()) {
        return Err(bad("midi.new_clip", "not a MIDI or instrument track"));
    }
    let mut r = range_param(e, "midi.new_clip", p)?;
    if r.is_empty() {
        let s = e.session();
        let bar = soundcraft_time::GridValue::Note { value: soundcraft_time::NoteValue::Bar, dotted: false, triplet: false };
        let start = bar.line_at_or_before(r.start, s.sample_rate, &s.tempo, s.frame_rate);
        r = soundcraft_time::Range::new(start, bar.next_line(start, s.sample_rate, &s.tempo, s.frame_rate));
    }
    let s = e.session_mut();
    let id = s.new_clip_id();
    let name = s.track(t).map(|x| x.name.clone()).unwrap_or_default();
    crate::edit::place_clip(s, t, Clip::midi(id, name, r.start, r.len(), Sequence::default()));
    Ok(json!({"clip": id, "start": r.start, "end": r.end}))
}

fn note_add(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = clip_id(p, "midi.note_add")?;
    let n = Note {
        pitch: i64_or(p, "pitch", 60).clamp(0, 127) as u8,
        velocity: i64_or(p, "velocity", 100).clamp(1, 127) as u8,
        release_velocity: 64,
        channel: i64_or(p, "channel", 0).clamp(0, 15) as u8,
        start: i64_or(p, "start_ticks", 0).max(0),
        length: i64_or(p, "length_ticks", TICKS_PER_QUARTER / 2).max(1),
    };
    let seq = seq_mut(e, id, "midi.note_add")?;
    seq.notes.push(n);
    seq.sort();
    let index = seq.notes.iter().position(|x| *x == n).unwrap_or(0);
    Ok(json!({"index": index, "notes": seq.notes.len()}))
}

fn note_edit(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = clip_id(p, "midi.note_edit")?;
    let idx = p.get("index").and_then(Value::as_u64).ok_or_else(|| bad("midi.note_edit", "`index` required"))? as usize;
    let seq = seq_mut(e, id, "midi.note_edit")?;
    let n = seq.notes.get_mut(idx).ok_or_else(|| bad("midi.note_edit", "index out of range"))?;
    if let Some(v) = p.get("pitch").and_then(Value::as_i64) {
        n.pitch = v.clamp(0, 127) as u8;
    }
    if let Some(v) = p.get("start_ticks").and_then(Value::as_i64) {
        n.start = v.max(0);
    }
    if let Some(v) = p.get("length_ticks").and_then(Value::as_i64) {
        n.length = v.max(1);
    }
    if let Some(v) = p.get("velocity").and_then(Value::as_i64) {
        n.velocity = v.clamp(1, 127) as u8;
    }
    let edited = *n;
    seq.sort();
    Ok(json!({"note": edited, "index": seq.notes.iter().position(|x| *x == edited)}))
}

fn indices(p: &Value) -> Vec<usize> {
    p.get("indices").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).map(|x| x as usize).collect()).unwrap_or_default()
}

fn note_delete(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = clip_id(p, "midi.note_delete")?;
    let idx = indices(p);
    let seq = seq_mut(e, id, "midi.note_delete")?;
    let before = seq.notes.len();
    let mut i = 0;
    seq.notes.retain(|_| {
        let keep = !idx.contains(&i);
        i += 1;
        keep
    });
    Ok(json!({"deleted": before - seq.notes.len()}))
}

fn notes_move(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = clip_id(p, "midi.notes_move")?;
    let idx = indices(p);
    let dt = i64_or(p, "ticks", 0);
    let ds = i64_or(p, "semitones", 0);
    let seq = seq_mut(e, id, "midi.notes_move")?;
    // Clamp the shared delta so the earliest selected note stops at tick 0 and the selection keeps its spacing.
    let earliest = seq.notes.iter().enumerate().filter(|(i, _)| idx.contains(i)).map(|(_, n)| n.start).min();
    let dt = match earliest {
        Some(m) => dt.max(0i64.saturating_sub(m).min(0)),
        None => dt,
    };
    for (i, n) in seq.notes.iter_mut().enumerate() {
        if idx.contains(&i) {
            n.start = n.start.saturating_add(dt).max(0);
            n.pitch = i64::from(n.pitch).saturating_add(ds).clamp(0, 127) as u8;
        }
    }
    let moved: Vec<Note> = seq.notes.iter().enumerate().filter(|(i, _)| idx.contains(i)).map(|(_, n)| *n).collect();
    seq.sort();
    // Where the moved notes ended up after sorting, so the editor can keep them selected.
    let mut taken = vec![false; seq.notes.len()];
    let mut indices = Vec::with_capacity(moved.len());
    for m in &moved {
        if let Some(j) = seq.notes.iter().enumerate().position(|(j, n)| !taken[j] && n == m) {
            taken[j] = true;
            indices.push(j);
        }
    }
    indices.sort_unstable();
    Ok(json!({"moved": idx.len(), "indices": indices}))
}

/// Insert a batch of MIDI notes in a single undo step, optionally extending the clip if pasted notes
/// extend past its current end, and return their post-sort indices so the editor can select them.
fn notes_paste(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = clip_id(p, "midi.notes_paste")?;
    let arr = p.get("notes").and_then(Value::as_array).ok_or_else(|| bad("midi.notes_paste", "`notes` array required"))?;
    let extend_clip = p.get("extend_clip").and_then(Value::as_bool).unwrap_or(true);
    let mut added = Vec::with_capacity(arr.len());
    for item in arr {
        added.push(Note {
            pitch: i64_or(item, "pitch", 60).clamp(0, 127) as u8,
            velocity: i64_or(item, "velocity", 100).clamp(1, 127) as u8,
            release_velocity: 64,
            channel: i64_or(item, "channel", 0).clamp(0, 15) as u8,
            start: i64_or(item, "start_ticks", 0).max(0),
            length: i64_or(item, "length_ticks", TICKS_PER_QUARTER / 2).max(1),
        });
    }
    if added.is_empty() {
        return Ok(json!({"added": 0, "indices": []}));
    }
    let max_end_tick = added.iter().map(|n| n.start.saturating_add(n.length)).max().unwrap_or(0);
    let s = e.session_mut();
    let sr = s.sample_rate;
    let tempo = s.tempo.clone();
    let clip = s.find_clip_mut(id).ok_or_else(|| bad("midi.notes_paste", "no such clip"))?;
    let ClipContent::Midi { sequence } = &mut clip.content else {
        return Err(bad("midi.notes_paste", "not a MIDI clip"));
    };
    let prev_len = sequence.notes.len();
    sequence.notes.extend_from_slice(&added);
    sequence.sort();
    // Locate each newly inserted note after sorting (prefer later slots if identical notes existed).
    let mut taken = vec![false; sequence.notes.len()];
    let mut out_indices = Vec::with_capacity(added.len());
    for a in &added {
        if let Some(j) = sequence.notes.iter().enumerate().rev().find(|(j, n)| !taken[*j] && *n == a).map(|(j, _)| j) {
            taken[j] = true;
            out_indices.push(j);
        }
    }
    out_indices.sort_unstable();
    let total_notes = sequence.notes.len();
    if extend_clip {
        let base_tick = tempo.samples_to_ticks(clip.start, sr);
        let need_end = tempo.tick_to_samples(base_tick.saturating_add(max_end_tick), sr);
        if need_end > clip.end() {
            clip.length = need_end.saturating_sub(clip.start).max(1);
        }
    }
    Ok(json!({"added": total_notes - prev_len, "notes": total_notes, "indices": out_indices}))
}

/// Run the embedded `micro-ai` Conductor model to produce an AIEP `ConductorDirective` JSON.
fn conduct_infer(e: &mut Engine, p: &Value) -> Result<Value> {
    let prompt = p.get("prompt").and_then(Value::as_str).unwrap_or("romantic rubato");
    let instrument = p.get("instrument").and_then(Value::as_str);
    let bpm = p.get("bpm").and_then(Value::as_f64).unwrap_or_else(|| e.session().tempo.tempo_at_tick(0));
    let inf = crate::conductor_ai::infer_directive(prompt, instrument, Some(bpm));
    Ok(json!({
        "directive": inf.directive,
        "raw_json": inf.raw_json,
        "prompt_used": inf.prompt_used,
        "source": inf.source,
    }))
}

/// Apply the AI Conductor (via embedded `micro-ai` prompt or explicit AIEP directive) to a MIDI clip.
fn conduct(e: &mut Engine, p: &Value) -> Result<Value> {
    use soundcraft_midi::conductor::{ConductOptions, ConductorDirective, DEFAULT_CONDUCTOR_SEED, conduct_notes};

    let id = clip_id(p, "midi.conduct")?;
    let intensity = p.get("intensity").and_then(Value::as_f64).unwrap_or(1.0) as f32;
    let apply_timing = p.get("apply_timing").and_then(Value::as_bool).unwrap_or(true);
    let apply_velocity = p.get("apply_velocity").and_then(Value::as_bool).unwrap_or(true);
    let apply_articulation = p.get("apply_articulation").and_then(Value::as_bool).unwrap_or(true);
    let apply_tempo_map = p.get("apply_tempo_map").and_then(Value::as_bool).unwrap_or(false);
    let seed = p.get("seed").and_then(Value::as_u64).unwrap_or(DEFAULT_CONDUCTOR_SEED);

    // Gather clip context (base tick, bpm, meter, track name) before mutating.
    let (base_tick, bpm, beats_per_bar, track_name) = {
        let s = e.session();
        let sr = s.sample_rate;
        let (tid, clip) = s.find_clip(id).ok_or_else(|| bad("midi.conduct", "no such clip"))?;
        let base_tick = s.tempo.samples_to_ticks(clip.start, sr);
        let bpm = s.tempo.tempo_at_tick(base_tick);
        let meter = s.tempo.meter_at_tick(base_tick);
        let tname = s.track(tid).map(|t| t.name.clone()).unwrap_or_default();
        (base_tick, bpm, meter.numerator.max(1), tname)
    };

    let (directive, source) = if let Some(dir_val) = p.get("directive") {
        let parsed: ConductorDirective =
            serde_json::from_value(dir_val.clone()).map_err(|err| bad("midi.conduct", format!("invalid directive: {err}")))?;
        (parsed.clamped(), "directive".to_string())
    } else {
        let prompt = p.get("prompt").and_then(Value::as_str).unwrap_or("romantic rubato");
        let inst = p
            .get("instrument")
            .and_then(Value::as_str)
            .unwrap_or_else(|| crate::conductor_ai::guess_instrument(&track_name));
        let inf = crate::conductor_ai::infer_directive(prompt, Some(inst), Some(bpm));
        (inf.directive, inf.source)
    };

    let opts = ConductOptions {
        intensity,
        apply_timing,
        apply_velocity,
        apply_articulation,
        apply_tempo_map,
        bpm,
        beats_per_bar,
        seed,
    };

    let s = e.session_mut();
    let report = {
        let clip = s.find_clip_mut(id).ok_or_else(|| bad("midi.conduct", "no such clip"))?;
        let ClipContent::Midi { sequence } = &mut clip.content else {
            return Err(bad("midi.conduct", "not a MIDI clip"));
        };
        let rep = conduct_notes(&mut sequence.notes, &directive, &opts);
        sequence.sort();
        rep
    };

    if apply_tempo_map && !report.tempo_points.is_empty() {
        let old_tempo = s.tempo.clone();
        for &(rel_tick, target_bpm) in &report.tempo_points {
            let abs_tick = base_tick.saturating_add(rel_tick).max(0);
            let _ = s.tempo.set_tempo(abs_tick, target_bpm);
        }
        super::event::conform_elastic_tracks(s, &old_tempo);
    }

    Ok(json!({
        "source": source,
        "directive": directive,
        "report": report,
    }))
}

/// Compose a melody and/or harmony/chords MIDI sketch via Wuerfel's Dual-AI engine and write it to a clip.
fn compose(e: &mut Engine, p: &Value) -> Result<Value> {
    use crate::composer_ai::{ComposeParts, ComposeRequest, compose_sketch};

    let id = clip_id(p, "midi.compose")?;
    let insert_mode = p.get("insert_mode").and_then(Value::as_str).unwrap_or("replace");
    let explicit_start = p.get("start_tick").and_then(Value::as_i64);

    let parts = match p.get("parts").and_then(Value::as_str).unwrap_or("full") {
        "melody_and_chords" => ComposeParts::MelodyAndChords,
        "melody_only" => ComposeParts::MelodyOnly,
        "chords_and_bass" => ComposeParts::ChordsAndBass,
        "chords_only" => ComposeParts::ChordsOnly,
        "bass_only" => ComposeParts::BassOnly,
        _ => ComposeParts::Full,
    };

    let mut req = ComposeRequest::default();
    if let Some(prompt) = p.get("prompt").and_then(Value::as_str) {
        req.prompt = prompt.to_string();
    }
    if let Some(style) = p.get("style").and_then(Value::as_str) {
        req.style = style.to_string();
    }
    if let Some(key) = p.get("key").and_then(Value::as_str) {
        req.key = key.to_string();
    }
    if let Some(mode) = p.get("mode").and_then(Value::as_str) {
        req.mode = mode.to_string();
    }
    if let Some(bars) = p.get("bars").and_then(Value::as_u64) {
        req.bars = (bars as usize).clamp(2, 32);
    }
    if let Some(ts) = p.get("time_sig").and_then(Value::as_str) {
        req.time_sig = ts.to_string();
    }
    if let Some(bpm) = p.get("bpm").and_then(Value::as_u64) {
        req.bpm = Some((bpm as u16).clamp(40, 220));
    }
    req.parts = parts;
    req.use_neural_melody = p.get("use_neural_melody").and_then(Value::as_bool).unwrap_or(true);
    req.ornament_density = p.get("ornament_density").and_then(Value::as_f64).unwrap_or(0.40) as f32;
    req.dynamic_phrasing = p.get("dynamic_phrasing").and_then(Value::as_bool).unwrap_or(true);
    req.seed = p.get("seed").and_then(Value::as_u64).unwrap_or(1787);

    let result = compose_sketch(&req).map_err(|err| bad("midi.compose", err))?;

    let s = e.session_mut();
    let sr = s.sample_rate;
    let tempo = s.tempo.clone();
    let clip = s.find_clip_mut(id).ok_or_else(|| bad("midi.compose", "no such clip"))?;
    let ClipContent::Midi { sequence } = &mut clip.content else {
        return Err(bad("midi.compose", "not a MIDI clip"));
    };

    let offset_tick = match insert_mode {
        "append" => explicit_start.unwrap_or_else(|| {
            sequence
                .notes
                .iter()
                .map(|n| n.start.saturating_add(n.length))
                .max()
                .unwrap_or(0)
        }),
        "layer" => explicit_start.unwrap_or(0),
        _ => {
            sequence.notes.clear();
            0
        }
    }
    .max(0);

    let mut max_end = offset_tick.saturating_add(result.total_ticks);
    for mut n in result.notes {
        n.start = n.start.saturating_add(offset_tick);
        max_end = max_end.max(n.start.saturating_add(n.length));
        sequence.notes.push(n);
    }
    sequence.sort();
    let total_notes = sequence.notes.len();

    let base_tick = tempo.samples_to_ticks(clip.start, sr);
    let need_end = tempo.tick_to_samples(base_tick.saturating_add(max_end), sr);
    if need_end > clip.end() {
        clip.length = need_end.saturating_sub(clip.start).max(1);
    }

    Ok(json!({
        "notes_total": total_notes,
        "melody_notes": result.melody_notes,
        "chord_notes": result.chord_notes,
        "bass_notes": result.bass_notes,
        "bars": result.bars,
        "bpm": result.bpm,
        "style": result.style,
        "key": result.key_label,
        "command_ai_used": result.command_ai_used,
        "melody_ai_used": result.melody_ai_used,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use soundcraft_model::{ChannelFormat, TrackKind};

    #[test]
    fn create_clip_add_edit_move_delete() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Keys"));
        let r = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap();
        let clip = r["clip"].as_u64().unwrap();
        e.execute("midi.note_add", &json!({"clip": clip, "pitch": 60, "start_ticks": 0})).unwrap();
        e.execute("midi.note_add", &json!({"clip": clip, "pitch": 64, "start_ticks": 480})).unwrap();
        e.execute("midi.note_edit", &json!({"clip": clip, "index": 0, "velocity": 30})).unwrap();
        e.execute("midi.notes_move", &json!({"clip": clip, "indices": [1], "semitones": 3})).unwrap();
        let n = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        assert_eq!(n["notes"][0]["velocity"], 30);
        assert_eq!(n["notes"][1]["pitch"], 67);
        e.execute("midi.note_delete", &json!({"clip": clip, "indices": [0]})).unwrap();
        assert_eq!(e.execute("midi.notes", &json!({"clip": clip})).unwrap()["notes"].as_array().map(Vec::len), Some(1));
        assert!(e.execute("midi.note_edit", &json!({"clip": clip, "index": 99})).is_err());
    }

    #[test]
    fn notes_move_left_past_zero_keeps_spacing() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Keys"));
        let r = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap();
        let clip = r["clip"].as_u64().unwrap();
        for s in [100, 200, 300] {
            e.execute("midi.note_add", &json!({"clip": clip, "pitch": 60, "start_ticks": s})).unwrap();
        }
        e.execute("midi.notes_move", &json!({"clip": clip, "indices": [0, 1], "ticks": -150})).unwrap();
        let n = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        let starts: Vec<i64> = n["notes"].as_array().unwrap().iter().map(|x| x["start"].as_i64().unwrap()).collect();
        assert_eq!(starts, [0, 100, 300]);
    }

    #[test]
    fn notes_move_without_left_overflow_does_not_shift_selection() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Keys"));
        let clip = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap()["clip"].as_u64().unwrap();
        for s in [0, 100] {
            e.execute("midi.note_add", &json!({"clip": clip, "pitch": 60, "start_ticks": s})).unwrap();
        }
        seq_mut(&mut e, ClipId(clip), "test").unwrap().notes[0].start = -50;
        e.execute("midi.notes_move", &json!({"clip": clip, "indices": [0, 1], "ticks": 0})).unwrap();
        let n = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        let starts: Vec<i64> = n["notes"].as_array().unwrap().iter().map(|x| x["start"].as_i64().unwrap()).collect();
        assert_eq!(starts, [0, 100]);
    }

    #[test]
    fn notes_move_huge_params_do_not_overflow() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Keys"));
        let r = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap();
        let clip = r["clip"].as_u64().unwrap();
        e.execute("midi.note_add", &json!({"clip": clip, "pitch": 60, "start_ticks": 480})).unwrap();
        e.execute("midi.notes_move", &json!({"clip": clip, "indices": [0], "ticks": i64::MAX})).unwrap();
        let n = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        assert_eq!(n["notes"][0]["start"], i64::MAX);
        e.execute("midi.notes_move", &json!({"clip": clip, "indices": [0], "semitones": i64::MAX})).unwrap();
        let n = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        assert_eq!(n["notes"][0]["pitch"], 127);
    }

    #[test]
    fn notes_move_reports_where_the_moved_notes_went() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Keys"));
        let clip = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap()["clip"].as_u64().unwrap();
        for start in [0, 480, 960] {
            e.execute("midi.note_add", &json!({"clip": clip, "pitch": 60, "start_ticks": start})).unwrap();
        }
        let r = e.execute("midi.notes_move", &json!({"clip": clip, "indices": [0], "ticks": 720})).unwrap();
        assert_eq!(r["indices"], json!([1]));
        let notes = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        assert_eq!(notes["notes"][1]["start"], 720);
    }

    #[test]
    fn rejects_audio_tracks() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Audio, ChannelFormat::Mono, None);
        assert!(e.execute("midi.new_clip", &json!({"track": t.0})).is_err());
    }

    #[test]
    fn notes_paste_inserts_batch_extends_clip_and_undoes_in_one_step() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Keys"));
        let r = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap();
        let clip = r["clip"].as_u64().unwrap();
        let orig_len = e.session().find_clip(ClipId(clip)).unwrap().1.length;
        e.execute("midi.note_add", &json!({"clip": clip, "pitch": 60, "start_ticks": 0, "length_ticks": 480})).unwrap();
        // Paste two notes extending past bar 1 (4 beats).
        let bar = TICKS_PER_QUARTER * 4;
        let pasted = e
            .execute(
                "midi.notes_paste",
                &json!({
                    "clip": clip,
                    "notes": [
                        {"pitch": 60, "start_ticks": bar, "length_ticks": TICKS_PER_QUARTER, "velocity": 90},
                        {"pitch": 64, "start_ticks": bar + TICKS_PER_QUARTER, "length_ticks": TICKS_PER_QUARTER, "velocity": 95}
                    ]
                }),
            )
            .unwrap();
        assert_eq!(pasted["added"], 2);
        assert_eq!(pasted["indices"], json!([1, 2]));
        assert!(e.session().find_clip(ClipId(clip)).unwrap().1.length > orig_len, "clip should extend to fit pasted repeats");
        // Single undo removes both pasted notes and restores clip length.
        assert!(e.undo());
        assert_eq!(e.execute("midi.notes", &json!({"clip": clip})).unwrap()["notes"].as_array().map(Vec::len), Some(1));
        assert_eq!(e.session().find_clip(ClipId(clip)).unwrap().1.length, orig_len);
    }

    #[test]
    fn conduct_clip_with_embedded_micro_ai_and_undo() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Solo Violin"));
        let r = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap();
        let clip = r["clip"].as_u64().unwrap();
        for i in 0..4 {
            e.execute(
                "midi.note_add",
                &json!({"clip": clip, "pitch": 60 + i * 2, "start_ticks": i * TICKS_PER_QUARTER, "length_ticks": TICKS_PER_QUARTER, "velocity": 80}),
            )
            .unwrap();
        }
        let before = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        let inf = e
            .execute("midi.conduct_infer", &json!({"prompt": "romantic rubato with warm swell", "instrument": "violin", "bpm": 84.0}))
            .unwrap();
        assert_eq!(inf["source"], "micro-ai");
        assert_eq!(inf["directive"]["style"], "romantic_rubato");

        let res = e
            .execute(
                "midi.conduct",
                &json!({
                    "clip": clip,
                    "prompt": "romantic rubato with warm swell and big ritardando",
                    "intensity": 1.0,
                    "apply_tempo_map": true
                }),
            )
            .unwrap();
        assert_eq!(res["source"], "micro-ai");
        assert_eq!(res["report"]["notes_conducted"], 4);
        let after = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        assert_ne!(before, after, "conducted notes should have expressive timing/velocity shifts");

        assert!(e.undo());
        let undone = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        assert_eq!(before, undone, "single undo should restore pre-conducted notes");
    }

    #[test]
    fn compose_sketch_writes_melody_and_chords_and_undoes() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Grand Piano"));
        let r = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap();
        let clip = r["clip"].as_u64().unwrap();

        let composed = e
            .execute(
                "midi.compose",
                &json!({
                    "clip": clip,
                    "prompt": "8-bar Chopin nocturne in E minor 6/8",
                    "parts": "full",
                    "use_neural_melody": true,
                    "insert_mode": "replace",
                    "seed": 1787
                }),
            )
            .unwrap();
        assert_eq!(composed["command_ai_used"], true);
        assert_eq!(composed["melody_ai_used"], true);
        assert!(composed["melody_notes"].as_u64().unwrap_or(0) > 0);
        assert!(composed["chord_notes"].as_u64().unwrap_or(0) > 0);
        assert!(composed["notes_total"].as_u64().unwrap_or(0) > 10);

        assert!(e.undo());
        let after_undo = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        assert_eq!(after_undo["notes"].as_array().map(Vec::len), Some(0));
    }
}
