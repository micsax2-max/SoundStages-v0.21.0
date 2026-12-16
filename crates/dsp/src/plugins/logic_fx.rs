//! Classic tempo-synced `Echo`, stereo `Tremolo`, and transient-shaping `Enveloper` plugins.

use crate::biquad::{Biquad, FilterType};
use crate::params::{Params, choice, lin, log, param_plumbing, toggle};
use crate::util::{Smoother, frames_in, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Transport, Unit, db_to_gain};

// =================================================================================================
// 1. ECHO
// =================================================================================================

const ECHO_NOTES: &[&str] = &["1/16", "1/8T", "1/8", "1/8D", "1/4T", "1/4", "1/4D", "1/2", "1/1"];
const ECHO_BEATS: [f32; 9] = [0.25, 1.0 / 3.0, 0.5, 0.75, 2.0 / 3.0, 1.0, 1.5, 2.0, 4.0];

const ECHO_NOTE: usize = 0;
const ECHO_FB: usize = 1;
const ECHO_COLOR: usize = 2;
const ECHO_DRY: usize = 3;
const ECHO_WET: usize = 4;

static ECHO_PARAMS: [ParamInfo; 5] = [
    choice("note", "Note", ECHO_NOTES, 2),
    lin("feedback", "Feedback", 0.0, 98.0, 50.0, Unit::Percent),
    lin("color", "Color", -100.0, 100.0, 0.0, Unit::None),
    lin("dry", "Dry", 0.0, 100.0, 100.0, Unit::Percent),
    lin("wet", "Wet", 0.0, 100.0, 25.0, Unit::Percent),
];

pub static ECHO_INFO: PluginInfo = PluginInfo {
    id: "echo",
    name: "Echo",
    short_name: "Echo",
    category: Category::Delay,
    params: &ECHO_PARAMS,
    is_instrument: false,
    audiosuite: true,
};

/// Tempo-synced stereo echo with feedback color filter and independent dry/wet levels.
pub struct Echo {
    p: Params,
    sr: f32,
    ch: usize,
    bpm: f32,
    bufs: Vec<Vec<f32>>,
    w_idx: usize,
    lp: Vec<Biquad>,
    hp: Vec<Biquad>,
    dry: Smoother,
    wet: Smoother,
    fb: Smoother,
}

impl Default for Echo {
    fn default() -> Self {
        Self::new()
    }
}

impl Echo {
    pub fn new() -> Self {
        Self {
            p: Params::new(&ECHO_PARAMS),
            sr: 48_000.0,
            ch: 2,
            bpm: 120.0,
            bufs: Vec::new(),
            w_idx: 0,
            lp: Vec::new(),
            hp: Vec::new(),
            dry: Smoother::new(1.0),
            wet: Smoother::new(0.25),
            fb: Smoother::new(0.5),
        }
    }

    fn update(&mut self) {
        self.dry.set((self.p.v(ECHO_DRY) / 100.0).clamp(0.0, 1.0));
        self.wet.set((self.p.v(ECHO_WET) / 100.0).clamp(0.0, 1.0));
        self.fb.set((self.p.v(ECHO_FB) / 100.0).clamp(0.0, 0.98));
        let color = self.p.v(ECHO_COLOR).clamp(-100.0, 100.0);
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let lp_f = if color < 0.0 { (18_000.0 * (1.0 + color / 105.0)).clamp(600.0, 18_000.0) } else { 18_000.0 };
        let hp_f = if color > 0.0 { (40.0 + color * 18.0).clamp(40.0, 2200.0) } else { 20.0 };
        for b in &mut self.lp {
            b.set(FilterType::LowPass, lp_f, q, 0.0, self.sr);
        }
        for b in &mut self.hp {
            b.set(FilterType::HighPass, hp_f, q, 0.0, self.sr);
        }
    }
}

impl Plugin for Echo {
    param_plumbing!(ECHO_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        let max_len = ((self.sr * 4.5) as usize).max(4096);
        self.bufs = vec![vec![0.0; max_len]; self.ch];
        self.lp = vec![Biquad::default(); self.ch];
        self.hp = vec![Biquad::default(); self.ch];
        self.dry.set_time(10.0, self.sr);
        self.wet.set_time(10.0, self.sr);
        self.fb.set_time(10.0, self.sr);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        for b in &mut self.bufs {
            b.fill(0.0);
        }
        for f in self.lp.iter_mut().chain(self.hp.iter_mut()) {
            f.reset();
        }
        self.w_idx = 0;
        self.dry.snap();
        self.wet.snap();
        self.fb.snap();
    }

    fn set_transport(&mut self, transport: &Transport) {
        if transport.tempo.is_finite() && transport.tempo > 10.0 {
            self.bpm = transport.tempo as f32;
        }
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len()).min(self.bufs.len());
        let frames = frames_in(io, frames, ch);
        if frames == 0 || ch == 0 {
            return;
        }
        let ring = self.bufs[0].len();
        let note_i = (self.p.v(ECHO_NOTE).round() as usize).min(ECHO_BEATS.len() - 1);
        let delay_secs = (60.0 / self.bpm.clamp(20.0, 300.0)) * ECHO_BEATS[note_i];
        let delay_s = ((delay_secs * self.sr).round() as usize).clamp(1, ring - 1);
        let color = self.p.v(ECHO_COLOR);

        for i in 0..frames {
            let dry = self.dry.next();
            let wet = self.wet.next();
            let fb = self.fb.next();
            let r_idx = (self.w_idx + ring - delay_s) % ring;
            for (c, buf) in io.iter_mut().enumerate().take(ch) {
                let raw = buf.get(i).copied().unwrap_or(0.0);
                let x = if raw.is_finite() { raw } else { 0.0 };
                let delayed = self.bufs[c][r_idx];
                let mut fbs = x + delayed * fb;
                if color < -1.0 {
                    fbs = self.lp[c].process_sample(fbs);
                } else if color > 1.0 {
                    fbs = self.hp[c].process_sample(fbs);
                }
                self.bufs[c][self.w_idx] = fbs;
                if let Some(slot) = buf.get_mut(i) {
                    *slot = x * dry + delayed * wet;
                }
            }
            self.w_idx = (self.w_idx + 1) % ring;
        }
    }
}

// =================================================================================================
// 2. TREMOLO
// =================================================================================================

const TREM_RATE: usize = 0;
const TREM_DEPTH: usize = 1;
const TREM_SMOOTH: usize = 2;
const TREM_SYM: usize = 3;
const TREM_PHASE: usize = 4;
const TREM_OFFSET: usize = 5;
const TREM_SYNC: usize = 6;

static TREMOLO_PARAMS: [ParamInfo; 7] = [
    log("rate", "Rate", 0.1, 20.0, 2.0, Unit::Hz),
    lin("depth", "Depth", 0.0, 100.0, 100.0, Unit::Percent),
    lin("smoothing", "Smoothing", 0.0, 100.0, 100.0, Unit::Percent),
    lin("symmetry", "Symmetry", 5.0, 95.0, 50.0, Unit::Percent),
    lin("phase", "Phase", -180.0, 180.0, 180.0, Unit::None),
    lin("offset", "Offset", 0.0, 360.0, 0.0, Unit::None),
    toggle("sync", "Sync", true),
];

pub static TREMOLO_INFO: PluginInfo = PluginInfo {
    id: "tremolo",
    name: "Tremolo",
    short_name: "Trem",
    category: Category::Modulation,
    params: &TREMOLO_PARAMS,
    is_instrument: false,
    audiosuite: true,
};

/// Evaluates the Tremolo LFO shape in `0.0..=1.0` at normalized phase `t` (`0..1`).
#[inline]
pub fn tremolo_wave(t: f32, sym: f32, smooth: f32) -> f32 {
    let t = t.rem_euclid(1.0);
    let sym = sym.clamp(0.05, 0.95);
    let raw = if t < sym { t / sym } else { 1.0 - (t - sym) / (1.0 - sym) };
    let sq = if t < sym { 1.0 } else { 0.0 };
    let curved = 1.0 - (1.0 - raw).powf(1.8);
    let s = smooth.clamp(0.0, 1.0);
    sq * (1.0 - s) + curved * s
}

/// Stereo amplitude-modulation tremolo with phase, symmetry, offset, and smoothing.
pub struct Tremolo {
    p: Params,
    sr: f32,
    ch: usize,
    bpm: f32,
    phase: f32,
}

impl Default for Tremolo {
    fn default() -> Self {
        Self::new()
    }
}

impl Tremolo {
    pub fn new() -> Self {
        Self { p: Params::new(&TREMOLO_PARAMS), sr: 48_000.0, ch: 2, bpm: 120.0, phase: 0.0 }
    }

    fn update(&mut self) {}
}

impl Plugin for Tremolo {
    param_plumbing!(TREMOLO_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.reset();
    }

    fn reset(&mut self) {
        self.phase = 0.0;
    }

    fn set_transport(&mut self, transport: &Transport) {
        if transport.tempo.is_finite() && transport.tempo > 10.0 {
            self.bpm = transport.tempo as f32;
        }
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len());
        let frames = frames_in(io, frames, ch);
        if frames == 0 || ch == 0 {
            return;
        }
        let hz = if self.p.v(TREM_SYNC) >= 0.5 {
            // Quantize rate to musical beat multiples when synced
            let base = self.bpm.clamp(20.0, 300.0) / 60.0;
            let raw = self.p.v(TREM_RATE);
            if raw < 0.75 {
                base * 0.5
            } else if raw < 1.5 {
                base
            } else if raw < 3.5 {
                base * 2.0
            } else {
                base * 4.0
            }
        } else {
            self.p.v(TREM_RATE).clamp(0.1, 20.0)
        };
        let inc = hz / self.sr;
        let depth = (self.p.v(TREM_DEPTH) / 100.0).clamp(0.0, 1.0);
        let smooth = (self.p.v(TREM_SMOOTH) / 100.0).clamp(0.0, 1.0);
        let sym = (self.p.v(TREM_SYM) / 100.0).clamp(0.05, 0.95);
        let phase_off = self.p.v(TREM_PHASE) / 360.0;
        let base_off = self.p.v(TREM_OFFSET) / 360.0;

        for i in 0..frames {
            let ph_l = self.phase + base_off;
            let ph_r = ph_l + phase_off;
            let gl = 1.0 - depth * (1.0 - tremolo_wave(ph_l, sym, smooth));
            let gr = 1.0 - depth * (1.0 - tremolo_wave(ph_r, sym, smooth));
            for (c, buf) in io.iter_mut().enumerate().take(ch) {
                if let Some(s) = buf.get_mut(i) {
                    *s *= if c % 2 == 0 { gl } else { gr };
                }
            }
            self.phase = (self.phase + inc).fract();
        }
    }
}

// =================================================================================================
// 3. ENVELOPER (Transient Shaper)
// =================================================================================================

const ENV_THRESH: usize = 0;
const ENV_ATK_GAIN: usize = 1;
const ENV_ATK_TIME: usize = 2;
const ENV_REL_TIME: usize = 3;
const ENV_REL_GAIN: usize = 4;
const ENV_LOOKAHEAD: usize = 5;
const ENV_OUT: usize = 6;

static ENVELOPER_PARAMS: [ParamInfo; 7] = [
    lin("threshold", "Threshold", -100.0, 0.0, -40.0, Unit::Db),
    lin("attack_gain", "Attack Gain", -100.0, 100.0, 0.0, Unit::Percent),
    log("attack_time", "Attack Time", 1.0, 200.0, 20.0, Unit::Ms),
    log("release_time", "Release Time", 5.0, 2000.0, 200.0, Unit::Ms),
    lin("release_gain", "Release Gain", -100.0, 100.0, 0.0, Unit::Percent),
    lin("lookahead", "Lookahead", 0.0, 20.0, 1.0, Unit::Ms),
    lin("output_gain", "Out Level", -24.0, 24.0, 0.0, Unit::Db),
];

pub static ENVELOPER_INFO: PluginInfo = PluginInfo {
    id: "enveloper",
    name: "Enveloper",
    short_name: "Envel",
    category: Category::Dynamics,
    params: &ENVELOPER_PARAMS,
    is_instrument: false,
    audiosuite: true,
};

/// Dual-follower transient shaper (Attack & Release gain sculpting with lookahead).
pub struct Enveloper {
    p: Params,
    sr: f32,
    ch: usize,
    delay: Vec<Vec<f32>>,
    w_idx: usize,
    la: usize,
    fast_env: f32,
    slow_env: f32,
    rel_env: f32,
    out_sm: Smoother,
}

impl Default for Enveloper {
    fn default() -> Self {
        Self::new()
    }
}

impl Enveloper {
    pub fn new() -> Self {
        Self {
            p: Params::new(&ENVELOPER_PARAMS),
            sr: 48_000.0,
            ch: 2,
            delay: Vec::new(),
            w_idx: 0,
            la: 48,
            fast_env: 0.0,
            slow_env: 0.0,
            rel_env: 0.0,
            out_sm: Smoother::new(1.0),
        }
    }

    fn update(&mut self) {
        self.out_sm.set(db_to_gain(self.p.v(ENV_OUT)));
        let max_la = self.delay.first().map_or(1, |d| d.len().saturating_sub(1));
        self.la = ((self.p.v(ENV_LOOKAHEAD).clamp(0.0, 20.0) * 0.001) * self.sr).round() as usize;
        self.la = self.la.min(max_la);
    }
}

impl Plugin for Enveloper {
    param_plumbing!(ENVELOPER_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        let ring = ((0.025 * self.sr).ceil() as usize).max(64);
        self.delay = vec![vec![0.0; ring]; self.ch];
        self.out_sm.set_time(10.0, self.sr);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        for d in &mut self.delay {
            d.fill(0.0);
        }
        self.w_idx = 0;
        self.fast_env = 0.0;
        self.slow_env = 0.0;
        self.rel_env = 0.0;
        self.out_sm.snap();
    }

    fn latency(&self) -> usize {
        self.la
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len()).min(self.delay.len());
        let frames = frames_in(io, frames, ch);
        if frames == 0 || ch == 0 {
            return;
        }
        let ring = self.delay[0].len();
        let thresh = db_to_gain(self.p.v(ENV_THRESH));
        let atk_gain = (self.p.v(ENV_ATK_GAIN) / 100.0).clamp(-1.0, 1.0);
        let rel_gain = (self.p.v(ENV_REL_GAIN) / 100.0).clamp(-1.0, 1.0);
        let atk_c = (-1.0 / (self.p.v(ENV_ATK_TIME).max(1.0) * 0.001 * self.sr)).exp();
        let fast_c = (-1.0 / (0.0015 * self.sr)).exp();
        let rel_c = (-1.0 / (self.p.v(ENV_REL_TIME).max(5.0) * 0.001 * self.sr)).exp();

        for i in 0..frames {
            let out_g = self.out_sm.next();
            let r_idx = (self.w_idx + ring - self.la) % ring;
            let mut pk = 0.0f32;
            for (c, buf) in io.iter().enumerate().take(ch) {
                let raw = buf.get(i).copied().unwrap_or(0.0);
                let x = if raw.is_finite() { raw } else { 0.0 };
                self.delay[c][self.w_idx] = x;
                pk = pk.max(x.abs());
            }
            self.fast_env = fast_c * self.fast_env + (1.0 - fast_c) * pk;
            self.slow_env = atk_c * self.slow_env + (1.0 - atk_c) * pk;
            self.rel_env = rel_c * self.rel_env + (1.0 - rel_c) * pk;

            let mut shape_db = 0.0f32;
            if pk > thresh || self.rel_env > thresh {
                let denom = (self.slow_env + 1e-4).max(thresh);
                let trans = ((self.fast_env - self.slow_env) / denom).clamp(0.0, 1.5);
                let sustain = ((self.rel_env - self.fast_env) / (self.rel_env + 1e-4)).clamp(0.0, 1.5);
                shape_db = trans * atk_gain * 14.0 + sustain * rel_gain * 14.0;
            }
            let gain = db_to_gain(shape_db.clamp(-24.0, 24.0)) * out_g;
            for (c, buf) in io.iter_mut().enumerate().take(ch) {
                if let Some(slot) = buf.get_mut(i) {
                    *slot = self.delay[c][r_idx] * gain;
                }
            }
            self.w_idx = (self.w_idx + 1) % ring;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echo_produces_delayed_repeat() {
        let mut e = Echo::new();
        e.prepare(48_000.0, 512, 2);
        e.set_param("dry", 0.0);
        e.set_param("wet", 100.0);
        e.set_param("note", 0.0); // 1/16 @ 120 bpm = 0.125 s = 6000 samples
        let mut imp = vec![vec![0.0; 512]; 2];
        imp[0][0] = 1.0;
        imp[1][0] = 1.0;
        e.process(&mut imp, 512);
        let mut peak_later = 0.0f32;
        for _ in 0..14 {
            let mut z = vec![vec![0.0; 512]; 2];
            e.process(&mut z, 512);
            peak_later = peak_later.max(z[0].iter().fold(0.0f32, |m, v| m.max(v.abs())));
        }
        assert!(peak_later > 0.5, "expected echo repeat, got {peak_later}");
    }

    #[test]
    fn tremolo_modulates_stereo_amplitude() {
        let mut t = Tremolo::new();
        t.prepare(48_000.0, 512, 2);
        t.set_param("sync", 0.0);
        t.set_param("rate", 10.0);
        t.set_param("depth", 100.0);
        let mut io = vec![vec![1.0; 512]; 2];
        t.process(&mut io, 512);
        let diff = (io[0][0] - io[1][0]).abs();
        assert!(diff > 0.2, "expected L/R phase offset at 180 deg, got diff {diff}");
    }

    #[test]
    fn enveloper_boosts_transient_attack() {
        let mut env = Enveloper::new();
        env.prepare(48_000.0, 512, 1);
        env.set_param("attack_gain", 100.0);
        env.set_param("lookahead", 0.0);
        let mut io = vec![vec![0.5; 512]];
        env.process(&mut io, 512);
        let peak = io[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.55, "expected boosted transient peak > 0.55, got {peak}");
    }
}
