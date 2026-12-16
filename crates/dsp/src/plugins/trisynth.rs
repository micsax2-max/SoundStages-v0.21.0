//! TriSynth: 16-voice polyphonic 3-oscillator vector/subtractive synthesizer with barycentric
//! triangle oscillator mixing, unison/analog drift, resonant multi-mode filter with drive,
//! dual ADSR envelopes, LFO modulation, direct sine sub-oscillator, distortion and stereo chorus.

use super::synth::{EventKind, EventQueue};
use crate::osc::{Osc, Waveform};
use crate::params::{Params, choice, lin, log};
use crate::util::{Smoother, frames_in, ms_to_samples, note_hz, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit, db_to_gain};

const WAVES: &[&str] = &["Saw", "Square", "Sine", "Triangle", "Noise"];
const VOICE_MODES: &[&str] = &["Poly", "Mono", "Legato", "Unison"];
const FILTER_MODES: &[&str] = &["LowPass", "HighPass", "BandPass"];
const LFO_TARGETS: &[&str] = &["Off", "Cutoff", "Pitch", "Mix X", "Amp"];

const MAX_VOICES: usize = 16;
const CHORUS_BUF: usize = 4096;

static TRISYNTH_PARAMS: [ParamInfo; 36] = [
    choice("voice_mode", "Voice Mode", VOICE_MODES, 0),
    lin("analog", "Analog Drift", 0.0, 100.0, 15.0, Unit::Percent),
    log("glide", "Glide", 0.5, 1000.0, 5.0, Unit::Ms),
    choice("osc1_wave", "Osc 1 Wave", WAVES, 0),
    lin("osc1_semi", "Osc 1 Pitch", -36.0, 36.0, 0.0, Unit::Semitones),
    lin("osc1_detune", "Osc 1 Detune", -50.0, 50.0, 0.0, Unit::Cents),
    choice("osc2_wave", "Osc 2 Wave", WAVES, 0),
    lin("osc2_semi", "Osc 2 Pitch", -36.0, 36.0, 0.0, Unit::Semitones),
    lin("osc2_detune", "Osc 2 Detune", -50.0, 50.0, 7.0, Unit::Cents),
    choice("osc3_wave", "Osc 3 Wave", WAVES, 1),
    lin("osc3_semi", "Osc 3 Pitch", -36.0, 36.0, -12.0, Unit::Semitones),
    lin("osc3_detune", "Osc 3 Detune", -50.0, 50.0, -5.0, Unit::Cents),
    lin("fm_amount", "Osc FM", 0.0, 100.0, 0.0, Unit::Percent),
    lin("mix_x", "Vector Mix X", 0.0, 100.0, 50.0, Unit::Percent),
    lin("mix_y", "Vector Mix Y", 0.0, 100.0, 35.0, Unit::Percent),
    choice("filter_mode", "Filter Mode", FILTER_MODES, 0),
    log("cutoff", "Cutoff", 20.0, 20000.0, 2600.0, Unit::Hz),
    lin("resonance", "Resonance", 0.0, 100.0, 22.0, Unit::Percent),
    lin("drive", "Filter Drive", 0.0, 100.0, 18.0, Unit::Percent),
    lin("filter_env", "Filter Env", -100.0, 100.0, 38.0, Unit::Percent),
    lin("key_follow", "Key Follow", 0.0, 100.0, 40.0, Unit::Percent),
    log("f_attack", "Env 2 Attack", 0.5, 5000.0, 12.0, Unit::Ms),
    log("f_decay", "Env 2 Decay", 1.0, 5000.0, 320.0, Unit::Ms),
    lin("f_sustain", "Env 2 Sustain", 0.0, 100.0, 35.0, Unit::Percent),
    log("f_release", "Env 2 Release", 1.0, 10000.0, 350.0, Unit::Ms),
    log("a_attack", "Env 3 Attack", 0.5, 5000.0, 6.0, Unit::Ms),
    log("a_decay", "Env 3 Decay", 1.0, 5000.0, 240.0, Unit::Ms),
    lin("a_sustain", "Env 3 Sustain", 0.0, 100.0, 75.0, Unit::Percent),
    log("a_release", "Env 3 Release", 1.0, 10000.0, 380.0, Unit::Ms),
    choice("lfo_target", "LFO Target", LFO_TARGETS, 1),
    log("lfo_rate", "LFO Rate", 0.05, 20.0, 3.2, Unit::Hz),
    lin("lfo_depth", "LFO Depth", 0.0, 100.0, 12.0, Unit::Percent),
    lin("sine_level", "Sine Level", 0.0, 100.0, 20.0, Unit::Percent),
    lin("distortion", "Distortion", 0.0, 100.0, 0.0, Unit::Percent),
    lin("chorus", "Chorus", 0.0, 100.0, 25.0, Unit::Percent),
    lin("output_db", "Volume", -36.0, 12.0, -3.0, Unit::Db),
];

pub static TRISYNTH_INFO: PluginInfo = PluginInfo {
    id: "trisynth",
    name: "TriSynth Poly Synth",
    short_name: "TriSynth",
    category: Category::Instrument,
    is_instrument: true,
    audiosuite: false,
    params: &TRISYNTH_PARAMS,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Debug, Clone, Copy)]
struct Adsr {
    stage: Stage,
    val: f32,
}

impl Adsr {
    fn new() -> Self {
        Self { stage: Stage::Idle, val: 0.0 }
    }

    fn trigger(&mut self) {
        self.stage = Stage::Attack;
    }

    fn release(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }

    fn step(&mut self, a_s: f32, d_s: f32, sus: f32, r_s: f32) -> f32 {
        match self.stage {
            Stage::Idle => 0.0,
            Stage::Attack => {
                self.val += 1.0 / a_s.max(1.0);
                if self.val >= 1.0 {
                    self.val = 1.0;
                    self.stage = Stage::Decay;
                }
                self.val
            }
            Stage::Decay => {
                let coeff = (-4.6 / d_s.max(1.0)).exp();
                self.val = sus + (self.val - sus) * coeff;
                if (self.val - sus).abs() < 1e-4 {
                    self.val = sus;
                    self.stage = Stage::Sustain;
                }
                self.val
            }
            Stage::Sustain => {
                self.val = sus;
                self.val
            }
            Stage::Release => {
                let coeff = (-6.0 / r_s.max(1.0)).exp();
                self.val *= coeff;
                if self.val < 1e-4 {
                    self.val = 0.0;
                    self.stage = Stage::Idle;
                }
                self.val
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    fn new() -> Self {
        Self { ic1: 0.0, ic2: 0.0 }
    }

    fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }

    fn process(&mut self, x: f32, cutoff: f32, res: f32, sr: f32, mode: usize) -> f32 {
        let fc = cutoff.clamp(20.0, sr * 0.45);
        let g = (std::f32::consts::PI * fc / sr).tan();
        let k = (2.0 - 1.92 * res.clamp(0.0, 0.99)).max(0.08);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        match mode {
            1 => x - k * v1 - v2, // HighPass
            2 => v1,              // BandPass
            _ => v2,              // LowPass
        }
    }
}

#[derive(Debug, Clone)]
struct Voice {
    active: bool,
    held: bool,
    sustained: bool,
    note: u8,
    vel: f32,
    age: u64,
    freq: f32,
    target_freq: f32,
    pan: f32,
    drift_cents: f32,
    osc1: Osc,
    osc2: Osc,
    osc3: Osc,
    sub: Osc,
    filt: Svf,
    amp_env: Adsr,
    filt_env: Adsr,
}

impl Voice {
    fn new(idx: usize) -> Self {
        let drift_cents = ((idx as f32 * 1.618).sin()) * 8.0;
        Self {
            active: false,
            held: false,
            sustained: false,
            note: 60,
            vel: 0.8,
            age: 0,
            freq: 261.63,
            target_freq: 261.63,
            pan: 0.0,
            drift_cents,
            osc1: Osc::new((idx as u32 + 1) * 101),
            osc2: Osc::new((idx as u32 + 1) * 211),
            osc3: Osc::new((idx as u32 + 1) * 307),
            sub: Osc::new((idx as u32 + 1) * 401),
            filt: Svf::new(),
            amp_env: Adsr::new(),
            filt_env: Adsr::new(),
        }
    }

    fn reset(&mut self) {
        self.active = false;
        self.held = false;
        self.sustained = false;
        self.osc1.reset();
        self.osc2.reset();
        self.osc3.reset();
        self.sub.reset();
        self.filt.reset();
        self.amp_env = Adsr::new();
        self.filt_env = Adsr::new();
    }
}

/// Convert normalized triangle pad coordinates `(mx, my)` in `0..1` into 3 oscillator weights `(w1, w2, w3)`.
/// Corner 1 (Osc 1) = top-left `(0, 0)`, Corner 2 (Osc 2) = top-right `(1, 0)`, Corner 3 (Osc 3) = bottom-center `(0.5, 1)`.
pub fn triangle_weights(mx: f32, my: f32) -> (f32, f32, f32) {
    let x = mx.clamp(0.0, 1.0);
    let y = my.clamp(0.0, 1.0);
    let w3 = y;
    let top = (1.0 - y).max(0.0);
    let w1 = top * (1.0 - x);
    let w2 = top * x;
    let sum = (w1 + w2 + w3).max(1e-4);
    (w1 / sum, w2 / sum, w3 / sum)
}

fn osc_sample(osc: &mut Osc, wave_idx: usize, freq: f32, sr: f32, rng: &mut u32) -> f32 {
    if wave_idx == 4 {
        // Simple deterministic xorshift white noise (zero-alloc, audio-thread safe).
        *rng ^= *rng << 13;
        *rng ^= *rng >> 17;
        *rng ^= *rng << 5;
        return (*rng as f32 / u32::MAX as f32) * 2.0 - 1.0;
    }
    let w = match wave_idx {
        1 => Waveform::Square,
        2 => Waveform::Sine,
        3 => Waveform::Triangle,
        _ => Waveform::Saw,
    };
    osc.next(w, freq / sr)
}

/// 3-oscillator vector/subtractive polyphonic synthesizer.
#[derive(Debug)]
pub struct TriSynth {
    params: Params,
    sr: f32,
    voices: Vec<Voice>,
    events: EventQueue,
    clock: u64,
    sustain: bool,
    bend: f32,
    lfo_phase: f32,
    rng: u32,
    cutoff_s: Smoother,
    gain_s: Smoother,
    chorus_l: Vec<f32>,
    chorus_r: Vec<f32>,
    chorus_pos: usize,
    chorus_phase: f32,
}

impl Default for TriSynth {
    fn default() -> Self {
        Self::new()
    }
}

impl TriSynth {
    pub fn new() -> Self {
        let params = Params::new(&TRISYNTH_PARAMS);
        let mut voices = Vec::with_capacity(MAX_VOICES);
        for i in 0..MAX_VOICES {
            voices.push(Voice::new(i));
        }
        Self {
            cutoff_s: Smoother::new(params.get("cutoff").unwrap_or(2600.0)),
            gain_s: Smoother::new(db_to_gain(params.get("output_db").unwrap_or(-3.0))),
            params,
            sr: 48_000.0,
            voices,
            events: EventQueue::new(),
            clock: 0,
            sustain: false,
            bend: 1.0,
            lfo_phase: 0.0,
            rng: 0x1234_5678,
            chorus_l: vec![0.0; CHORUS_BUF],
            chorus_r: vec![0.0; CHORUS_BUF],
            chorus_pos: 0,
            chorus_phase: 0.0,
        }
    }

    fn p(&self, id: &str) -> f32 {
        self.params.get(id).unwrap_or(0.0)
    }

    fn alloc_voice(&mut self, note: u8, mode: usize) -> usize {
        if mode == 1 || mode == 2 {
            return 0;
        }
        if let Some(i) = self.voices.iter().position(|v| !v.active) {
            return i;
        }
        if let Some(i) = self.voices.iter().position(|v| v.note == note) {
            return i;
        }
        self.voices.iter().enumerate().min_by_key(|(_, v)| v.age).map_or(0, |(i, _)| i)
    }

    fn trigger_voice(&mut self, idx: usize, note: u8, vel: f32, pan: f32, detune_extra: f32, legato: bool) {
        self.clock = self.clock.saturating_add(1);
        let hz = note_hz(f32::from(note)) * 2.0_f32.powf(detune_extra / 1200.0);
        let v = &mut self.voices[idx];
        let was_active = v.active;
        v.active = true;
        v.held = true;
        v.sustained = false;
        v.note = note;
        v.vel = vel;
        v.age = self.clock;
        v.target_freq = hz;
        v.pan = pan;
        if !was_active || !legato {
            v.freq = hz;
            v.amp_env.trigger();
            v.filt_env.trigger();
        }
    }

    fn apply_event(&mut self, kind: EventKind) {
        let mode = self.p("voice_mode").round() as usize;
        match kind {
            EventKind::On(note, vel) if vel > 0 => {
                let v = f32::from(vel) / 127.0;
                if mode == 3 {
                    // Unison: trigger stereo detuned voice pair.
                    let i0 = self.alloc_voice(note, 0);
                    self.trigger_voice(i0, note, v * 0.72, -0.45, -10.0, false);
                    let i1 = self.alloc_voice(note, 0);
                    if i1 != i0 {
                        self.trigger_voice(i1, note, v * 0.72, 0.45, 10.0, false);
                    }
                } else {
                    let i = self.alloc_voice(note, mode);
                    let legato = mode == 2 && self.voices[i].held;
                    self.trigger_voice(i, note, v, 0.0, 0.0, legato);
                }
            }
            EventKind::On(note, _) | EventKind::Off(note) => {
                for v in &mut self.voices {
                    if v.active && v.note == note && v.held {
                        v.held = false;
                        if self.sustain {
                            v.sustained = true;
                        } else {
                            v.amp_env.release();
                            v.filt_env.release();
                        }
                    }
                }
            }
            EventKind::Sustain(down) => {
                self.sustain = down;
                if !down {
                    for v in &mut self.voices {
                        if v.sustained {
                            v.sustained = false;
                            v.amp_env.release();
                            v.filt_env.release();
                        }
                    }
                }
            }
            EventKind::Bend(ratio) => self.bend = ratio,
            EventKind::AllOff => {
                self.sustain = false;
                for v in &mut self.voices {
                    v.held = false;
                    v.sustained = false;
                    v.amp_env.release();
                    v.filt_env.release();
                }
            }
            EventKind::ResetControllers => {
                self.sustain = false;
                self.bend = 1.0;
            }
        }
    }
}

impl Plugin for TriSynth {
    fn info(&self) -> &'static PluginInfo {
        &TRISYNTH_INFO
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, _channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.cutoff_s.set_time(12.0, self.sr);
        self.gain_s.set_time(10.0, self.sr);
        self.reset();
    }

    fn reset(&mut self) {
        self.events.clear();
        self.sustain = false;
        self.bend = 1.0;
        self.lfo_phase = 0.0;
        for v in &mut self.voices {
            v.reset();
        }
        self.chorus_l.fill(0.0);
        self.chorus_r.fill(0.0);
        self.chorus_pos = 0;
        self.chorus_phase = 0.0;
    }

    fn set_param(&mut self, id: &str, value: f32) -> bool {
        self.params.set(id, value).is_some()
    }

    fn param(&self, id: &str) -> Option<f32> {
        self.params.get(id)
    }

    fn note_on(&mut self, offset: usize, pitch: u8, velocity: u8) {
        self.events.push(offset, EventKind::On(pitch, velocity));
    }

    fn note_off(&mut self, offset: usize, pitch: u8) {
        self.events.push(offset, EventKind::Off(pitch));
    }

    fn midi(&mut self, offset: usize, bytes: [u8; 3]) {
        match bytes[0] & 0xF0 {
            0x90 => self.events.push(offset, EventKind::On(bytes[1], bytes[2])),
            0x80 => self.events.push(offset, EventKind::Off(bytes[1])),
            0xB0 => match bytes[1] {
                64 => self.events.push(offset, EventKind::Sustain(bytes[2] >= 64)),
                120 | 123 => self.events.push(offset, EventKind::AllOff),
                121 => self.events.push(offset, EventKind::ResetControllers),
                _ => {}
            },
            0xE0 => {
                let raw = i32::from(bytes[1]) | (i32::from(bytes[2]) << 7);
                let norm = (raw - 8192) as f32 / 8192.0;
                self.events.push(offset, EventKind::Bend(2.0_f32.powf(norm * 2.0 / 12.0)));
            }
            _ => {}
        }
    }

    fn process(&mut self, channels: &mut [Vec<f32>], frames: usize) {
        let frames = frames_in(channels, frames, channels.len());
        if frames == 0 || channels.is_empty() {
            return;
        }
        for c in channels.iter_mut() {
            c[..frames].fill(0.0);
        }

        let sr = self.sr;
        let analog = self.p("analog") * 0.01;
        let glide_coeff = (-1.0 / ms_to_samples(self.p("glide"), sr).max(1.0)).exp();
        let o1_w = self.p("osc1_wave").round() as usize;
        let o2_w = self.p("osc2_wave").round() as usize;
        let o3_w = self.p("osc3_wave").round() as usize;
        let r1 = 2.0_f32.powf((self.p("osc1_semi") + self.p("osc1_detune") * 0.01) / 12.0);
        let r2 = 2.0_f32.powf((self.p("osc2_semi") + self.p("osc2_detune") * 0.01) / 12.0);
        let r3 = 2.0_f32.powf((self.p("osc3_semi") + self.p("osc3_detune") * 0.01) / 12.0);
        let fm_amt = self.p("fm_amount") * 0.01;
        let mx_base = self.p("mix_x") * 0.01;
        let my_base = self.p("mix_y") * 0.01;
        let f_mode = self.p("filter_mode").round() as usize;
        let res = self.p("resonance") * 0.01;
        let drive = 1.0 + self.p("drive") * 0.05;
        let f_env_amt = self.p("filter_env") * 0.01;
        let key_fol = self.p("key_follow") * 0.01;
        let fa = ms_to_samples(self.p("f_attack"), sr);
        let fd = ms_to_samples(self.p("f_decay"), sr);
        let fs = self.p("f_sustain") * 0.01;
        let fr = ms_to_samples(self.p("f_release"), sr);
        let aa = ms_to_samples(self.p("a_attack"), sr);
        let ad = ms_to_samples(self.p("a_decay"), sr);
        let as_ = self.p("a_sustain") * 0.01;
        let ar = ms_to_samples(self.p("a_release"), sr);
        let lfo_target = self.p("lfo_target").round() as usize;
        let lfo_inc = self.p("lfo_rate") / sr;
        let lfo_depth = self.p("lfo_depth") * 0.01;
        let sine_lvl = self.p("sine_level") * 0.006;
        let dist_amt = self.p("distortion") * 0.01;
        let chorus_mix = self.p("chorus") * 0.007;

        self.cutoff_s.set(self.p("cutoff"));
        self.gain_s.set(db_to_gain(self.p("output_db")));

        let ev_count = self.events.sorted().len();
        let mut ev_idx = 0;

        for s_idx in 0..frames {
            while ev_idx < ev_count {
                let ev = self.events.sorted()[ev_idx];
                if ev.offset > s_idx {
                    break;
                }
                self.apply_event(ev.kind);
                ev_idx += 1;
            }

            self.lfo_phase = (self.lfo_phase + lfo_inc).fract();
            let lfo = (self.lfo_phase * std::f32::consts::TAU).sin() * lfo_depth;
            let base_cut = self.cutoff_s.next();
            let out_gain = self.gain_s.next();
            let (w1, w2, w3) = triangle_weights(if lfo_target == 3 { mx_base + lfo * 0.5 } else { mx_base }, my_base);
            let lfo_pitch = if lfo_target == 2 { 2.0_f32.powf(lfo * 0.25) } else { 1.0 };
            let lfo_amp = if lfo_target == 4 { (1.0 + lfo * 0.45).max(0.1) } else { 1.0 };

            let mut sum_l = 0.0_f32;
            let mut sum_r = 0.0_f32;
            for v in &mut self.voices {
                if !v.active {
                    continue;
                }
                v.freq = v.target_freq + (v.freq - v.target_freq) * glide_coeff;
                let drift = 2.0_f32.powf((v.drift_cents * analog) / 1200.0);
                let f = v.freq * self.bend * drift * lfo_pitch;
                let s2 = osc_sample(&mut v.osc2, o2_w, f * r2, sr, &mut self.rng);
                let fm_mod = 1.0 + s2 * fm_amt * 0.85;
                let s1 = osc_sample(&mut v.osc1, o1_w, (f * r1 * fm_mod).max(10.0), sr, &mut self.rng);
                let s3 = osc_sample(&mut v.osc3, o3_w, f * r3, sr, &mut self.rng);
                let sub = v.sub.next(Waveform::Sine, (f * 0.5) / sr) * sine_lvl;
                let raw = (s1 * w1 + s2 * w2 + s3 * w3) * 0.42;
                let driven = (raw * drive).tanh() / drive.sqrt();

                let f_env = v.filt_env.step(fa, fd, fs, fr);
                let a_env = v.amp_env.step(aa, ad, as_, ar);
                if v.amp_env.stage == Stage::Idle {
                    v.active = false;
                    continue;
                }
                let key_mul = 2.0_f32.powf(((f32::from(v.note) - 60.0) / 12.0) * key_fol);
                let lfo_cut = if lfo_target == 1 { 2.0_f32.powf(lfo * 2.5) } else { 1.0 };
                let cut = base_cut * key_mul * lfo_cut * 2.0_f32.powf(f_env * f_env_amt * 5.0);
                let sig = (v.filt.process(driven, cut, res, sr, f_mode) + sub) * a_env * v.vel * lfo_amp;
                let pl = ((1.0 - v.pan) * 0.5).sqrt();
                let pr = ((1.0 + v.pan) * 0.5).sqrt();
                sum_l += sig * pl;
                sum_r += sig * pr;
            }

            // Output distortion.
            if dist_amt > 0.001 {
                let k = 1.0 + dist_amt * 8.0;
                sum_l = (sum_l * k).tanh() / (1.0 + dist_amt * 1.4);
                sum_r = (sum_r * k).tanh() / (1.0 + dist_amt * 1.4);
            }

            // Stereo chorus.
            self.chorus_l[self.chorus_pos] = sum_l;
            self.chorus_r[self.chorus_pos] = sum_r;
            if chorus_mix > 0.001 {
                self.chorus_phase = (self.chorus_phase + 0.65 / sr).fract();
                let mod_l = 0.007 + 0.003 * (self.chorus_phase * std::f32::consts::TAU).sin();
                let mod_r = 0.009 + 0.003 * (self.chorus_phase * std::f32::consts::TAU + 1.57).sin();
                let dl = (mod_l * sr) as usize;
                let dr = (mod_r * sr) as usize;
                let wl = self.chorus_l[(self.chorus_pos + CHORUS_BUF - dl.min(CHORUS_BUF - 1)) % CHORUS_BUF];
                let wr = self.chorus_r[(self.chorus_pos + CHORUS_BUF - dr.min(CHORUS_BUF - 1)) % CHORUS_BUF];
                sum_l = sum_l * (1.0 - chorus_mix * 0.4) + wl * chorus_mix;
                sum_r = sum_r * (1.0 - chorus_mix * 0.4) + wr * chorus_mix;
            }
            self.chorus_pos = (self.chorus_pos + 1) % CHORUS_BUF;

            sum_l *= out_gain;
            sum_r *= out_gain;
            if channels.len() >= 2 {
                channels[0][s_idx] = sum_l;
                channels[1][s_idx] = sum_r;
            } else {
                channels[0][s_idx] = 0.5 * (sum_l + sum_r);
            }
        }
        self.events.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangle_weights_sum_to_one_and_isolate_corners() {
        let (a, b, c) = triangle_weights(0.0, 0.0);
        assert!((a - 1.0).abs() < 1e-4 && b < 1e-4 && c < 1e-4);
        let (a, b, c) = triangle_weights(1.0, 0.0);
        assert!(a < 1e-4 && (b - 1.0).abs() < 1e-4 && c < 1e-4);
        let (a, b, c) = triangle_weights(0.5, 1.0);
        assert!(a < 1e-4 && b < 1e-4 && (c - 1.0).abs() < 1e-4);
        let (a, b, c) = triangle_weights(0.5, 0.33);
        assert!((a + b + c - 1.0).abs() < 1e-4);
    }

    #[test]
    fn trisynth_produces_stereo_audio_on_note_on() {
        let mut s = TriSynth::new();
        s.prepare(48_000.0, 256, 2);
        s.note_on(0, 60, 110);
        let mut ch = vec![vec![0.0; 256], vec![0.0; 256]];
        s.process(&mut ch, 256);
        let peak = ch[0].iter().chain(ch[1].iter()).map(|v| v.abs()).fold(0.0_f32, f32::max);
        assert!(peak > 0.01, "expected audible output, got peak {peak}");
    }
}
