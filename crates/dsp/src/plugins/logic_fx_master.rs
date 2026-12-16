//! 4-Band `Multipressor` and realtime monophonic `Pitch Correction` plugins.

use crate::biquad::{Biquad, FilterType};
use crate::params::{Params, choice, lin, log, param_plumbing, toggle};
use crate::util::{Smoother, frames_in, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit, db_to_gain, gain_to_db};

// =================================================================================================
// 1. MULTIPRESSOR (4-Band Multiband Compressor)
// =================================================================================================

const MP_X1: usize = 0;
const MP_X2: usize = 1;
const MP_X3: usize = 2;
const MP_OUT: usize = 3;
const MP_AUTOGAIN: usize = 4;
// Bands 0..4 start at index 5, 7 params each: (thresh, ratio, attack, release, makeup, bypass, solo) -> 5 + 28 = 33 params.

static MULTIPRESSOR_PARAMS: [ParamInfo; 33] = [
    log("xover1", "Crossover 1", 40.0, 500.0, 160.0, Unit::Hz),
    log("xover2", "Crossover 2", 300.0, 4000.0, 1100.0, Unit::Hz),
    log("xover3", "Crossover 3", 2000.0, 16000.0, 7500.0, Unit::Hz),
    lin("output_gain", "Output", -24.0, 24.0, 0.0, Unit::Db),
    toggle("autogain", "Autogain", false),
    // Band 1 (Low)
    lin("b1_thresh", "B1 Threshold", -60.0, 0.0, -18.0, Unit::Db),
    log("b1_ratio", "B1 Ratio", 1.0, 20.0, 2.5, Unit::Ratio),
    log("b1_attack", "B1 Attack", 0.5, 100.0, 2.0, Unit::Ms),
    log("b1_release", "B1 Release", 10.0, 2000.0, 61.0, Unit::Ms),
    lin("b1_makeup", "B1 Makeup", -18.0, 18.0, 0.0, Unit::Db),
    toggle("b1_bypass", "B1 Bypass", false),
    toggle("b1_solo", "B1 Solo", false),
    // Band 2 (Low-Mid)
    lin("b2_thresh", "B2 Threshold", -60.0, 0.0, -15.0, Unit::Db),
    log("b2_ratio", "B2 Ratio", 1.0, 20.0, 2.0, Unit::Ratio),
    log("b2_attack", "B2 Attack", 0.5, 100.0, 2.0, Unit::Ms),
    log("b2_release", "B2 Release", 10.0, 2000.0, 49.0, Unit::Ms),
    lin("b2_makeup", "B2 Makeup", -18.0, 18.0, 0.0, Unit::Db),
    toggle("b2_bypass", "B2 Bypass", false),
    toggle("b2_solo", "B2 Solo", false),
    // Band 3 (High-Mid)
    lin("b3_thresh", "B3 Threshold", -60.0, 0.0, -15.0, Unit::Db),
    log("b3_ratio", "B3 Ratio", 1.0, 20.0, 2.0, Unit::Ratio),
    log("b3_attack", "B3 Attack", 0.5, 100.0, 2.0, Unit::Ms),
    log("b3_release", "B3 Release", 10.0, 2000.0, 49.0, Unit::Ms),
    lin("b3_makeup", "B3 Makeup", -18.0, 18.0, 0.0, Unit::Db),
    toggle("b3_bypass", "B3 Bypass", false),
    toggle("b3_solo", "B3 Solo", false),
    // Band 4 (High)
    lin("b4_thresh", "B4 Threshold", -60.0, 0.0, -12.0, Unit::Db),
    log("b4_ratio", "B4 Ratio", 1.0, 20.0, 2.0, Unit::Ratio),
    log("b4_attack", "B4 Attack", 0.5, 100.0, 2.0, Unit::Ms),
    log("b4_release", "B4 Release", 10.0, 2000.0, 49.0, Unit::Ms),
    lin("b4_makeup", "B4 Makeup", -18.0, 18.0, 0.0, Unit::Db),
    toggle("b4_bypass", "B4 Bypass", false),
    toggle("b4_solo", "B4 Solo", false),
];

pub static MULTIPRESSOR_INFO: PluginInfo = PluginInfo {
    id: "multipressor",
    name: "Multipressor",
    short_name: "MultiP",
    category: Category::Dynamics,
    params: &MULTIPRESSOR_PARAMS,
    is_instrument: false,
    audiosuite: true,
};

#[derive(Debug, Clone, Copy, Default)]
struct XoverCh {
    lp1: Biquad,
    hp1: Biquad,
    lp2: Biquad,
    hp2: Biquad,
    lp3: Biquad,
    hp3: Biquad,
}

/// 4-band multiband compressor with adjustable crossovers, per-band dynamics, bypass & solo.
pub struct Multipressor {
    p: Params,
    sr: f32,
    ch: usize,
    xover: Vec<XoverCh>,
    env: [f32; 4],
    out_sm: Smoother,
    gr_meter: f32,
}

impl Default for Multipressor {
    fn default() -> Self {
        Self::new()
    }
}

impl Multipressor {
    pub fn new() -> Self {
        Self {
            p: Params::new(&MULTIPRESSOR_PARAMS),
            sr: 48_000.0,
            ch: 2,
            xover: Vec::new(),
            env: [0.0; 4],
            out_sm: Smoother::new(1.0),
            gr_meter: 0.0,
        }
    }

    fn update(&mut self) {
        self.out_sm.set(db_to_gain(self.p.v(MP_OUT)));
        let sr = self.sr;
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let x1 = self.p.v(MP_X1).clamp(40.0, 500.0);
        let x2 = self.p.v(MP_X2).clamp(x1 + 40.0, 4000.0);
        let x3 = self.p.v(MP_X3).clamp(x2 + 100.0, (sr * 0.45).min(16000.0));
        for xc in &mut self.xover {
            xc.lp1.set(FilterType::LowPass, x1, q, 0.0, sr);
            xc.hp1.set(FilterType::HighPass, x1, q, 0.0, sr);
            xc.lp2.set(FilterType::LowPass, x2, q, 0.0, sr);
            xc.hp2.set(FilterType::HighPass, x2, q, 0.0, sr);
            xc.lp3.set(FilterType::LowPass, x3, q, 0.0, sr);
            xc.hp3.set(FilterType::HighPass, x3, q, 0.0, sr);
        }
    }
}

impl Plugin for Multipressor {
    param_plumbing!(MULTIPRESSOR_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.xover = vec![XoverCh::default(); self.ch];
        self.out_sm.set_time(10.0, self.sr);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        for xc in &mut self.xover {
            xc.lp1.reset();
            xc.hp1.reset();
            xc.lp2.reset();
            xc.hp2.reset();
            xc.lp3.reset();
            xc.hp3.reset();
        }
        self.env = [0.0; 4];
        self.gr_meter = 0.0;
        self.out_sm.snap();
    }

    fn gain_reduction_db(&self) -> f32 {
        self.gr_meter
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len()).min(self.xover.len());
        let frames = frames_in(io, frames, ch);
        if frames == 0 || ch == 0 {
            return;
        }
        let autogain = self.p.v(MP_AUTOGAIN) >= 0.5;
        let mut thresh = [0.0f32; 4];
        let mut ratio = [1.0f32; 4];
        let mut atk_c = [0.0f32; 4];
        let mut rel_c = [0.0f32; 4];
        let mut makeup = [1.0f32; 4];
        let mut bypass = [false; 4];
        let mut solo = [false; 4];
        let mut any_solo = false;
        for b in 0..4 {
            let base = 5 + b * 7;
            thresh[b] = self.p.v(base);
            ratio[b] = self.p.v(base + 1).max(1.0);
            atk_c[b] = (-1.0 / (self.p.v(base + 2).max(0.5) * 0.001 * self.sr)).exp();
            rel_c[b] = (-1.0 / (self.p.v(base + 3).max(10.0) * 0.001 * self.sr)).exp();
            let auto_db = if autogain { (-thresh[b] * (1.0 - 1.0 / ratio[b]) * 0.3).clamp(0.0, 12.0) } else { 0.0 };
            makeup[b] = db_to_gain(self.p.v(base + 4) + auto_db);
            bypass[b] = self.p.v(base + 5) >= 0.5;
            solo[b] = self.p.v(base + 6) >= 0.5;
            any_solo |= solo[b];
        }

        let mut max_gr = 0.0f32;
        for i in 0..frames {
            let out_g = self.out_sm.next();
            let mut band_s = [[0.0f32; 4]; 2];
            let mut band_pk = [0.0f32; 4];
            let nch = ch.min(2);
            for (c, buf) in io.iter().enumerate().take(nch) {
                let raw = buf.get(i).copied().unwrap_or(0.0);
                let x = if raw.is_finite() { raw } else { 0.0 };
                let xc = &mut self.xover[c];
                let b0 = xc.lp1.process_sample(x);
                let hi1 = xc.hp1.process_sample(x);
                let b1 = xc.lp2.process_sample(hi1);
                let hi2 = xc.hp2.process_sample(hi1);
                let b2 = xc.lp3.process_sample(hi2);
                let b3 = xc.hp3.process_sample(hi2);
                let arr = [b0, b1, b2, b3];
                band_s[c] = arr;
                for b in 0..4 {
                    band_pk[b] = band_pk[b].max(arr[b].abs());
                }
            }

            let mut band_g = [1.0f32; 4];
            for b in 0..4 {
                let pk = band_pk[b];
                let c = if pk > self.env[b] { atk_c[b] } else { rel_c[b] };
                self.env[b] = c * self.env[b] + (1.0 - c) * pk;
                if any_solo && !solo[b] {
                    band_g[b] = 0.0;
                } else if bypass[b] {
                    band_g[b] = 1.0;
                } else {
                    let db = gain_to_db(self.env[b].max(1e-6));
                    let over = (db - thresh[b]).max(0.0);
                    let gr_db = over * (1.0 - 1.0 / ratio[b]);
                    max_gr = max_gr.max(gr_db);
                    band_g[b] = db_to_gain(-gr_db) * makeup[b];
                }
            }

            for (c, buf) in io.iter_mut().enumerate().take(nch) {
                let sum = band_s[c][0] * band_g[0] + band_s[c][1] * band_g[1] + band_s[c][2] * band_g[2] + band_s[c][3] * band_g[3];
                if let Some(slot) = buf.get_mut(i) {
                    *slot = sum * out_g;
                }
            }
        }
        self.gr_meter = max_gr;
    }
}

// =================================================================================================
// 2. PITCH CORRECTION (Realtime Scale-Quantized Pitch Corrector)
// =================================================================================================

pub const PC_ROOTS: &[&str] = &["None", "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
pub const PC_SCALES: &[&str] = &["Chromatic", "Major", "Natural Minor", "Pentatonic Maj", "Pentatonic Min", "Dorian", "Mixolydian"];

const PC_ROOT: usize = 0;
const PC_SCALE: usize = 1;
const PC_RESPONSE: usize = 2;
const PC_TOLERANCE: usize = 3;
const PC_DETUNE: usize = 4;
const PC_MASK: usize = 5;
const PC_CORRECTION: usize = 6;

static PITCH_CORR_PARAMS: [ParamInfo; 7] = [
    choice("root", "Root Note", PC_ROOTS, 0),
    choice("scale", "Scale", PC_SCALES, 0),
    lin("response", "Response", 0.0, 700.0, 80.0, Unit::Ms),
    lin("tolerance", "Tolerance", 0.0, 100.0, 10.0, Unit::Cents),
    lin("detune", "Detune", -100.0, 100.0, 0.0, Unit::Cents),
    lin("scale_mask", "Scale Mask", 0.0, 4095.0, 4095.0, Unit::None),
    lin("correction", "Correction", -100.0, 100.0, 0.0, Unit::Cents),
];

pub static PITCH_CORR_INFO: PluginInfo = PluginInfo {
    id: "pitch_correction",
    name: "Pitch Correction",
    short_name: "PitchC",
    category: Category::PitchShift,
    params: &PITCH_CORR_PARAMS,
    is_instrument: false,
    audiosuite: true,
};

/// Returns the 12-bit chromatic mask (bit `0` = C .. bit `11` = B) for a root & scale index.
pub fn scale_bitmask(root: usize, scale: usize) -> u16 {
    let intervals: &[u8] = match scale {
        1 => &[0, 2, 4, 5, 7, 9, 11],
        2 => &[0, 2, 3, 5, 7, 8, 10],
        3 => &[0, 2, 4, 7, 9],
        4 => &[0, 3, 5, 7, 10],
        5 => &[0, 2, 3, 5, 7, 9, 10],
        6 => &[0, 2, 4, 5, 7, 9, 10],
        _ => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    };
    let r = if root == 0 { 0 } else { (root - 1) % 12 };
    let mut mask = 0u16;
    for &iv in intervals {
        mask |= 1u16 << ((r + usize::from(iv)) % 12);
    }
    mask
}

/// Realtime autocorrelation pitch tracker + dual-grain Hann pitch shifter.
pub struct PitchCorrection {
    p: Params,
    sr: f32,
    ch: usize,
    ring: Vec<Vec<f32>>,
    mono: Vec<f32>,
    w_idx: usize,
    anal_tick: usize,
    phasor: f32,
    target_ratio: f32,
    cur_ratio: f32,
    corr_cents: f32,
}

impl Default for PitchCorrection {
    fn default() -> Self {
        Self::new()
    }
}

impl PitchCorrection {
    pub fn new() -> Self {
        Self {
            p: Params::new(&PITCH_CORR_PARAMS),
            sr: 48_000.0,
            ch: 2,
            ring: Vec::new(),
            mono: Vec::new(),
            w_idx: 0,
            anal_tick: 0,
            phasor: 0.0,
            target_ratio: 1.0,
            cur_ratio: 1.0,
            corr_cents: 0.0,
        }
    }

    fn update(&mut self) {}

    fn detect_and_snap(&mut self) {
        let len = self.mono.len();
        if len < 1024 {
            return;
        }
        // Simple zero-alloc autocorrelation over vocal/melodic range (75 Hz .. 900 Hz).
        let min_lag = ((self.sr / 900.0) as usize).max(20);
        let max_lag = ((self.sr / 75.0) as usize).min(len / 2 - 2);
        let win = 512usize.min(len / 2);

        let mut energy = 0.0f32;
        for k in 0..win {
            let s = self.mono[(self.w_idx + len - 1 - k) % len];
            energy += s * s;
        }
        if energy < 1e-4 {
            self.target_ratio = 1.0;
            self.corr_cents = 0.0;
            return;
        }

        let mut best_lag = 0usize;
        let mut best_corr = 0.0f32;
        for lag in (min_lag..=max_lag).step_by(2) {
            let mut sum = 0.0f32;
            for k in (0..win).step_by(2) {
                let a = self.mono[(self.w_idx + len - 1 - k) % len];
                let b = self.mono[(self.w_idx + len - 1 - k - lag) % len];
                sum += a * b;
            }
            if sum > best_corr {
                best_corr = sum;
                best_lag = lag;
            }
        }
        if best_lag == 0 || best_corr < energy * 0.22 {
            self.target_ratio = 1.0;
            self.corr_cents = 0.0;
            return;
        }

        let freq = self.sr / best_lag as f32;
        let midi_f = 69.0 + 12.0 * (freq / 440.0).log2();
        let mask = (self.p.v(PC_MASK).round().clamp(0.0, 4095.0)) as u16;
        if mask == 0 {
            self.target_ratio = 1.0;
            self.corr_cents = 0.0;
            return;
        }

        // Find nearest enabled pitch class in `mask`.
        let base_n = midi_f.round() as i32;
        let mut best_diff = 1200.0f32;
        for d in -6..=6 {
            let cand = base_n + d;
            let pc = cand.rem_euclid(12) as u16;
            if (mask & (1u16 << pc)) != 0 {
                let diff_c = (cand as f32 - midi_f) * 100.0;
                if diff_c.abs() < best_diff.abs() {
                    best_diff = diff_c;
                }
            }
        }
        let tol = self.p.v(PC_TOLERANCE).clamp(0.0, 100.0);
        let detune = self.p.v(PC_DETUNE).clamp(-100.0, 100.0);
        let manual_corr = self.p.v(PC_CORRECTION).clamp(-100.0, 100.0);
        let shift_c = if best_diff.abs() <= tol { detune + manual_corr } else { best_diff + detune + manual_corr };
        self.corr_cents = shift_c;
        self.target_ratio = 2.0f32.powf((shift_c / 1200.0).clamp(-0.5, 0.5));
    }
}

impl Plugin for PitchCorrection {
    param_plumbing!(PITCH_CORR_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        let ring_len = ((0.08 * self.sr).ceil() as usize).max(2048);
        self.ring = vec![vec![0.0; ring_len]; self.ch];
        self.mono = vec![0.0; ring_len];
        self.reset();
    }

    fn reset(&mut self) {
        for r in &mut self.ring {
            r.fill(0.0);
        }
        self.mono.fill(0.0);
        self.w_idx = 0;
        self.anal_tick = 0;
        self.phasor = 0.0;
        self.target_ratio = 1.0;
        self.cur_ratio = 1.0;
        self.corr_cents = 0.0;
    }

    fn gain_reduction_db(&self) -> f32 {
        // Expose live correction cents magnitude for UI feedback if needed.
        self.corr_cents.abs() * 0.1
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len()).min(self.ring.len());
        let frames = frames_in(io, frames, ch);
        if frames == 0 || ch == 0 {
            return;
        }
        let ring_len = self.mono.len();
        let grain = (0.030 * self.sr).clamp(256.0, (ring_len as f32) * 0.45);
        let resp_ms = self.p.v(PC_RESPONSE).clamp(0.0, 700.0);
        let smooth_c = if resp_ms < 1.0 { 0.0 } else { (-1.0 / (resp_ms * 0.001 * self.sr)).exp() };
        let _ = (self.p.v(PC_ROOT), self.p.v(PC_SCALE));

        for i in 0..frames {
            let mut m = 0.0f32;
            for (c, buf) in io.iter().enumerate().take(ch) {
                let raw = buf.get(i).copied().unwrap_or(0.0);
                let x = if raw.is_finite() { raw } else { 0.0 };
                self.ring[c][self.w_idx] = x;
                m += x;
            }
            self.mono[self.w_idx] = m / ch as f32;
            self.anal_tick += 1;
            if self.anal_tick >= 256 {
                self.anal_tick = 0;
                self.detect_and_snap();
            }

            self.cur_ratio = smooth_c * self.cur_ratio + (1.0 - smooth_c) * self.target_ratio;
            if (self.cur_ratio - 1.0).abs() > 1e-4 {
                let inc = (1.0 - self.cur_ratio) / grain;
                self.phasor = (self.phasor + inc).rem_euclid(1.0);
                let p0 = self.phasor;
                let p1 = (p0 + 0.5).fract();
                let w0 = 0.5 - 0.5 * (std::f32::consts::TAU * p0).cos();
                let w1 = 0.5 - 0.5 * (std::f32::consts::TAU * p1).cos();
                let d0 = p0 * grain;
                let d1 = p1 * grain;
                let r0 = (self.w_idx as f32 + ring_len as f32 - d0).rem_euclid(ring_len as f32);
                let r1 = (self.w_idx as f32 + ring_len as f32 - d1).rem_euclid(ring_len as f32);
                let (i0, f0) = (r0 as usize % ring_len, r0.fract());
                let (i1, f1) = (r1 as usize % ring_len, r1.fract());
                let n0 = (i0 + 1) % ring_len;
                let n1 = (i1 + 1) % ring_len;
                for (c, buf) in io.iter_mut().enumerate().take(ch) {
                    let s0 = self.ring[c][i0] * (1.0 - f0) + self.ring[c][n0] * f0;
                    let s1 = self.ring[c][i1] * (1.0 - f1) + self.ring[c][n1] * f1;
                    if let Some(slot) = buf.get_mut(i) {
                        *slot = s0 * w0 + s1 * w1;
                    }
                }
            }
            self.w_idx = (self.w_idx + 1) % ring_len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multipressor_compresses_loud_signal() {
        let mut mp = Multipressor::new();
        mp.prepare(48_000.0, 512, 2);
        mp.set_param("b2_thresh", -24.0);
        mp.set_param("b2_ratio", 6.0);
        for blk in 0..8 {
            let s: Vec<f32> = (0..512).map(|i| 0.8 * (std::f32::consts::TAU * 500.0 * (blk * 512 + i) as f32 / 48_000.0).sin()).collect();
            let mut io = vec![s.clone(), s];
            mp.process(&mut io, 512);
        }
        assert!(mp.gain_reduction_db() > 2.0, "expected multiband GR > 2 dB, got {}", mp.gain_reduction_db());
    }

    #[test]
    fn pitch_correction_runs_cleanly_on_detuned_sine() {
        let mut pc = PitchCorrection::new();
        pc.prepare(48_000.0, 512, 1);
        pc.set_param("response", 10.0);
        pc.set_param("tolerance", 0.0);
        // 452 Hz is ~46 cents sharp of A4 (440 Hz).
        for blk in 0..8 {
            let s: Vec<f32> = (0..512).map(|i| 0.6 * (std::f32::consts::TAU * 452.0 * (blk * 512 + i) as f32 / 48_000.0).sin()).collect();
            let mut io = vec![s];
            pc.process(&mut io, 512);
            assert!(io[0].iter().all(|x| x.is_finite()));
        }
        assert!(pc.corr_cents.abs() > 10.0, "expected pitch correction shift on 452 Hz, got {} cents", pc.corr_cents);
    }
}
