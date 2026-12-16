use super::clips::Key;
use super::live_midi::LiveNotes;
use super::strip::{PluginSlot, Strip};
use super::{ClipContent, CtrlKind, Range, SampleSource, Samples, Session, SourceAudio, Track};
use std::sync::Arc;

/// The track's MIDI Track Offset (`midi.offset.<id>` in the edit values), in samples. Looked up
/// without formatting the key, since this runs on the audio thread every block.
fn midi_offset(s: &Session, t: &Track) -> i64 {
    const PREFIX: &str = "midi.offset.";
    s.edit
        .values
        .range::<str, _>((std::ops::Bound::Included(PREFIX), std::ops::Bound::Unbounded))
        .take_while(|(k, _)| k.starts_with(PREFIX))
        .find(|(k, _)| k.get(PREFIX.len()..).and_then(|id| id.parse::<u64>().ok()) == Some(t.id.0))
        .map(|(_, v)| *v)
        .filter(|v| v.is_finite())
        .map_or(0, |v| v as i64)
}

/// Send note on/offs and controllers for MIDI clips overlapping the block. With `chase` (the
/// first block after a start or seek), notes already sounding at `pos` are struck at the block
/// start too, so a chord that began before a seek is heard rather than skipped until the next one.
///
/// `live` holds the notes played live on the same instrument. Instruments end notes by pitch, so
/// a clip note-off is not sent while a live key holds that pitch: the key's own release ends it.
/// A note-off held back that way is told to `live`: when the key goes up earlier in the same
/// block, the note still lasts until the clip's note-off.
// The block, the instrument, its held and live notes, and whether this block chases: one call per
// block from `render_instrument`, so a struct would only repack these.
#[allow(clippy::too_many_arguments)]
pub(crate) fn schedule_notes(
    s: &Session,
    t: &Track,
    pos: Samples,
    frames: usize,
    inst: &mut PluginSlot,
    held: &mut Vec<u8>,
    live: &mut LiveNotes,
    chase: bool,
) {
    let sr = s.sample_rate;
    // MIDI Track Offsets: the track's notes sound `offset` samples later (earlier if negative), so
    // the block looks that far back into the clips.
    let offset = midi_offset(s, t);
    let pos = pos.saturating_sub(offset);
    let end = pos.saturating_add(frames as i64);
    for clip in t.clips() {
        if clip.muted {
            continue;
        }
        let ClipContent::Midi { sequence } = &clip.content else { continue };
        // A note-off clamped to the clip end falls on the first sample after the
        // clip, so a block starting exactly there still releases its notes.
        if !clip.range().overlaps(&Range { start: pos, end }) && clip.end() != pos {
            continue;
        }
        let base = s.tempo.samples_to_ticks(clip.start, sr);
        // MIDI Real-Time Properties (non-destructive velocity/transpose/duration/delay).
        let rtp = |name: &str, d: f64| Key::new(format_args!("rtp.{}.{name}", t.id.0)).map_or(d, |k| s.edit.value(k.as_str(), d));
        let (dv, dp, dur, delay) = if s.edit.values.is_empty() {
            (0i64, 0i64, 1.0f64, 0i64)
        } else {
            (
                rtp("velocity", 0.0).clamp(-127.0, 127.0) as i64,
                rtp("transpose", 0.0).clamp(-127.0, 127.0) as i64,
                rtp("duration", 100.0).clamp(1.0, 1000.0) / 100.0,
                rtp("delay", 0.0).clamp(-1e7, 1e7) as i64,
            )
        };
        // The block in clip ticks, one tick wider on each side so rounding never drops an event.
        let near = s.tempo.samples_to_ticks(pos, sr).saturating_sub(base).saturating_sub(1)
            ..=s.tempo.samples_to_ticks(end, sr).saturating_sub(base).saturating_add(1);
        for n0 in &sequence.notes {
            let mut n = *n0;
            n.velocity = (i64::from(n.velocity) + dv).clamp(1, 127) as u8;
            n.pitch = (i64::from(n.pitch) + dp).clamp(0, 127) as u8;
            n.length = ((n.length as f64 * dur) as i64).max(1);
            n.start = n.start.saturating_add(delay).max(0);
            // A note whose on and off both fall outside the block sends nothing: skip it before
            // converting its positions, so a long sequence costs a comparison per note per block.
            if n.start > *near.end() || n.start.saturating_add(n.length) < *near.start() {
                continue;
            }
            let on = s.tempo.tick_to_samples(base.saturating_add(n.start), sr);
            let off = s.tempo.tick_to_samples(base.saturating_add(n.start).saturating_add(n.length), sr).min(clip.end());
            if on >= clip.end() {
                continue;
            }
            if (on >= pos && on < end) || (chase && on < pos && off > pos) {
                inst.plugin.note_on(usize::try_from(on - pos).unwrap_or(0), n.pitch, n.velocity);
                if !held.contains(&n.pitch) && held.len() < 128 {
                    held.push(n.pitch);
                }
            }
            if off >= pos && off < end {
                let at = usize::try_from(off - pos).unwrap_or(0);
                if live.holds(n.pitch) {
                    live.clip_off_held_back(n.pitch, at);
                } else {
                    inst.plugin.note_off(at, n.pitch);
                }
                held.retain(|p| *p != n.pitch);
            }
        }
        // Events before tick 0 are what a start trim hid: they don't play.
        for c in sequence.ctrls.iter().filter(|c| c.tick >= 0) {
            let tick = c.tick.saturating_add(delay).max(0);
            if !near.contains(&tick) {
                continue;
            }
            let at = s.tempo.tick_to_samples(base.saturating_add(tick), sr);
            if at >= pos && at < end && at < clip.end() {
                inst.plugin.midi(usize::try_from(at - pos).unwrap_or(0), ctrl_message(c.kind, c.value, dp));
            }
        }
    }
}

/// A controller event as a MIDI 1.0 message on channel 1 (where the notes go), with `transpose`
/// applied to a poly-pressure key.
fn ctrl_message(kind: CtrlKind, value: i32, transpose: i64) -> [u8; 3] {
    let v7 = value.clamp(0, 127) as u8;
    match kind {
        CtrlKind::Cc(n) => [0xB0, n & 0x7F, v7],
        CtrlKind::PitchBend => {
            let v = value.saturating_add(8192).clamp(0, 16383);
            [0xE0, (v & 0x7F) as u8, (v >> 7) as u8]
        }
        CtrlKind::ChannelPressure => [0xD0, v7, 0],
        CtrlKind::PolyPressure(k) => [0xA0, (i64::from(k) + transpose).clamp(0, 127) as u8, v7],
        CtrlKind::Program => [0xC0, v7, 0],
    }
}

/// Before an instrument plays from `pos`: reset its controllers, then send each one the last value
/// it had on this track before `pos`. Returns the control changes that were given a value, bit
/// `n` for CC `n`.
pub(crate) fn chase_controllers(s: &Session, t: &Track, pos: Samples, inst: &mut PluginSlot) -> u128 {
    inst.plugin.midi(0, [0xB0, 121, 0]);
    let pos = pos.saturating_sub(midi_offset(s, t));
    const BEND: usize = 128;
    const PRESSURE: usize = 129;
    const PROGRAM: usize = 130;
    // MIDI Real-Time Properties: the delay moves the track's controllers as it does when they
    // are played (`schedule_notes`), so a value is in the past here when it was already sent.
    let delay = if s.edit.values.is_empty() {
        0i64
    } else {
        Key::new(format_args!("rtp.{}.delay", t.id.0)).map_or(0.0, |k| s.edit.value(k.as_str(), 0.0)).clamp(-1e7, 1e7) as i64
    };
    let mut last = [(i64::MIN, 0i32); 131];
    let mut sent = 0u128;
    let sr = s.sample_rate;
    for clip in t.clips() {
        let ClipContent::Midi { sequence } = &clip.content else { continue };
        if clip.muted || clip.start >= pos {
            continue;
        }
        let base = s.tempo.samples_to_ticks(clip.start, sr);
        let until = pos.min(clip.end());
        for c in sequence.ctrls.iter().filter(|c| c.tick >= 0) {
            let slot = match c.kind {
                CtrlKind::Cc(n) => usize::from(n & 0x7F),
                CtrlKind::PitchBend => BEND,
                CtrlKind::ChannelPressure => PRESSURE,
                CtrlKind::Program => PROGRAM,
                CtrlKind::PolyPressure(_) => continue,
            };
            let at = s.tempo.tick_to_samples(base.saturating_add(c.tick.saturating_add(delay).max(0)), sr);
            if at < until
                && let Some(l) = last.get_mut(slot)
                && at >= l.0
            {
                *l = (at, c.value);
            }
        }
    }
    for (slot, &(at, value)) in last.iter().enumerate() {
        let kind = match slot {
            BEND => CtrlKind::PitchBend,
            PRESSURE => CtrlKind::ChannelPressure,
            PROGRAM => CtrlKind::Program,
            n => CtrlKind::Cc(u8::try_from(n).unwrap_or(0)),
        };
        if at != i64::MIN {
            inst.plugin.midi(0, ctrl_message(kind, value, 0));
            if slot < 128 {
                sent |= 1u128 << slot;
            }
        }
    }
    sent
}

/// Session audio shared with a sample-playing instrument.
struct PoolSample(Arc<SourceAudio>);

impl SampleSource for PoolSample {
    fn sample_rate(&self) -> f32 {
        self.0.buffer.sample_rate as f32
    }
    fn num_channels(&self) -> usize {
        self.0.buffer.channels.len()
    }
    fn channel(&self, ch: usize) -> Option<&[f32]> {
        self.0.channel(ch)
    }
}

/// Hands a strip's instrument the audio of its insert's sample source when it changed (a new
/// sample, a cleared one, or a new instance). Missing media plays nothing.
pub(crate) fn sync_sample(strip: &mut Strip, want: Option<&soundcraft_model::Insert>, s: &Session) {
    if let Some(ins) = want.filter(|i| i.plugin == "zone_sampler") {
        sync_zone_sampler(strip, ins, s);
        return;
    }
    let audio = want.and_then(|i| i.sample).and_then(|id| s.pool.get(id));
    let same = match (strip.sample.as_ref(), audio) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    };
    if same {
        return;
    }
    if let Some(inst) = strip.instrument.as_mut() {
        let shared = audio.map(|a| Arc::new(PoolSample(Arc::clone(a))) as Arc<dyn SampleSource>);
        inst.plugin.set_sample(shared);
    }
    strip.sample = audio.cloned();
}

fn sync_zone_sampler(strip: &mut Strip, ins: &soundcraft_model::Insert, s: &Session) {
    use soundcraft_dsp::{CompiledGroup, CompiledZone, SampleMap, ZoneInstrumentSpec, db_to_gain};
    use std::hash::{Hash, Hasher};

    let mut h = std::collections::hash_map::DefaultHasher::new();
    ins.state.hash(&mut h);
    s.pool.len().hash(&mut h);
    let raw = ins.state_bytes();
    let spec: ZoneInstrumentSpec = raw.as_deref().and_then(|b| serde_json::from_slice(b).ok()).unwrap_or_default();
    for z in &spec.zones {
        if let Some(id) = z.source_id {
            s.pool.get(soundcraft_model::SourceId(id)).map(|a| Arc::as_ptr(a) as usize).hash(&mut h);
        }
    }
    let fp = h.finish().max(1);
    if strip.sample_map_hash == fp {
        return;
    }
    let groups = spec
        .groups
        .iter()
        .map(|g| CompiledGroup {
            key_lo: g.key_lo.min(g.key_hi),
            key_hi: g.key_lo.max(g.key_hi),
            vel_lo: g.vel_lo.min(g.vel_hi),
            vel_hi: g.vel_lo.max(g.vel_hi),
            poly: g.poly,
            exclusive: g.exclusive,
            rr_chain: g.rr_chain,
            keyswitch: g.keyswitch,
            trigger: g.trigger,
            decay_on: g.decay_on,
            decay_ms: g.decay_ms.max(0.0),
            gain: db_to_gain(g.vol_db.clamp(-48.0, 12.0)),
            pan: (f32::from(g.pan) / 64.0).clamp(-1.0, 1.0),
        })
        .collect();
    let mut zones = Vec::with_capacity(spec.zones.len());
    for z in &spec.zones {
        let Some(src_id) = z.source_id else { continue };
        let Some(audio) = s.pool.get(soundcraft_model::SourceId(src_id)) else { continue };
        let len = audio.frames();
        if len == 0 {
            continue;
        }
        let sample_sr = audio.buffer.sample_rate as f32;
        let sample: Arc<dyn SampleSource> = Arc::new(PoolSample(Arc::clone(audio)));
        let start_pct = z.start_pct.clamp(0.0, 99.0);
        let end_pct = z.end_pct.clamp(start_pct + 0.5, 100.0);
        let start_frame = ((start_pct as f64 / 100.0) * len as f64).round() as usize;
        let end_frame = (((end_pct as f64 / 100.0) * len as f64).round() as usize).clamp(start_frame + 1, len);
        let fade_in_frames = (f64::from(z.fade_in_ms.max(0.0)) * f64::from(sample_sr) / 1000.0).max(0.0);
        let fade_out_frames = (f64::from(z.fade_out_ms.max(0.0)) * f64::from(sample_sr) / 1000.0).max(0.0);
        zones.push(CompiledZone {
            sample,
            len,
            sample_sr,
            root_key: f64::from(z.root_key.min(127)),
            offset_st: f64::from(z.coarse) + f64::from(z.fine) / 100.0,
            gain: db_to_gain(z.vol_db.clamp(-48.0, 12.0)),
            pan: (f32::from(z.pan) / 64.0).clamp(-1.0, 1.0),
            scale: (f32::from(z.scale) / 100.0).clamp(-1.0, 1.0),
            group: z.group.filter(|&g| g < spec.groups.len()),
            key_lo: z.key_lo.min(z.key_hi),
            key_hi: z.key_lo.max(z.key_hi),
            vel_lo: z.vel_lo.min(z.vel_hi),
            vel_hi: z.vel_lo.max(z.vel_hi),
            pitch_track: z.pitch_track,
            one_shot: z.one_shot,
            reverse: z.reverse,
            start_frame,
            end_frame,
            fade_in_frames,
            fade_out_frames,
        });
    }
    let script = if spec.script_enabled && !spec.script.trim().is_empty() {
        soundcraft_dsp::plugins::nksp::compile(&spec.script).ok().map(Arc::new)
    } else {
        None
    };
    if let Some(inst) = strip.instrument.as_mut() {
        inst.plugin.set_sample_map(Some(Arc::new(SampleMap {
            groups,
            zones,
            mods: spec.mods,
            phase_invert: spec.phase_invert,
            lr_swap: spec.lr_swap,
            script,
        })));
    }
    strip.sample_map_hash = fp;
}
