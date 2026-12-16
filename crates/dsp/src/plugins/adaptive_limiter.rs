//! Adaptive Limiter: lookahead brickwall mastering limiter with DC offset removal and optional
//! 4x inter-sample True Peak detection.

use crate::params::{Params, lin, param_plumbing, toggle};
use crate::util::{Smoother, frames_in, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit, db_to_gain, gain_to_db};

const GAIN: usize = 0;
const CEILING: usize = 1;
const LOOKAHEAD: usize = 2;
const REMOVE_DC: usize = 3;
const TRUE_PEAK: usize = 4;

static ADLIM_PARAMS: [ParamInfo; 5] = [
    lin("gain", "Gain", 0.0, 12.0, 0.0, Unit::Db),
    lin("ceiling", "Out Ceiling", -2.0, 0.0, -0.1, Unit::Db),
    lin("lookahead", "Lookahead", 20.0, 200.0, 50.0, Unit::Ms),
    toggle("remove_dc", "Remove DC Offset", true),
    toggle("true_peak", "True Peak Detection", false),
];

pub static ADLIM_INFO: PluginInfo = PluginInfo {
    id: "adaptive_limiter",
    name: "Adaptive Limiter",
    short_name: "AdLim",
    category: Category::Dynamics,
    params: &ADLIM_PARAMS,
    is_instrument: false,
    audiosuite: true,
};

const MAX_LA_MS: f32 = 200.0;

#[derive(Debug, Clone, Copy, Default)]
struct DcBlock {
    x1: f32,
    y1: f32,
}

impl DcBlock {
    #[inline]
    fn process(&mut self, x: f32, r: f32) -> f32 {
        let y = x - self.x1 + r * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct TpHist {
    h: [f32; 4],
}

impl TpHist {
    /// Pushes `x` and returns the 4x Catmull-Rom inter-sample peak across `[h1, h2]`.
    #[inline]
    fn push_peak(&mut self, x: f32) -> f32 {
        self.h[0] = self.h[1];
        self.h[1] = self.h[2];
        self.h[2] = self.h[3];
        self.h[3] = x;
        let (x0, x1, x2, x3) = (self.h[0], self.h[1], self.h[2], self.h[3]);
        let mut pk = x1.abs().max(x2.abs());
        for &t in &[0.25f32, 0.5, 0.75] {
            let c1 = 0.5 * (x2 - x0);
            let c2 = x0 - 2.5 * x1 + 2.0 * x2 - 0.5 * x3;
            let c3 = 0.5 * (x3 - x0) + 1.5 * (x1 - x2);
            let y = ((c3 * t + c2) * t + c1) * t + x1;
            pk = pk.max(y.abs());
        }
        pk
    }
}

/// Lookahead adaptive brickwall limiter.
pub struct AdaptiveLimiter {
    p: Params,
    sr: f32,
    ch: usize,
    max_la: usize,
    la: usize,
    delay: Vec<Vec<f32>>,
    w_idx: usize,
    dc: Vec<DcBlock>,
    tp: Vec<TpHist>,
    dc_r: f32,
    gain_sm: Smoother,
    ceil_sm: Smoother,
    env_gain: f32,
    hold_gain: f32,
    hold_left: usize,
    gr_meter: f32,
}

impl Default for AdaptiveLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl AdaptiveLimiter {
    pub fn new() -> Self {
        Self {
            p: Params::new(&ADLIM_PARAMS),
            sr: 48_000.0,
            ch: 2,
            max_la: 9600,
            la: 2400,
            delay: Vec::new(),
            w_idx: 0,
            dc: Vec::new(),
            tp: Vec::new(),
            dc_r: 0.9987,
            gain_sm: Smoother::new(1.0),
            ceil_sm: Smoother::new(db_to_gain(-0.1)),
            env_gain: 1.0,
            hold_gain: 1.0,
            hold_left: 0,
            gr_meter: 0.0,
        }
    }

    fn update(&mut self) {
        self.gain_sm.set(db_to_gain(self.p.v(GAIN)));
        self.ceil_sm.set(db_to_gain(self.p.v(CEILING)));
        let want_la = ((self.p.v(LOOKAHEAD).clamp(20.0, MAX_LA_MS) * 0.001) * self.sr).round() as usize;
        self.la = want_la.clamp(1, self.max_la.max(1));
    }
}

impl Plugin for AdaptiveLimiter {
    param_plumbing!(ADLIM_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.max_la = ((MAX_LA_MS * 0.001 * self.sr).ceil() as usize).max(16);
        let ring = self.max_la + 1;
        self.delay = vec![vec![0.0; ring]; self.ch];
        self.dc = vec![DcBlock::default(); self.ch];
        self.tp = vec![TpHist::default(); self.ch];
        self.dc_r = (1.0 - std::f32::consts::TAU * 10.0 / self.sr).clamp(0.9, 0.9999);
        self.gain_sm.set_time(15.0, self.sr);
        self.ceil_sm.set_time(15.0, self.sr);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        for d in &mut self.delay {
            d.fill(0.0);
        }
        for d in &mut self.dc {
            *d = DcBlock::default();
        }
        for t in &mut self.tp {
            *t = TpHist::default();
        }
        self.w_idx = 0;
        self.env_gain = 1.0;
        self.hold_gain = 1.0;
        self.hold_left = 0;
        self.gr_meter = 0.0;
        self.gain_sm.snap();
        self.ceil_sm.snap();
    }

    fn latency(&self) -> usize {
        self.la
    }

    fn gain_reduction_db(&self) -> f32 {
        self.gr_meter
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len()).min(self.delay.len());
        let frames = frames_in(io, frames, ch);
        if frames == 0 || ch == 0 {
            return;
        }
        let ring = self.delay[0].len();
        let remove_dc = self.p.v(REMOVE_DC) >= 0.5;
        let true_peak = self.p.v(TRUE_PEAK) >= 0.5;
        let atk_coeff = (-1.0 / (self.la as f32 * 0.25).max(1.0)).exp();
        let fast_rel = (-1.0 / (0.045 * self.sr).max(1.0)).exp();
        let slow_rel = (-1.0 / (0.240 * self.sr).max(1.0)).exp();

        let mut min_g = 1.0f32;
        for i in 0..frames {
            let drv = self.gain_sm.next();
            let ceil = self.ceil_sm.next().max(1e-4);
            let r_idx = (self.w_idx + ring - self.la) % ring;

            let mut peak = 0.0f32;
            for (c, buf) in io.iter().enumerate().take(ch) {
                let mut x = buf.get(i).copied().unwrap_or(0.0);
                if !x.is_finite() {
                    x = 0.0;
                }
                if remove_dc {
                    x = self.dc[c].process(x, self.dc_r);
                }
                x *= drv;
                self.delay[c][self.w_idx] = x;
                let pk = if true_peak { self.tp[c].push_peak(x) } else { x.abs() };
                peak = peak.max(pk);
            }

            let req = if peak > ceil { ceil / peak } else { 1.0 };
            if req < self.hold_gain {
                self.hold_gain = req;
                self.hold_left = self.la;
            } else if self.hold_left > 0 {
                self.hold_left -= 1;
            } else {
                self.hold_gain = req;
            }

            let target = self.hold_gain.min(req);
            if target < self.env_gain {
                self.env_gain = atk_coeff * self.env_gain + (1.0 - atk_coeff) * target;
            } else {
                // Adaptive release: deeper limiting releases more smoothly; light limiting recovers briskly.
                let depth = (1.0 - self.env_gain).clamp(0.0, 1.0);
                let rel = fast_rel + (slow_rel - fast_rel) * depth;
                self.env_gain = rel * self.env_gain + (1.0 - rel) * target;
            }

            let g = self.env_gain.clamp(0.001, 1.0);
            if g < min_g {
                min_g = g;
            }
            for (c, buf) in io.iter_mut().enumerate().take(ch) {
                let delayed = self.delay[c][r_idx];
                if let Some(slot) = buf.get_mut(i) {
                    *slot = (delayed * g).clamp(-ceil, ceil);
                }
            }
            self.w_idx = (self.w_idx + 1) % ring;
        }
        self.gr_meter = (-gain_to_db(min_g)).max(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_limiter_enforces_ceiling_and_reports_gr() {
        let mut lim = AdaptiveLimiter::new();
        lim.prepare(48_000.0, 512, 2);
        assert!(lim.set_param("gain", 12.0));
        assert!(lim.set_param("ceiling", -1.0));
        assert!(lim.set_param("lookahead", 20.0));
        let ceil_lin = db_to_gain(-1.0);

        let mut max_out = 0.0f32;
        for blk in 0..16 {
            let s: Vec<f32> = (0..512).map(|i| 0.7 * (std::f32::consts::TAU * 440.0 * (blk * 512 + i) as f32 / 48_000.0).sin()).collect();
            let mut io = vec![s.clone(), s];
            lim.process(&mut io, 512);
            for &v in &io[0] {
                max_out = max_out.max(v.abs());
            }
        }
        assert!(max_out <= ceil_lin + 1e-4, "output {max_out} exceeded ceiling {ceil_lin}");
        assert!(lim.gain_reduction_db() > 3.0, "expected gain reduction > 3 dB, got {}", lim.gain_reduction_db());
    }

    #[test]
    fn adaptive_limiter_removes_dc_offset() {
        let mut lim = AdaptiveLimiter::new();
        lim.prepare(48_000.0, 512, 1);
        assert!(lim.set_param("remove_dc", 1.0));
        assert!(lim.set_param("lookahead", 20.0));

        let mut last = 1.0f32;
        for _ in 0..40 {
            let mut io = vec![vec![0.5; 512]];
            lim.process(&mut io, 512);
            last = io[0][511].abs();
        }
        assert!(last < 0.05, "expected DC offset to decay near 0, got {last}");
    }
}
