//! ZoneSampler: a multi-sample, multi-group instrument sampler (64 voices).
//!
//! Samples are organized into **Zones** (each with its own audio buffer, root key, coarse/fine
//! tune, volume, pan, key range, velocity range, pitch tracking, one-shot, and reverse flags)
//! and optional **Groups** (shared key/velocity ranges, voice polyphony limit, exclusive choke
//! class, key-down vs. key-release triggering with release decay, and group mixer trim).
//!
//! The host compiles a [`ZoneInstrumentSpec`] against the session's audio pool into an
//! `Arc<SampleMap>` and installs it via [`Plugin::set_sample_map`].

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::synth::{Adsr, AdsrRates, Event, EventKind, EventQueue, MAX_EVENTS, Stage};
use crate::params::{Params, lin, log, param_plumbing};
use crate::util::{Smoother, frames_in, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, SampleSource, Unit, db_to_gain};

/// When a group triggers its zones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GroupTrigger {
    #[default]
    KeyDown,
    KeyRelease,
}

/// Serializable definition of one sample group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupSpec {
    pub name: String,
    pub key_lo: u8,
    pub key_hi: u8,
    pub vel_lo: u8,
    pub vel_hi: u8,
    /// 0 = Max (unlimited up to engine voice count), 1..=32 = group voice limit.
    pub poly: u8,
    /// 0 = Off, 1..=16 = exclusive/choke class.
    pub exclusive: u8,
    /// 0 = Off, 1..=8 = Round Robin chain (groups in the same chain cycle 1 -> 2 -> 3 -> 1 per note).
    #[serde(default)]
    pub rr_chain: u8,
    /// Optional keyswitch MIDI note (`0..=127`). When any group has a keyswitch, pressing that key
    /// activates all groups (and linked RR chains) assigned to it and silences all other groups.
    #[serde(default)]
    pub keyswitch: Option<u8>,
    pub trigger: GroupTrigger,
    /// Release-trigger decay enabled.
    pub decay_on: bool,
    /// Release-trigger decay time constant in milliseconds.
    pub decay_ms: f32,
    pub vol_db: f32,
    /// -64..=63 (0 = center).
    pub pan: i8,
}

impl Default for GroupSpec {
    fn default() -> Self {
        Self {
            name: "Group #1".into(),
            key_lo: 0,
            key_hi: 127,
            vel_lo: 0,
            vel_hi: 127,
            poly: 0,
            exclusive: 0,
            rr_chain: 0,
            keyswitch: None,
            trigger: GroupTrigger::KeyDown,
            decay_on: false,
            decay_ms: 1500.0,
            vol_db: 0.0,
            pan: 0,
        }
    }
}

fn default_end_pct() -> f32 {
    100.0
}

/// Modulation source in the ZoneSampler modulation rack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ModSource {
    #[default]
    Velocity,
    LfoSine,
    LfoTri,
    KeyPosition,
    RandomUnipolar,
    RandomBipolar,
    Envelope,
}

impl ModSource {
    pub const ALL: [ModSource; 7] = [
        ModSource::Velocity,
        ModSource::LfoSine,
        ModSource::LfoTri,
        ModSource::KeyPosition,
        ModSource::RandomUnipolar,
        ModSource::RandomBipolar,
        ModSource::Envelope,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ModSource::Velocity => "Velocity",
            ModSource::LfoSine => "LFO (Sine)",
            ModSource::LfoTri => "LFO (Tri)",
            ModSource::KeyPosition => "Key Position",
            ModSource::RandomUnipolar => "Random Unipolar",
            ModSource::RandomBipolar => "Random Bipolar",
            ModSource::Envelope => "Envelope (AHDSR)",
        }
    }
}

/// Modulation destination in the ZoneSampler modulation rack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ModTarget {
    #[default]
    Volume,
    Pitch,
    Cutoff,
    Pan,
}

impl ModTarget {
    pub const ALL: [ModTarget; 4] = [ModTarget::Volume, ModTarget::Pitch, ModTarget::Cutoff, ModTarget::Pan];

    pub fn label(self) -> &'static str {
        match self {
            ModTarget::Volume => "Volume",
            ModTarget::Pitch => "Pitch",
            ModTarget::Cutoff => "Filter Cutoff",
            ModTarget::Pan => "Pan",
        }
    }
}

/// One modulation routing strip (Source -> Amount / Invert -> Target).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ModSlot {
    pub source: ModSource,
    pub target: ModTarget,
    /// Modulation depth in `-1.0..=1.0`.
    pub amount: f32,
    #[serde(default)]
    pub invert: bool,
}

impl Default for ModSlot {
    fn default() -> Self {
        Self { source: ModSource::Velocity, target: ModTarget::Volume, amount: 0.75, invert: false }
    }
}

/// Serializable definition of one mapped sample zone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoneSpec {
    pub name: String,
    pub audio_file: String,
    /// Session audio pool `SourceId.0`, if loaded in the current session.
    pub source_id: Option<u64>,
    /// Original disk path (used when saving/reopening `.scinst` instrument files).
    pub file_path: Option<String>,
    pub root_key: u8,
    pub coarse: i8,
    pub fine: i8,
    pub vol_db: f32,
    /// -64..=63 (0 = center).
    pub pan: i8,
    /// Velocity scaling trim (-100..=100, 0 = neutral).
    pub scale: i8,
    /// Index into `ZoneInstrumentSpec::groups`, or `None` for Ungrouped.
    pub group: Option<usize>,
    pub key_lo: u8,
    pub key_hi: u8,
    pub vel_lo: u8,
    pub vel_hi: u8,
    pub pitch_track: bool,
    pub one_shot: bool,
    pub reverse: bool,
    /// Per-sample fade-in time in milliseconds (`0..=5000`).
    #[serde(default)]
    pub fade_in_ms: f32,
    /// Per-sample fade-out time in milliseconds (`0..=5000`).
    #[serde(default)]
    pub fade_out_ms: f32,
    /// Sample start trim as a percentage (`0..=99`).
    #[serde(default)]
    pub start_pct: f32,
    /// Sample end trim as a percentage (`1..=100`).
    #[serde(default = "default_end_pct")]
    pub end_pct: f32,
}

impl Default for ZoneSpec {
    fn default() -> Self {
        Self {
            name: "Zone #1".into(),
            audio_file: String::new(),
            source_id: None,
            file_path: None,
            root_key: 60,
            coarse: 0,
            fine: 0,
            vol_db: 0.0,
            pan: 0,
            scale: 0,
            group: None,
            key_lo: 0,
            key_hi: 127,
            vel_lo: 0,
            vel_hi: 127,
            pitch_track: true,
            one_shot: false,
            reverse: false,
            fade_in_ms: 0.0,
            fade_out_ms: 0.0,
            start_pct: 0.0,
            end_pct: 100.0,
        }
    }
}

/// Visual widget style for a custom control on the ZoneSampler Performance Wallpaper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum UiControlKind {
    #[default]
    Knob,
    VSlider,
    HSlider,
}

/// A user-placed knob or slider on the ZoneSampler Performance Wallpaper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiControlSpec {
    pub label: String,
    pub kind: UiControlKind,
    /// Target ZoneSampler parameter id (e.g. `"volume"`, `"cutoff"`, `"resonance"`, `"drive"`, `"attack"`, `"release"`, `"pan"`, `"tune"`).
    pub param: String,
    /// Normalized position (`0.0..=1.0`) inside the performance wallpaper canvas.
    pub x: f32,
    pub y: f32,
    /// Diameter (for knobs) or length (for sliders) in logical pixels.
    pub size: f32,
    /// RGB accent color.
    pub color: [u8; 3],
}

/// Complete serializable multi-sample instrument definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoneInstrumentSpec {
    pub name: String,
    pub groups: Vec<GroupSpec>,
    pub zones: Vec<ZoneSpec>,
    #[serde(default)]
    pub mods: Vec<ModSlot>,
    #[serde(default)]
    pub phase_invert: bool,
    #[serde(default)]
    pub lr_swap: bool,
    #[serde(default)]
    pub script: String,
    #[serde(default)]
    pub script_enabled: bool,
    /// Optional custom wallpaper image path (bundled inside `.scinst` ZIP packages on save).
    #[serde(default)]
    pub wallpaper_path: Option<String>,
    /// Drag-and-drop knobs and sliders placed on the Performance View wallpaper.
    #[serde(default)]
    pub ui_controls: Vec<UiControlSpec>,
}

impl Default for ZoneInstrumentSpec {
    fn default() -> Self {
        Self {
            name: "New Instrument".into(),
            groups: Vec::new(),
            zones: Vec::new(),
            mods: vec![ModSlot::default()],
            phase_invert: false,
            lr_swap: false,
            script: String::new(),
            script_enabled: false,
            wallpaper_path: None,
            ui_controls: Vec::new(),
        }
    }
}

/// Compiled group used on the audio thread (zero allocations).
#[derive(Debug, Clone, Copy)]
pub struct CompiledGroup {
    pub key_lo: u8,
    pub key_hi: u8,
    pub vel_lo: u8,
    pub vel_hi: u8,
    pub poly: u8,
    pub exclusive: u8,
    pub rr_chain: u8,
    pub keyswitch: Option<u8>,
    pub trigger: GroupTrigger,
    pub decay_on: bool,
    pub decay_ms: f32,
    pub gain: f32,
    pub pan: f32,
}

/// Compiled zone with its resolved `SampleSource`, ready for realtime playback.
pub struct CompiledZone {
    pub sample: Arc<dyn SampleSource>,
    pub len: usize,
    pub sample_sr: f32,
    pub root_key: f64,
    pub offset_st: f64,
    pub gain: f32,
    pub pan: f32,
    pub scale: f32,
    pub group: Option<usize>,
    pub key_lo: u8,
    pub key_hi: u8,
    pub vel_lo: u8,
    pub vel_hi: u8,
    pub pitch_track: bool,
    pub one_shot: bool,
    pub reverse: bool,
    pub start_frame: usize,
    pub end_frame: usize,
    pub fade_in_frames: f64,
    pub fade_out_frames: f64,
}

/// Immutable compiled instrument map swapped into [`ZoneSampler`] via [`Plugin::set_sample_map`].
#[derive(Default)]
pub struct SampleMap {
    pub groups: Vec<CompiledGroup>,
    pub zones: Vec<CompiledZone>,
    pub mods: Vec<ModSlot>,
    pub phase_invert: bool,
    pub lr_swap: bool,
    pub script: Option<Arc<super::nksp::NkspProgram>>,
}

const VOLUME: usize = 0;
const TUNE: usize = 1;
const FINE: usize = 2;
const CUTOFF: usize = 3;
const RESONANCE: usize = 4;
const DRIVE: usize = 5;
const ATTACK: usize = 6;
const DECAY: usize = 7;
const SUSTAIN: usize = 8;
const RELEASE: usize = 9;
const VEL_SENS: usize = 10;
const PAN: usize = 11;
const HOLD: usize = 12;
const ENV_CURVE: usize = 13;
const LFO_RATE: usize = 14;

static ZONE_SAMPLER_PARAMS: [ParamInfo; 15] = [
    lin("volume", "Volume", -48.0, 12.0, 0.0, Unit::Db),
    lin("tune", "Tune", -24.0, 24.0, 0.0, Unit::Semitones),
    lin("fine", "Fine Tune", -50.0, 50.0, 0.0, Unit::Cents),
    log("cutoff", "Filter Cutoff", 20.0, 20000.0, 20000.0, Unit::Hz),
    lin("resonance", "Resonance", 0.0, 100.0, 0.0, Unit::Percent),
    lin("drive", "Drive", 0.0, 100.0, 0.0, Unit::Percent),
    log("attack", "Attack", 0.1, 5000.0, 1.0, Unit::Ms),
    log("decay", "Decay", 1.0, 10000.0, 300.0, Unit::Ms),
    lin("sustain", "Sustain", 0.0, 100.0, 100.0, Unit::Percent),
    log("release", "Release", 1.0, 10000.0, 120.0, Unit::Ms),
    lin("vel_sens", "Velocity Sens", 0.0, 100.0, 75.0, Unit::Percent),
    lin("pan", "Pan", -100.0, 100.0, 0.0, Unit::Percent),
    lin("hold", "Hold", 0.0, 2000.0, 0.0, Unit::Ms),
    lin("env_curve", "Env Curve", -100.0, 100.0, 0.0, Unit::Percent),
    log("lfo_rate", "LFO Rate", 0.05, 20.0, 2.5, Unit::Hz),
];

pub static ZONE_SAMPLER_INFO: PluginInfo = PluginInfo {
    id: "zone_sampler",
    name: "ZoneSampler",
    short_name: "ZoneSmpl",
    category: Category::Instrument,
    params: &ZONE_SAMPLER_PARAMS,
    is_instrument: true,
    audiosuite: false,
};

const VOICES: usize = 64;
const MAX_STEP: f64 = 256.0;

#[derive(Debug, Clone, Copy)]
struct Voice {
    zone_idx: usize,
    group_idx: Option<usize>,
    exclusive: u8,
    note: u8,
    held: bool,
    one_shot: bool,
    reverse: bool,
    gain_l: f32,
    gain_r: f32,
    pos: f64,
    step: f64,
    age: u64,
    hold_left: usize,
    env: Adsr,
}

impl Voice {
    const fn new() -> Self {
        Self {
            zone_idx: 0,
            group_idx: None,
            exclusive: 0,
            note: 0,
            held: false,
            one_shot: false,
            reverse: false,
            gain_l: 0.0,
            gain_r: 0.0,
            pos: 0.0,
            step: 1.0,
            age: 0,
            hold_left: 0,
            env: Adsr::new(),
        }
    }

    fn active(&self) -> bool {
        self.env.stage != Stage::Idle
    }

    fn stop(&mut self) {
        *self = Voice::new();
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Svf {
    ic1eq: f32,
    ic2eq: f32,
}

impl Svf {
    fn reset(&mut self) {
        self.ic1eq = 0.0;
        self.ic2eq = 0.0;
    }

    #[inline]
    fn lp(&mut self, v0: f32, g: f32, k: f32) -> f32 {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = v0 - self.ic2eq;
        let v1 = a1 * self.ic1eq + a2 * v3;
        let v2 = self.ic2eq + a2 * self.ic1eq + a3 * v3;
        self.ic1eq = 2.0 * v1 - self.ic1eq;
        self.ic2eq = 2.0 * v2 - self.ic2eq;
        v2
    }
}

#[inline]
fn hermite(x: &[f32], pos: f64) -> f32 {
    if pos < 0.0 {
        return 0.0;
    }
    let i = pos as usize;
    let t = (pos - i as f64) as f32;
    let at = |k: usize| x.get(k).copied().unwrap_or(0.0);
    let x0 = at(i);
    if t == 0.0 {
        return if x0.is_finite() { x0 } else { 0.0 };
    }
    let xm1 = at(i.saturating_sub(1));
    let x1 = at(i.saturating_add(1));
    let x2 = at(i.saturating_add(2));
    let c1 = 0.5 * (x1 - xm1);
    let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
    let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
    let y = ((c3 * t + c2) * t + c1) * t + x0;
    if y.is_finite() { y } else { 0.0 }
}

/// Multi-zone, multi-group polyphonic sampler.
pub struct ZoneSampler {
    p: Params,
    sr: f32,
    ch: usize,
    map: Option<Arc<SampleMap>>,
    voices: [Voice; VOICES],
    events: EventQueue,
    rates: AdsrRates,
    level: Smoother,
    filter_l: Svf,
    filter_r: Svf,
    clock: u64,
    key_down_clock: [u64; 128],
    key_down_vel: [u8; 128],
    /// Per-chain (1..=8), per-MIDI-note Round Robin step counter.
    rr_counter: [[u8; 128]; 8],
    /// Currently active keyswitch MIDI note (when the instrument defines keyswitches).
    active_keyswitch: Option<u8>,
    lfo_phase: f32,
    rng: u32,
    nksp: super::nksp::NkspRuntime,
}

impl Default for ZoneSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl ZoneSampler {
    pub fn new() -> Self {
        let mut s = Self {
            p: Params::new(&ZONE_SAMPLER_PARAMS),
            sr: 48_000.0,
            ch: 0,
            map: None,
            voices: [Voice::new(); VOICES],
            events: EventQueue::new(),
            rates: AdsrRates::default(),
            level: Smoother::new(1.0),
            filter_l: Svf::default(),
            filter_r: Svf::default(),
            clock: 0,
            key_down_clock: [0; 128],
            key_down_vel: [0; 128],
            rr_counter: [[0; 128]; 8],
            active_keyswitch: None,
            lfo_phase: 0.0,
            rng: 0x5EED_1234,
            nksp: super::nksp::NkspRuntime::new(),
        };
        s.update();
        s
    }

    fn val(&self, idx: usize) -> f32 {
        self.p.v(idx)
    }

    fn update(&mut self) {
        let ov = &self.nksp.overrides;
        self.rates = AdsrRates::new(
            ov.attack_ms.unwrap_or_else(|| self.val(ATTACK)),
            ov.decay_ms.unwrap_or_else(|| self.val(DECAY)),
            (ov.sustain_pct.unwrap_or_else(|| self.val(SUSTAIN)) / 100.0).clamp(0.0, 1.0),
            ov.release_ms.unwrap_or_else(|| self.val(RELEASE)),
            self.sr,
        );
        self.level.set(db_to_gain(ov.volume_db.unwrap_or_else(|| self.val(VOLUME))));
    }

    fn alloc_voice(&mut self, group_idx: Option<usize>, group_poly: u8) -> usize {
        // Enforce per-group polyphony if set.
        if let (Some(g), true) = (group_idx, group_poly > 0) {
            let mut count = 0usize;
            let mut oldest_idx = None;
            let mut oldest_age = u64::MAX;
            for (i, v) in self.voices.iter().enumerate() {
                if v.active() && v.group_idx == Some(g) {
                    count += 1;
                    if v.age < oldest_age {
                        oldest_age = v.age;
                        oldest_idx = Some(i);
                    }
                }
            }
            if count >= usize::from(group_poly)
                && let Some(idx) = oldest_idx
            {
                return idx;
            }
        }
        // Prefer an idle slot.
        if let Some(i) = self.voices.iter().position(|v| !v.active()) {
            return i;
        }
        // Otherwise steal the oldest releasing voice, or oldest active voice.
        let mut best = 0;
        let mut best_rel = false;
        let mut best_age = u64::MAX;
        for (i, v) in self.voices.iter().enumerate() {
            let rel = v.env.stage == Stage::Release;
            if (rel && !best_rel) || (rel == best_rel && v.age < best_age) {
                best = i;
                best_rel = rel;
                best_age = v.age;
            }
        }
        best
    }

    fn next_rand_uni(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.rng >> 8) as f32 / ((1u32 << 24) as f32)
    }

    fn trigger_zone(&mut self, zone_idx: usize, note: u8, velocity: u8, release_atten: f32) {
        let (len, sample_sr, z_group, z_root, z_offset, z_gain, z_pan, z_scale, z_pitch_track, z_one_shot, z_reverse, z_start, z_end, grp) = {
            let Some(map) = self.map.as_ref() else { return };
            let Some(z) = map.zones.get(zone_idx) else { return };
            if z.len == 0 || z.sample_sr <= 0.0 {
                return;
            }
            let grp = z.group.and_then(|g| map.groups.get(g)).copied();
            let s = self
                .nksp
                .overrides
                .start_pct
                .map_or(z.start_frame, |pct| ((pct as f64 / 100.0) * z.len as f64).round() as usize)
                .min(z.len.saturating_sub(1));
            let e = self.nksp.overrides.end_pct.map_or(z.end_frame, |pct| ((pct as f64 / 100.0) * z.len as f64).round() as usize).clamp(s + 1, z.len);
            (z.len, z.sample_sr, z.group, z.root_key, z.offset_st, z.gain, z.pan, z.scale, z.pitch_track, z.one_shot, z.reverse, s, e, grp)
        };
        let _ = len;
        let exclusive = grp.map_or(0, |g| g.exclusive);
        let group_poly = grp.map_or(0, |g| g.poly);
        let grp_gain = grp.map_or(1.0, |g| g.gain);
        let grp_pan = grp.map_or(0.0, |g| g.pan);

        // Choke any voices sharing the same exclusive class.
        if exclusive > 0 {
            for v in &mut self.voices {
                if v.active() && v.exclusive == exclusive {
                    v.env.gate_off();
                    v.held = false;
                }
            }
        }

        let vel_norm = (f32::from(velocity.max(1)) / 127.0).clamp(0.0, 1.0);
        let key_norm = (f32::from(note) / 127.0) * 2.0 - 1.0;
        let rand_uni = self.next_rand_uni();
        let rand_bi = rand_uni * 2.0 - 1.0;

        // Evaluate per-note modulation slots (Velocity, KeyPosition, RandomUnipolar, RandomBipolar).
        let mut mod_vol_add = 0.0f32;
        let mut mod_pitch_st = 0.0f64;
        let mut mod_pan_add = 0.0f32;
        let mut has_vel_mod = false;
        if let Some(map) = self.map.as_ref() {
            for (mi, m) in map.mods.iter().enumerate() {
                let src = match m.source {
                    ModSource::Velocity => {
                        if m.target == ModTarget::Volume {
                            has_vel_mod = true;
                        }
                        vel_norm
                    }
                    ModSource::KeyPosition => key_norm,
                    ModSource::RandomUnipolar => rand_uni,
                    ModSource::RandomBipolar => rand_bi,
                    ModSource::LfoSine | ModSource::LfoTri | ModSource::Envelope => continue,
                };
                let raw_amt = self.nksp.overrides.mod_amount.get(mi).and_then(|o| *o).unwrap_or(m.amount);
                let amt = raw_amt.clamp(-1.0, 1.0) * if m.invert { -1.0 } else { 1.0 };
                match m.target {
                    ModTarget::Volume => {
                        if m.source == ModSource::Velocity {
                            let s = amt.abs().clamp(0.0, 1.0);
                            let v = if amt >= 0.0 { vel_norm } else { 1.0 - vel_norm };
                            mod_vol_add += (1.0 - s) + s * v - 1.0;
                        } else {
                            mod_vol_add += src * amt * 0.5;
                        }
                    }
                    ModTarget::Pitch => mod_pitch_st += f64::from(src * amt * 12.0),
                    ModTarget::Pan => mod_pan_add += src * amt,
                    ModTarget::Cutoff => {}
                }
            }
        }

        let global_st = f64::from(self.val(TUNE)) + f64::from(self.val(FINE)) / 100.0 + mod_pitch_st;
        let semi = if z_pitch_track { (f64::from(note) - z_root) + z_offset + global_st } else { z_offset + global_st };
        let ratio = 2.0f64.powf(semi / 12.0);
        let step = ((f64::from(sample_sr) / f64::from(self.sr)) * ratio).clamp(1e-4, MAX_STEP);

        let vel_gain = if has_vel_mod {
            (1.0 + mod_vol_add).clamp(0.02, 2.0)
        } else {
            let sens = (self.val(VEL_SENS) / 100.0 + z_scale * 0.5).clamp(0.0, 1.0);
            (((1.0 - sens) + sens * vel_norm) * (1.0 + mod_vol_add)).clamp(0.02, 2.0)
        };
        let total_gain = z_gain * grp_gain * vel_gain * release_atten;

        let global_pan = (self.nksp.overrides.pan.unwrap_or_else(|| self.val(PAN)) / 100.0).clamp(-1.0, 1.0);
        let pan = (z_pan + grp_pan + global_pan + mod_pan_add).clamp(-1.0, 1.0);
        let angle = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
        let gain_l = total_gain * angle.cos();
        let gain_r = total_gain * angle.sin();

        let start_pos = if z_reverse { (z_end - 1) as f64 } else { z_start as f64 };
        let slot = self.alloc_voice(z_group, group_poly);
        self.clock = self.clock.wrapping_add(1);
        let mut env = Adsr::new();
        env.gate_on();
        let hold_ms = self.nksp.overrides.hold_ms.unwrap_or_else(|| self.val(HOLD));
        self.voices[slot] = Voice {
            zone_idx,
            group_idx: z_group,
            exclusive,
            note,
            held: !z_one_shot,
            one_shot: z_one_shot,
            reverse: z_reverse,
            gain_l,
            gain_r,
            pos: start_pos,
            step,
            age: self.clock,
            hold_left: (hold_ms.max(0.0) * self.sr / 1000.0) as usize,
            env,
        };
    }

    fn handle_note_on(&mut self, note: u8, velocity: u8) {
        if velocity == 0 {
            self.handle_note_off(note);
            return;
        }
        let n_idx = usize::from(note & 0x7F);
        self.key_down_clock[n_idx] = self.clock;
        self.key_down_vel[n_idx] = velocity;

        if let Some(prog) = self.map.as_ref().and_then(|m| m.script.as_ref()).cloned() {
            self.nksp.run_note(&prog, note, velocity);
            self.update();
            if let Some(ks) = self.nksp.overrides.keyswitch {
                self.active_keyswitch = Some(ks);
            }
            if self.nksp.overrides.ignore_note {
                return;
            }
        }

        // If this note is a configured keyswitch, switch articulation silently and return.
        let (is_ks_note, has_keyswitches) = self.map.as_ref().map_or((false, false), |map| {
            let is_ks = map.groups.iter().any(|g| g.keyswitch == Some(note));
            let any_ks = map.groups.iter().any(|g| g.keyswitch.is_some());
            (is_ks, any_ks)
        });
        if is_ks_note {
            self.active_keyswitch = Some(note);
            self.nksp.overrides.keyswitch = Some(note);
            return;
        }
        let active_ks = self.active_keyswitch;

        // Resolve which group fires for each active Round Robin chain (1..=8) on this note.
        let mut rr_selected: [Option<usize>; 8] = [None; 8];
        if let Some(map) = self.map.as_ref() {
            for (chain_idx, slot) in rr_selected.iter_mut().enumerate() {
                let chain_id = (chain_idx + 1) as u8;
                let mut candidates = [0usize; 32];
                let mut count = 0usize;
                for (gi, g) in map.groups.iter().enumerate() {
                    let ks_ok = !has_keyswitches || g.keyswitch == active_ks;
                    if !ks_ok
                        || g.rr_chain != chain_id
                        || g.trigger != GroupTrigger::KeyDown
                        || note < g.key_lo
                        || note > g.key_hi
                        || velocity < g.vel_lo
                        || velocity > g.vel_hi
                    {
                        continue;
                    }
                    let has_zone = map
                        .zones
                        .iter()
                        .any(|z| z.group == Some(gi) && note >= z.key_lo && note <= z.key_hi && velocity >= z.vel_lo && velocity <= z.vel_hi);
                    if has_zone && count < candidates.len() {
                        candidates[count] = gi;
                        count += 1;
                    }
                }
                if count > 0 {
                    let pos = usize::from(self.rr_counter[chain_idx][n_idx]) % count;
                    *slot = Some(candidates[pos]);
                    self.rr_counter[chain_idx][n_idx] = ((pos + 1) % count) as u8;
                }
            }
        }

        let zone_count = self.map.as_ref().map_or(0, |m| m.zones.len());
        for zi in 0..zone_count {
            let matches = {
                let Some(map) = self.map.as_ref() else { break };
                let z = &map.zones[zi];
                let z_ok = note >= z.key_lo && note <= z.key_hi && velocity >= z.vel_lo && velocity <= z.vel_hi;
                if !z_ok {
                    false
                } else if let Some(gi) = z.group
                    && let Some(g) = map.groups.get(gi)
                {
                    let ks_ok = !has_keyswitches || g.keyswitch == active_ks;
                    let rr_ok = if g.rr_chain >= 1 && g.rr_chain <= 8 { rr_selected[usize::from(g.rr_chain - 1)] == Some(gi) } else { true };
                    ks_ok
                        && rr_ok
                        && g.trigger == GroupTrigger::KeyDown
                        && note >= g.key_lo
                        && note <= g.key_hi
                        && velocity >= g.vel_lo
                        && velocity <= g.vel_hi
                } else {
                    !has_keyswitches
                }
            };
            if matches {
                self.trigger_zone(zi, note, velocity, 1.0);
            }
        }
    }

    fn handle_note_off(&mut self, note: u8) {
        for v in &mut self.voices {
            if v.active() && v.held && v.note == note && !v.one_shot {
                v.held = false;
                v.env.gate_off();
            }
        }
        let n_idx = usize::from(note & 0x7F);
        let down_vel = self.key_down_vel[n_idx];
        if down_vel == 0 {
            return;
        }
        let held_samples = self.clock.saturating_sub(self.key_down_clock[n_idx]);
        let held_ms = (held_samples as f32) * 1000.0 / self.sr.max(1.0);
        self.key_down_vel[n_idx] = 0;

        if let Some(prog) = self.map.as_ref().and_then(|m| m.script.as_ref()).cloned() {
            self.nksp.run_release(&prog, note, down_vel);
            self.update();
            if let Some(ks) = self.nksp.overrides.keyswitch {
                self.active_keyswitch = Some(ks);
            }
        }

        let (is_ks_note, has_keyswitches) = self.map.as_ref().map_or((false, false), |map| {
            let is_ks = map.groups.iter().any(|g| g.keyswitch == Some(note));
            let any_ks = map.groups.iter().any(|g| g.keyswitch.is_some());
            (is_ks, any_ks)
        });
        if is_ks_note {
            return;
        }
        let active_ks = self.active_keyswitch;

        let zone_count = self.map.as_ref().map_or(0, |m| m.zones.len());
        for zi in 0..zone_count {
            let trigger_atten = {
                let Some(map) = self.map.as_ref() else { break };
                let z = &map.zones[zi];
                let z_ok = note >= z.key_lo && note <= z.key_hi && down_vel >= z.vel_lo && down_vel <= z.vel_hi;
                if !z_ok {
                    None
                } else if let Some(g) = z.group.and_then(|gi| map.groups.get(gi)) {
                    let ks_ok = !has_keyswitches || g.keyswitch == active_ks;
                    if ks_ok
                        && g.trigger == GroupTrigger::KeyRelease
                        && note >= g.key_lo
                        && note <= g.key_hi
                        && down_vel >= g.vel_lo
                        && down_vel <= g.vel_hi
                    {
                        let atten = if g.decay_on && g.decay_ms > 0.0 { (-held_ms / g.decay_ms).exp().clamp(0.0, 1.0) } else { 1.0 };
                        Some(atten)
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if let Some(atten) = trigger_atten
                && atten > 1e-4
            {
                self.trigger_zone(zi, note, down_vel, atten);
            }
        }
    }
}

/// Smooth cosine fade-in and fade-out gain across `[start_f, end_f]`.
#[inline]
fn sample_fade_gain(pos: f64, start_f: f64, end_f: f64, fade_in_f: f64, fade_out_f: f64, reverse: bool) -> f32 {
    let from_start = if reverse { (end_f - 1.0 - pos).max(0.0) } else { (pos - start_f).max(0.0) };
    let to_end = if reverse { (pos - start_f).max(0.0) } else { (end_f - 1.0 - pos).max(0.0) };
    let mut g = 1.0f32;
    if fade_in_f > 1.0 && from_start < fade_in_f {
        let t = (from_start / fade_in_f).clamp(0.0, 1.0) as f32;
        g *= 0.5 - 0.5 * (t * std::f32::consts::PI).cos();
    }
    if fade_out_f > 1.0 && to_end < fade_out_f {
        let t = (to_end / fade_out_f).clamp(0.0, 1.0) as f32;
        g *= 0.5 - 0.5 * (t * std::f32::consts::PI).cos();
    }
    g
}

#[inline]
fn shape_curve(x: f32, curve_pct: f32) -> f32 {
    if curve_pct.abs() < 0.5 {
        return x;
    }
    let exp = 2.0f32.powf((-curve_pct / 100.0) * 1.5);
    x.clamp(0.0, 1.0).powf(exp)
}

impl Plugin for ZoneSampler {
    param_plumbing!(ZONE_SAMPLER_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.level.set_time(10.0, self.sr);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        for v in &mut self.voices {
            v.stop();
        }
        self.events.clear();
        self.filter_l.reset();
        self.filter_r.reset();
        self.key_down_vel.fill(0);
    }

    fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        self.events.push(offset, EventKind::On(note, velocity));
    }

    fn note_off(&mut self, offset: usize, note: u8) {
        self.events.push(offset, EventKind::Off(note));
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            if v.active() {
                v.held = false;
                v.env.gate_off();
            }
        }
    }

    fn midi(&mut self, _offset: usize, msg: [u8; 3]) {
        if (msg[0] & 0xF0) == 0xB0
            && let Some(prog) = self.map.as_ref().and_then(|m| m.script.as_ref()).cloned()
        {
            self.nksp.run_controller(&prog, msg[1] & 0x7F, msg[2] & 0x7F);
            self.update();
            if let Some(ks) = self.nksp.overrides.keyswitch {
                self.active_keyswitch = Some(ks);
            }
        }
    }

    fn set_sample_map(&mut self, map: Option<Arc<SampleMap>>) -> bool {
        for v in &mut self.voices {
            v.stop();
        }
        self.nksp.reset();
        if let Some(prog) = map.as_ref().and_then(|m| m.script.as_ref()) {
            self.nksp.run_init(prog);
        }
        let lowest_ks = map.as_ref().and_then(|m| m.groups.iter().filter_map(|g| g.keyswitch).min());
        self.active_keyswitch = self.nksp.overrides.keyswitch.or(lowest_ks);
        self.map = map;
        self.update();
        true
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len());
        let frames = frames_in(io, frames, ch);
        if frames == 0 {
            self.events.clear();
            return;
        }
        for b in io.iter_mut().take(ch) {
            b[..frames].fill(0.0);
        }
        if self.map.is_none() {
            self.events.clear();
            return;
        }

        let mut evs = [Event { offset: 0, kind: EventKind::Off(0) }; MAX_EVENTS];
        let ev_count = {
            let sorted = self.events.sorted();
            for (d, s) in evs.iter_mut().zip(sorted) {
                *d = *s;
            }
            sorted.len().min(MAX_EVENTS)
        };
        self.events.clear();
        let mut ev_idx = 0usize;

        for i in 0..frames {
            while ev_idx < ev_count && evs[ev_idx].offset <= i {
                match evs[ev_idx].kind {
                    EventKind::On(note, velocity) => self.handle_note_on(note, velocity),
                    EventKind::Off(note) => self.handle_note_off(note),
                    EventKind::AllOff => self.all_notes_off(),
                    EventKind::Sustain(_) | EventKind::Bend(_) | EventKind::ResetControllers => {}
                }
                ev_idx += 1;
            }
            let ov = self.nksp.overrides;
            let base_cutoff = ov.cutoff_hz.unwrap_or_else(|| self.val(CUTOFF)).clamp(20.0, (self.sr * 0.45).min(20_000.0));
            let reso = (ov.resonance_pct.unwrap_or_else(|| self.val(RESONANCE)) / 100.0).clamp(0.0, 0.96);
            let drive = (ov.drive_pct.unwrap_or_else(|| self.val(DRIVE)) / 100.0).clamp(0.0, 1.0);
            let curve_pct = ov.curve_pct.unwrap_or_else(|| self.val(ENV_CURVE));
            let lfo_inc = ov.lfo_rate_hz.unwrap_or_else(|| self.val(LFO_RATE)).clamp(0.05, 20.0) / self.sr;
            let k = 2.0 - 1.92 * reso;
            let drive_gain = 1.0 + drive * 3.5;

            self.clock = self.clock.wrapping_add(1);
            self.lfo_phase = (self.lfo_phase + lfo_inc).fract();
            let lfo_sin = (self.lfo_phase * std::f32::consts::TAU).sin();
            let lfo_tri = 1.0 - 4.0 * (self.lfo_phase - 0.5).abs();

            // Compute continuous LFO/Envelope modulation amounts for this sample.
            let mut lfo_vol = 0.0f32;
            let mut lfo_pitch_st = 0.0f64;
            let mut lfo_cut = 0.0f32;
            let mut env_cut = 0.0f32;
            let mut lfo_pan = 0.0f32;
            let mut phase_inv = false;
            let mut lr_swap = false;
            if let Some(map) = self.map.as_ref() {
                phase_inv = map.phase_invert;
                lr_swap = map.lr_swap;
                for (mi, m) in map.mods.iter().enumerate() {
                    let raw_amt = ov.mod_amount.get(mi).and_then(|o| *o).unwrap_or(m.amount);
                    let amt = raw_amt.clamp(-1.0, 1.0) * if m.invert { -1.0 } else { 1.0 };
                    let s = match m.source {
                        ModSource::LfoSine => lfo_sin,
                        ModSource::LfoTri => lfo_tri,
                        ModSource::Envelope => {
                            if m.target == ModTarget::Cutoff {
                                env_cut += amt;
                            }
                            continue;
                        }
                        _ => continue,
                    };
                    match m.target {
                        ModTarget::Volume => lfo_vol += s * amt * 0.5,
                        ModTarget::Pitch => lfo_pitch_st += f64::from(s * amt * 2.0),
                        ModTarget::Cutoff => lfo_cut += s * amt,
                        ModTarget::Pan => lfo_pan += s * amt,
                    }
                }
            }
            let pitch_mul = if lfo_pitch_st.abs() > 1e-5 { 2.0f64.powf(lfo_pitch_st / 12.0) } else { 1.0 };

            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;
            let mut max_env = 0.0f32;
            if let Some(map) = self.map.as_ref() {
                for v in &mut self.voices {
                    if !v.active() {
                        continue;
                    }
                    let Some(z) = map.zones.get(v.zone_idx) else {
                        v.stop();
                        continue;
                    };
                    let start_u =
                        ov.start_pct.map_or(z.start_frame, |pct| ((pct as f64 / 100.0) * z.len as f64).round() as usize).min(z.len.saturating_sub(1));
                    let end_u =
                        ov.end_pct.map_or(z.end_frame, |pct| ((pct as f64 / 100.0) * z.len as f64).round() as usize).clamp(start_u + 1, z.len);
                    let start_f = start_u as f64;
                    let end_f = end_u as f64;
                    if v.pos < start_f || v.pos >= end_f {
                        v.stop();
                        continue;
                    }
                    let raw_env = if v.env.stage == Stage::Decay && v.hold_left > 0 {
                        v.hold_left -= 1;
                        1.0
                    } else {
                        v.env.next(&self.rates)
                    };
                    if !v.active() {
                        continue;
                    }
                    let env = shape_curve(raw_env, curve_pct);
                    if env > max_env {
                        max_env = env;
                    }
                    let fi_f = ov.fade_in_ms.map_or(z.fade_in_frames, |ms| f64::from(ms) * f64::from(z.sample_sr) / 1000.0);
                    let fo_f = ov.fade_out_ms.map_or(z.fade_out_frames, |ms| f64::from(ms) * f64::from(z.sample_sr) / 1000.0);
                    let fade = sample_fade_gain(v.pos, start_f, end_f, fi_f, fo_f, v.reverse);
                    let ch0 = z.sample.channel(0).unwrap_or(&[]);
                    let s_l = hermite(ch0, v.pos);
                    let s_r = if z.sample.num_channels() >= 2 { hermite(z.sample.channel(1).unwrap_or(ch0), v.pos) } else { s_l };
                    let w = env * fade;
                    sum_l += s_l * w * v.gain_l;
                    sum_r += s_r * w * v.gain_r;
                    let step = v.step * pitch_mul;
                    if v.reverse {
                        v.pos -= step;
                    } else {
                        v.pos += step;
                    }
                }
            }

            let cut_mod = (lfo_cut + env_cut * max_env).clamp(-3.0, 3.0);
            let cutoff = (base_cutoff * 2.0f32.powf(cut_mod * 2.5)).clamp(20.0, (self.sr * 0.45).min(20_000.0));
            let use_filter = cutoff < 19_500.0 || reso > 0.01 || drive > 0.01;
            if use_filter {
                let g = (std::f32::consts::PI * cutoff / self.sr).tan();
                if drive > 0.01 {
                    sum_l = (sum_l * drive_gain).tanh();
                    sum_r = (sum_r * drive_gain).tanh();
                }
                sum_l = self.filter_l.lp(sum_l, g, k);
                sum_r = self.filter_r.lp(sum_r, g, k);
            }

            let gain = self.level.next() * (1.0 + lfo_vol).clamp(0.0, 2.0) * if phase_inv { -1.0 } else { 1.0 };
            let (mut out_l, mut out_r) = (sum_l * gain, sum_r * gain);
            if lfo_pan.abs() > 1e-4 {
                let p = lfo_pan.clamp(-1.0, 1.0);
                out_l *= (1.0 - p).min(1.0);
                out_r *= (1.0 + p).min(1.0);
            }
            if lr_swap {
                std::mem::swap(&mut out_l, &mut out_r);
            }
            if let [l, r, ..] = io
                && ch >= 2
            {
                l[i] = out_l;
                r[i] = out_r;
            } else if let [m, ..] = io
                && ch == 1
            {
                m[i] = 0.5 * (out_l + out_r);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SampleBuffer;

    fn sine_sample(freq: f32, frames: usize) -> Arc<dyn SampleSource> {
        let ch: Vec<f32> = (0..frames).map(|i| (std::f32::consts::TAU * freq * i as f32 / 48_000.0).sin() * 0.8).collect();
        Arc::new(SampleBuffer { sample_rate: 48_000.0, channels: vec![ch.clone(), ch] })
    }

    fn dc_sample(val: f32, frames: usize) -> Arc<dyn SampleSource> {
        Arc::new(SampleBuffer { sample_rate: 48_000.0, channels: vec![vec![val; frames], vec![val; frames]] })
    }

    #[test]
    fn zone_sampler_maps_keys_and_velocities() {
        let mut zs = ZoneSampler::new();
        zs.prepare(48_000.0, 256, 2);
        let map = SampleMap {
            groups: vec![
                CompiledGroup {
                    key_lo: 0,
                    key_hi: 127,
                    vel_lo: 1,
                    vel_hi: 64,
                    poly: 0,
                    exclusive: 0,
                    rr_chain: 0,
                    keyswitch: None,
                    trigger: GroupTrigger::KeyDown,
                    decay_on: false,
                    decay_ms: 0.0,
                    gain: 1.0,
                    pan: 0.0,
                },
                CompiledGroup {
                    key_lo: 0,
                    key_hi: 127,
                    vel_lo: 65,
                    vel_hi: 127,
                    poly: 0,
                    exclusive: 0,
                    rr_chain: 0,
                    keyswitch: None,
                    trigger: GroupTrigger::KeyDown,
                    decay_on: false,
                    decay_ms: 0.0,
                    gain: 1.0,
                    pan: 0.0,
                },
            ],
            zones: vec![
                CompiledZone {
                    sample: dc_sample(0.25, 4096),
                    len: 4096,
                    sample_sr: 48_000.0,
                    root_key: 60.0,
                    offset_st: 0.0,
                    gain: 1.0,
                    pan: 0.0,
                    scale: 0.0,
                    group: Some(0),
                    key_lo: 48,
                    key_hi: 59,
                    vel_lo: 0,
                    vel_hi: 127,
                    pitch_track: false,
                    one_shot: true,
                    reverse: false,
                    start_frame: 0,
                    end_frame: 4096,
                    fade_in_frames: 0.0,
                    fade_out_frames: 0.0,
                },
                CompiledZone {
                    sample: dc_sample(0.9, 4096),
                    len: 4096,
                    sample_sr: 48_000.0,
                    root_key: 60.0,
                    offset_st: 0.0,
                    gain: 1.0,
                    pan: 0.0,
                    scale: 0.0,
                    group: Some(1),
                    key_lo: 60,
                    key_hi: 72,
                    vel_lo: 0,
                    vel_hi: 127,
                    pitch_track: false,
                    one_shot: true,
                    reverse: false,
                    start_frame: 0,
                    end_frame: 4096,
                    fade_in_frames: 0.0,
                    fade_out_frames: 0.0,
                },
            ],
            ..SampleMap::default()
        };
        assert!(zs.set_sample_map(Some(Arc::new(map))));

        // Note 60 at velocity 40 does not match group 1 (vel 65..=127) -> silent.
        zs.note_on(0, 60, 40);
        let mut io = vec![vec![0.0; 256], vec![0.0; 256]];
        zs.process(&mut io, 256);
        assert!(io[0].iter().all(|&x| x.abs() < 1e-6));

        // Note 60 at velocity 120 matches zone 1 / group 1 -> audible.
        zs.note_on(0, 60, 120);
        zs.process(&mut io, 256);
        let peak = io[0].iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(peak > 0.2, "expected audible output, got peak {peak}");
    }

    #[test]
    fn zone_sampler_key_release_and_exclusive_choke() {
        let mut zs = ZoneSampler::new();
        zs.prepare(48_000.0, 256, 2);
        let map = SampleMap {
            groups: vec![CompiledGroup {
                key_lo: 0,
                key_hi: 127,
                vel_lo: 0,
                vel_hi: 127,
                poly: 0,
                exclusive: 1,
                rr_chain: 0,
                keyswitch: None,
                trigger: GroupTrigger::KeyRelease,
                decay_on: true,
                decay_ms: 1500.0,
                gain: 1.0,
                pan: 0.0,
            }],
            zones: vec![CompiledZone {
                sample: sine_sample(440.0, 4096),
                len: 4096,
                sample_sr: 48_000.0,
                root_key: 60.0,
                offset_st: 0.0,
                gain: 1.0,
                pan: 0.0,
                scale: 0.0,
                group: Some(0),
                key_lo: 0,
                key_hi: 127,
                vel_lo: 0,
                vel_hi: 127,
                pitch_track: true,
                one_shot: true,
                reverse: false,
                start_frame: 0,
                end_frame: 4096,
                fade_in_frames: 0.0,
                fade_out_frames: 0.0,
            }],
            ..SampleMap::default()
        };
        zs.set_sample_map(Some(Arc::new(map)));

        // KeyDown should be silent (group is KeyRelease only).
        zs.note_on(0, 60, 100);
        let mut io = vec![vec![0.0; 256], vec![0.0; 256]];
        zs.process(&mut io, 256);
        assert!(io[0].iter().all(|&x| x.abs() < 1e-6));

        // KeyRelease should trigger the release sample!
        zs.note_off(0, 60);
        zs.process(&mut io, 256);
        let peak = io[0].iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(peak > 0.1, "expected release trigger audio, got peak {peak}");
    }

    #[test]
    fn zone_sampler_stacks_four_velocity_layers_on_c2() {
        let mut zs = ZoneSampler::new();
        zs.prepare(48_000.0, 256, 2);
        // Disable velocity sensitivity so output amplitude directly identifies which layer fired.
        assert!(zs.set_param("vel_sens", 0.0));
        let layers: [(u8, u8, f32); 4] = [(0, 30, 0.15), (31, 60, 0.35), (61, 90, 0.60), (91, 127, 0.90)];
        let zones = layers
            .iter()
            .map(|&(vel_lo, vel_hi, amp)| CompiledZone {
                sample: dc_sample(amp, 4096),
                len: 4096,
                sample_sr: 48_000.0,
                root_key: 48.0,
                offset_st: 0.0,
                gain: 1.0,
                pan: 0.0,
                scale: 0.0,
                group: None,
                key_lo: 48,
                key_hi: 48,
                vel_lo,
                vel_hi,
                pitch_track: false,
                one_shot: true,
                reverse: false,
                start_frame: 0,
                end_frame: 4096,
                fade_in_frames: 0.0,
                fade_out_frames: 0.0,
            })
            .collect();
        zs.set_sample_map(Some(Arc::new(SampleMap { groups: Vec::new(), zones, ..SampleMap::default() })));

        let mut peaks = Vec::new();
        for &vel in &[15u8, 45, 75, 115] {
            zs.reset();
            zs.note_on(0, 48, vel);
            let mut io = vec![vec![0.0; 256], vec![0.0; 256]];
            zs.process(&mut io, 256);
            peaks.push(io[0].iter().fold(0.0f32, |m, &x| m.max(x.abs())));
        }
        assert!(peaks[0] < peaks[1] && peaks[1] < peaks[2] && peaks[2] < peaks[3], "expected strictly increasing layer peaks, got {peaks:?}");
    }

    #[test]
    fn zone_sampler_round_robin_cycles_and_loops() {
        let mut zs = ZoneSampler::new();
        zs.prepare(48_000.0, 256, 2);
        assert!(zs.set_param("vel_sens", 0.0));
        // GroupRR1 (amp 0.2), GroupRR2 (amp 0.5), GroupRR3 (amp 0.8) all on the exact same key C2 (48).
        let amps = [0.2f32, 0.5, 0.8];
        let groups: Vec<CompiledGroup> = (0..3)
            .map(|_| CompiledGroup {
                key_lo: 0,
                key_hi: 127,
                vel_lo: 0,
                vel_hi: 127,
                poly: 0,
                exclusive: 0,
                rr_chain: 1,
                keyswitch: None,
                trigger: GroupTrigger::KeyDown,
                decay_on: false,
                decay_ms: 0.0,
                gain: 1.0,
                pan: 0.0,
            })
            .collect();
        let zones: Vec<CompiledZone> = amps
            .iter()
            .enumerate()
            .map(|(gi, &amp)| CompiledZone {
                sample: dc_sample(amp, 4096),
                len: 4096,
                sample_sr: 48_000.0,
                root_key: 48.0,
                offset_st: 0.0,
                gain: 1.0,
                pan: 0.0,
                scale: 0.0,
                group: Some(gi),
                key_lo: 48,
                key_hi: 48,
                vel_lo: 0,
                vel_hi: 127,
                pitch_track: false,
                one_shot: true,
                reverse: false,
                start_frame: 0,
                end_frame: 4096,
                fade_in_frames: 0.0,
                fade_out_frames: 0.0,
            })
            .collect();
        zs.set_sample_map(Some(Arc::new(SampleMap { groups, zones, ..SampleMap::default() })));

        // Trigger C2 5 times: must cycle GroupRR1 -> GroupRR2 -> GroupRR3 -> GroupRR1 -> GroupRR2.
        let mut hits = Vec::new();
        for _ in 0..5 {
            zs.reset();
            zs.note_on(0, 48, 100);
            let mut io = vec![vec![0.0; 256], vec![0.0; 256]];
            zs.process(&mut io, 256);
            hits.push(io[0].iter().fold(0.0f32, |m, &x| m.max(x.abs())));
        }
        assert!(hits[0] < hits[1] && hits[1] < hits[2], "first cycle 1->2->3 failed: {hits:?}");
        assert!((hits[3] - hits[0]).abs() < 1e-4, "4th hit should loop back to GroupRR1: {hits:?}");
        assert!((hits[4] - hits[1]).abs() < 1e-4, "5th hit should advance to GroupRR2: {hits:?}");
    }

    #[test]
    fn zone_sampler_fade_in_fade_out_shapes_sample() {
        let mut zs = ZoneSampler::new();
        zs.prepare(48_000.0, 4096, 2);
        assert!(zs.set_param("vel_sens", 0.0));
        assert!(zs.set_param("attack", 0.1));
        let map = SampleMap {
            zones: vec![CompiledZone {
                sample: dc_sample(1.0, 4096),
                len: 4096,
                sample_sr: 48_000.0,
                root_key: 60.0,
                offset_st: 0.0,
                gain: 1.0,
                pan: 0.0,
                scale: 0.0,
                group: None,
                key_lo: 0,
                key_hi: 127,
                vel_lo: 0,
                vel_hi: 127,
                pitch_track: false,
                one_shot: true,
                reverse: false,
                start_frame: 0,
                end_frame: 4096,
                fade_in_frames: 1000.0,
                fade_out_frames: 1000.0,
            }],
            ..SampleMap::default()
        };
        zs.set_sample_map(Some(Arc::new(map)));
        zs.note_on(0, 60, 100);
        let mut io = vec![vec![0.0; 4096], vec![0.0; 4096]];
        zs.process(&mut io, 4096);
        let early = io[0][50].abs();
        let mid = io[0][2048].abs();
        let late = io[0][4040].abs();
        assert!(early < mid * 0.25, "expected fade-in ramp at start: early={early}, mid={mid}");
        assert!(late < mid * 0.25, "expected fade-out ramp at end: late={late}, mid={mid}");
    }

    #[test]
    fn keyswitch_switches_groups_and_rr_chains_exclusively() {
        let mut zs = ZoneSampler::new();
        zs.prepare(48_000.0, 256, 2);
        assert!(zs.set_param("vel_sens", 0.0));
        // KS 24 (C0) -> RR chain 1 (GroupRR1 amp 0.2, GroupRR2 amp 0.5)
        // KS 25 (C#0) -> Single group (amp 0.9)
        let groups = vec![
            CompiledGroup {
                key_lo: 0,
                key_hi: 127,
                vel_lo: 0,
                vel_hi: 127,
                poly: 0,
                exclusive: 0,
                rr_chain: 1,
                keyswitch: Some(24),
                trigger: GroupTrigger::KeyDown,
                decay_on: false,
                decay_ms: 0.0,
                gain: 1.0,
                pan: 0.0,
            },
            CompiledGroup {
                key_lo: 0,
                key_hi: 127,
                vel_lo: 0,
                vel_hi: 127,
                poly: 0,
                exclusive: 0,
                rr_chain: 1,
                keyswitch: Some(24),
                trigger: GroupTrigger::KeyDown,
                decay_on: false,
                decay_ms: 0.0,
                gain: 1.0,
                pan: 0.0,
            },
            CompiledGroup {
                key_lo: 0,
                key_hi: 127,
                vel_lo: 0,
                vel_hi: 127,
                poly: 0,
                exclusive: 0,
                rr_chain: 0,
                keyswitch: Some(25),
                trigger: GroupTrigger::KeyDown,
                decay_on: false,
                decay_ms: 0.0,
                gain: 1.0,
                pan: 0.0,
            },
        ];
        let mk_zone = |amp: f32, g: usize| CompiledZone {
            sample: dc_sample(amp, 4096),
            len: 4096,
            sample_sr: 48_000.0,
            root_key: 60.0,
            offset_st: 0.0,
            gain: 1.0,
            pan: 0.0,
            scale: 0.0,
            group: Some(g),
            key_lo: 48,
            key_hi: 72,
            vel_lo: 0,
            vel_hi: 127,
            pitch_track: false,
            one_shot: true,
            reverse: false,
            start_frame: 0,
            end_frame: 4096,
            fade_in_frames: 0.0,
            fade_out_frames: 0.0,
        };
        let map = SampleMap { groups, zones: vec![mk_zone(0.2, 0), mk_zone(0.5, 1), mk_zone(0.9, 2)], ..SampleMap::default() };
        zs.set_sample_map(Some(Arc::new(map)));

        let hit = |zs: &mut ZoneSampler, note: u8| {
            zs.all_notes_off();
            for v in &mut zs.voices {
                v.stop();
            }
            zs.note_on(0, note, 100);
            let mut io = vec![vec![0.0; 256], vec![0.0; 256]];
            zs.process(&mut io, 256);
            io[0].iter().fold(0.0f32, |m, &x| m.max(x.abs()))
        };

        // Default active KS is lowest (24 -> GroupRR1/GroupRR2): hits alternate 0.2 then 0.5, NOT 0.9.
        let p1 = hit(&mut zs, 60);
        let p2 = hit(&mut zs, 60);
        assert!(p2 > p1 * 1.8 && p2 < 0.65, "expected RR1->RR2 alternation on KS 24: p1={p1}, p2={p2}");

        // Pressing keyswitch 25 itself must be completely silent.
        let ks_pk = hit(&mut zs, 25);
        assert!(ks_pk < 1e-5, "keyswitch key must be silent, got {ks_pk}");

        // Now playing note 60 triggers ONLY group 2 (amp 0.9), keeping RR1/RR2 silent.
        let p3 = hit(&mut zs, 60);
        assert!(p3 > p2 * 1.4, "expected KS 25 group (0.9) to play exclusively: p2={p2}, p3={p3}");
    }

    #[test]
    fn nksp_script_automates_keyswitch() {
        let mut zs = ZoneSampler::new();
        zs.prepare(48_000.0, 256, 2);
        assert!(zs.set_param("vel_sens", 0.0));
        let prog = super::super::nksp::compile(
            "on note\n  if ($EVENT_VELOCITY > 80)\n    set_engine_par($ENGINE_PAR_KEYSWITCH, 25, -1, -1, -1)\n  else\n    set_engine_par($ENGINE_PAR_KEYSWITCH, 24, -1, -1, -1)\n  end if\nend on\n",
        )
        .unwrap();
        let groups = vec![
            CompiledGroup {
                key_lo: 0,
                key_hi: 127,
                vel_lo: 0,
                vel_hi: 127,
                poly: 0,
                exclusive: 0,
                rr_chain: 0,
                keyswitch: Some(24),
                trigger: GroupTrigger::KeyDown,
                decay_on: false,
                decay_ms: 0.0,
                gain: 1.0,
                pan: 0.0,
            },
            CompiledGroup {
                key_lo: 0,
                key_hi: 127,
                vel_lo: 0,
                vel_hi: 127,
                poly: 0,
                exclusive: 0,
                rr_chain: 0,
                keyswitch: Some(25),
                trigger: GroupTrigger::KeyDown,
                decay_on: false,
                decay_ms: 0.0,
                gain: 1.0,
                pan: 0.0,
            },
        ];
        let mk_zone = |amp: f32, g: usize| CompiledZone {
            sample: dc_sample(amp, 4096),
            len: 4096,
            sample_sr: 48_000.0,
            root_key: 60.0,
            offset_st: 0.0,
            gain: 1.0,
            pan: 0.0,
            scale: 0.0,
            group: Some(g),
            key_lo: 0,
            key_hi: 127,
            vel_lo: 0,
            vel_hi: 127,
            pitch_track: false,
            one_shot: true,
            reverse: false,
            start_frame: 0,
            end_frame: 4096,
            fade_in_frames: 0.0,
            fade_out_frames: 0.0,
        };
        let map = SampleMap { groups, zones: vec![mk_zone(0.25, 0), mk_zone(0.85, 1)], script: Some(Arc::new(prog)), ..SampleMap::default() };
        zs.set_sample_map(Some(Arc::new(map)));

        let hit_vel = |zs: &mut ZoneSampler, vel: u8| {
            for v in &mut zs.voices {
                v.stop();
            }
            zs.note_on(0, 60, vel);
            let mut io = vec![vec![0.0; 256], vec![0.0; 256]];
            zs.process(&mut io, 256);
            io[0].iter().fold(0.0f32, |m, &x| m.max(x.abs()))
        };
        let soft = hit_vel(&mut zs, 50);
        let hard = hit_vel(&mut zs, 110);
        assert!(hard > soft * 2.5, "expected NKSP script to switch KS 24->25 on hard velocity: soft={soft}, hard={hard}");
    }
}
