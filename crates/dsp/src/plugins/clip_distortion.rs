//! Clip Distortion: asymmetric waveshaper distortion with pre-clip Tone HPF, post-clip
//! Clip Filter LPF, Dry/Wet Mix, final Low-Pass Filter, High Shelving EQ, and Output Gain.

use crate::biquad::{Biquad, FilterType};
use crate::params::{Params, lin, log, param_plumbing};
use crate::util::{Smoother, frames_in, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit, db_to_gain};

const INPUT_GAIN: usize = 0;
const DRIVE: usize = 1;
const TONE: usize = 2;
const CLIP_FILTER: usize = 3;
const SYMMETRY: usize = 4;
const MIX: usize = 5;
const LP_FILTER: usize = 6;
const HS_FREQ: usize = 7;
const HS_GAIN: usize = 8;
const OUTPUT_GAIN: usize = 9;

static CLIP_DIST_PARAMS: [ParamInfo; 10] = [
    lin("input_gain", "Input Gain", -30.0, 30.0, 0.0, Unit::Db),
    lin("drive", "Drive", 0.0, 50.0, 15.0, Unit::Db),
    log("tone", "Tone", 20.0, 20000.0, 170.0, Unit::Hz),
    log("clip_filter", "Clip Filter", 20.0, 20000.0, 4400.0, Unit::Hz),
    lin("symmetry", "Symmetry", -100.0, 100.0, 0.0, Unit::Percent),
    lin("mix", "Mix", 0.0, 100.0, 50.0, Unit::Percent),
    log("lp_filter", "LP Filter", 20.0, 20000.0, 5300.0, Unit::Hz),
    log("high_shelf_freq", "High Shelving", 20.0, 20000.0, 980.0, Unit::Hz),
    lin("high_shelf_gain", "Gain", -30.0, 30.0, 0.0, Unit::Db),
    lin("output_gain", "Output Gain", -30.0, 30.0, 0.0, Unit::Db),
];

pub static CLIP_DIST_INFO: PluginInfo = PluginInfo {
    id: "clip_distortion",
    name: "Clip Distortion",
    short_name: "ClipDst",
    category: Category::Harmonic,
    params: &CLIP_DIST_PARAMS,
    is_instrument: false,
    audiosuite: true,
};

/// Asymmetric waveshaping distortion with tone/clip filters and high shelving.
pub struct ClipDistortion {
    p: Params,
    sr: f32,
    ch: usize,
    tone_hp: Vec<Biquad>,
    clip_lp: Vec<Biquad>,
    final_lp: Vec<Biquad>,
    high_shelf: Vec<Biquad>,
    in_gain: Smoother,
    drive: Smoother,
    out_gain: Smoother,
    mix: Smoother,
}

impl Default for ClipDistortion {
    fn default() -> Self {
        Self::new()
    }
}

impl ClipDistortion {
    pub fn new() -> Self {
        Self {
            p: Params::new(&CLIP_DIST_PARAMS),
            sr: 48_000.0,
            ch: 2,
            tone_hp: Vec::new(),
            clip_lp: Vec::new(),
            final_lp: Vec::new(),
            high_shelf: Vec::new(),
            in_gain: Smoother::new(1.0),
            drive: Smoother::new(db_to_gain(15.0)),
            out_gain: Smoother::new(1.0),
            mix: Smoother::new(0.5),
        }
    }

    fn update(&mut self) {
        self.in_gain.set(db_to_gain(self.p.v(INPUT_GAIN)));
        self.drive.set(db_to_gain(self.p.v(DRIVE)));
        self.out_gain.set(db_to_gain(self.p.v(OUTPUT_GAIN)));
        self.mix.set((self.p.v(MIX) / 100.0).clamp(0.0, 1.0));
        let sr = self.sr;
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let tone = self.p.v(TONE).clamp(20.0, sr * 0.45);
        let cfilt = self.p.v(CLIP_FILTER).clamp(20.0, sr * 0.45);
        let lpf = self.p.v(LP_FILTER).clamp(20.0, sr * 0.45);
        let hsf = self.p.v(HS_FREQ).clamp(20.0, sr * 0.45);
        let hsg = self.p.v(HS_GAIN);
        for b in &mut self.tone_hp {
            b.set(FilterType::HighPass, tone, q, 0.0, sr);
        }
        for b in &mut self.clip_lp {
            b.set(FilterType::LowPass, cfilt, q, 0.0, sr);
        }
        for b in &mut self.final_lp {
            b.set(FilterType::LowPass, lpf, q, 0.0, sr);
        }
        for b in &mut self.high_shelf {
            b.set(FilterType::HighShelf, hsf, q, hsg, sr);
        }
    }
}

/// Evaluates the asymmetric soft-clip transfer function at input `x` with linear `drive` and `sym` (`-1..1`).
#[inline]
pub fn clip_shape(x: f32, drive: f32, sym: f32) -> f32 {
    let bias = sym * 0.65;
    let shaped = (x * drive + bias).tanh() - bias.tanh();
    shaped.clamp(-1.0, 1.0)
}

impl Plugin for ClipDistortion {
    param_plumbing!(CLIP_DIST_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.tone_hp = vec![Biquad::default(); self.ch];
        self.clip_lp = vec![Biquad::default(); self.ch];
        self.final_lp = vec![Biquad::default(); self.ch];
        self.high_shelf = vec![Biquad::default(); self.ch];
        self.in_gain.set_time(10.0, self.sr);
        self.drive.set_time(10.0, self.sr);
        self.out_gain.set_time(10.0, self.sr);
        self.mix.set_time(10.0, self.sr);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        for b in self.tone_hp.iter_mut().chain(self.clip_lp.iter_mut()).chain(self.final_lp.iter_mut()).chain(self.high_shelf.iter_mut()) {
            b.reset();
        }
        self.in_gain.snap();
        self.drive.snap();
        self.out_gain.snap();
        self.mix.snap();
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len()).min(self.tone_hp.len());
        let frames = frames_in(io, frames, ch);
        if frames == 0 || ch == 0 {
            return;
        }
        let sym = (self.p.v(SYMMETRY) / 100.0).clamp(-1.0, 1.0);
        let use_hs = self.p.v(HS_GAIN).abs() > 0.05;
        let use_lpf = self.p.v(LP_FILTER) < 19_500.0;

        for i in 0..frames {
            let ig = self.in_gain.next();
            let drv = self.drive.next();
            let og = self.out_gain.next();
            let wet = self.mix.next();
            let dry = 1.0 - wet;

            for (c, buf) in io.iter_mut().enumerate().take(ch) {
                let raw = buf.get(i).copied().unwrap_or(0.0);
                let x = if raw.is_finite() { raw * ig } else { 0.0 };
                let pre = self.tone_hp[c].process_sample(x);
                let clipped = clip_shape(pre, drv, sym);
                let post = self.clip_lp[c].process_sample(clipped);
                let mut y = dry * x + wet * post;
                if use_lpf {
                    y = self.final_lp[c].process_sample(y);
                }
                if use_hs {
                    y = self.high_shelf[c].process_sample(y);
                }
                if let Some(slot) = buf.get_mut(i) {
                    *slot = y * og;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_distortion_saturates_signal_and_respects_mix() {
        let mut cd = ClipDistortion::new();
        cd.prepare(48_000.0, 512, 2);
        assert!(cd.set_param("drive", 30.0));
        assert!(cd.set_param("mix", 100.0));
        assert!(cd.set_param("symmetry", -25.0));

        let s: Vec<f32> = (0..512).map(|i| 0.5 * (std::f32::consts::TAU * 440.0 * i as f32 / 48_000.0).sin()).collect();
        let mut io = vec![s.clone(), s];
        cd.process(&mut io, 512);
        let peak = io[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.2 && peak <= 1.2, "unexpected clipped peak: {peak}");
    }
}
