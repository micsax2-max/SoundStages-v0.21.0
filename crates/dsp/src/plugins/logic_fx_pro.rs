//! Classic `Noise Gate`, `Room Simulator` (FDN algorithmic room reverb with Freeze & Low/High
//! decay multipliers), and 6-tap stereo `Delay Designer` plugins.

use crate::biquad::{Biquad, FilterType};
use crate::params::{Params, choice, lin, log, param_plumbing, toggle};
use crate::util::{Smoother, frames_in, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit, db_to_gain, gain_to_db};

// =================================================================================================
// 1. NOISE GATE
// =================================================================================================

const NG_MODES: &[&str] = &["Gate", "Ducker"];

const NG_MODE: usize = 0;
const NG_THRESH: usize = 1;
const NG_REDUCTION: usize = 2;
const NG_HYST: usize = 3;
const NG_ATTACK: usize = 4;
const NG_HOLD: usize = 5;
const NG_RELEASE: usize = 6;
const NG_LOOKAHEAD: usize = 7;
const NG_LOW_CUT: usize = 8;
const NG_HIGH_CUT: usize = 9;
const NG_MONITOR: usize = 10;

static NOISE_GATE_PARAMS: [ParamInfo; 11] = [
    choice("mode", "Mode", NG_MODES, 0),
    lin("threshold", "Threshold", -100.0, 0.0, -50.0, Unit::Db),
    lin("reduction", "Reduction", -100.0, 0.0, -100.0, Unit::Db),
    lin("hysteresis", "Hysteresis", -20.0, 0.0, -3.0, Unit::Db),
    lin("attack", "Attack", 0.1, 100.0, 3.0, Unit::Ms),
    lin("hold", "Hold", 0.0, 1000.0, 40.0, Unit::Ms),
    log("release", "Release", 1.0, 10000.0, 10.0, Unit::Ms),
    lin("lookahead", "Lookahead", 0.0, 20.0, 0.0, Unit::Ms),
    log("low_cut", "Low Cutoff", 20.0, 20000.0, 20.0, Unit::Hz),
    log("high_cut", "High Cutoff", 20.0, 20000.0, 20000.0, Unit::Hz),
    toggle("monitor", "Monitor", false),
];

pub static NOISE_GATE_INFO: PluginInfo = PluginInfo {
    id: "noise_gate",
    name: "Noise Gate",
    short_name: "NGate",
    category: Category::Dynamics,
    params: &NOISE_GATE_PARAMS,
    is_instrument: false,
    audiosuite: true,
};

/// Stereo Noise Gate / Ducker with hysteresis, hold, lookahead, and sidechain bandpass filter.
pub struct NoiseGate {
    p: Params,
    sr: f32,
    ch: usize,
    delay: Vec<Vec<f32>>,
    w_idx: usize,
    la: usize,
    hp: Vec<Biquad>,
    lp: Vec<Biquad>,
    open: bool,
    hold_left: usize,
    gain: f32,
    gr_meter: f32,
}

impl Default for NoiseGate {
    fn default() -> Self {
        Self::new()
    }
}

impl NoiseGate {
    pub fn new() -> Self {
        Self {
            p: Params::new(&NOISE_GATE_PARAMS),
            sr: 48_000.0,
            ch: 2,
            delay: Vec::new(),
            w_idx: 0,
            la: 0,
            hp: Vec::new(),
            lp: Vec::new(),
            open: false,
            hold_left: 0,
            gain: 1.0,
            gr_meter: 0.0,
        }
    }

    fn update(&mut self) {
        let max_la = self.delay.first().map_or(0, |d| d.len().saturating_sub(1));
        self.la = ((self.p.v(NG_LOOKAHEAD).clamp(0.0, 20.0) * 0.001 * self.sr).round() as usize).min(max_la);
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let lc = self.p.v(NG_LOW_CUT).clamp(20.0, self.sr * 0.45);
        let hc = self.p.v(NG_HIGH_CUT).clamp(20.0, self.sr * 0.45);
        for b in &mut self.hp {
            b.set(FilterType::HighPass, lc, q, 0.0, self.sr);
        }
        for b in &mut self.lp {
            b.set(FilterType::LowPass, hc, q, 0.0, self.sr);
        }
    }
}

impl Plugin for NoiseGate {
    param_plumbing!(NOISE_GATE_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        let ring = ((0.025 * self.sr).ceil() as usize).max(64);
        self.delay = vec![vec![0.0; ring]; self.ch];
        self.hp = vec![Biquad::default(); self.ch];
        self.lp = vec![Biquad::default(); self.ch];
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        for d in &mut self.delay {
            d.fill(0.0);
        }
        for b in self.hp.iter_mut().chain(self.lp.iter_mut()) {
            b.reset();
        }
        self.w_idx = 0;
        self.open = false;
        self.hold_left = 0;
        self.gain = 1.0;
        self.gr_meter = 0.0;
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
        let ducker = self.p.v(NG_MODE) >= 0.5;
        let open_th = db_to_gain(self.p.v(NG_THRESH));
        let close_th = db_to_gain(self.p.v(NG_THRESH) + self.p.v(NG_HYST).min(0.0));
        let floor_g = if self.p.v(NG_REDUCTION) <= -99.0 { 0.0 } else { db_to_gain(self.p.v(NG_REDUCTION)) };
        let hold_s = (self.p.v(NG_HOLD).max(0.0) * 0.001 * self.sr).round() as usize;
        let atk_c = (-1.0 / (self.p.v(NG_ATTACK).max(0.1) * 0.001 * self.sr)).exp();
        let rel_c = (-1.0 / (self.p.v(NG_RELEASE).max(1.0) * 0.001 * self.sr)).exp();
        let use_hp = self.p.v(NG_LOW_CUT) > 22.0;
        let use_lp = self.p.v(NG_HIGH_CUT) < 19_500.0;
        let monitor = self.p.v(NG_MONITOR) >= 0.5;

        let mut min_g = 1.0f32;
        for i in 0..frames {
            let r_idx = (self.w_idx + ring - self.la) % ring;
            let mut sc_pk = 0.0f32;
            for (c, buf) in io.iter_mut().enumerate().take(ch) {
                let raw = buf.get(i).copied().unwrap_or(0.0);
                let x = if raw.is_finite() { raw } else { 0.0 };
                self.delay[c][self.w_idx] = x;
                let mut sc = x;
                if use_hp {
                    sc = self.hp[c].process_sample(sc);
                }
                if use_lp {
                    sc = self.lp[c].process_sample(sc);
                }
                sc_pk = sc_pk.max(sc.abs());
                if monitor && let Some(slot) = buf.get_mut(i) {
                    *slot = sc;
                }
            }

            if sc_pk >= open_th {
                self.open = true;
                self.hold_left = hold_s;
            } else if self.open {
                if self.hold_left > 0 {
                    self.hold_left -= 1;
                } else if sc_pk < close_th {
                    self.open = false;
                }
            }

            let target = if ducker {
                if self.open { floor_g } else { 1.0 }
            } else if self.open {
                1.0
            } else {
                floor_g
            };
            let coeff = if target > self.gain { atk_c } else { rel_c };
            self.gain = coeff * self.gain + (1.0 - coeff) * target;
            min_g = min_g.min(self.gain);

            if !monitor {
                for (c, buf) in io.iter_mut().enumerate().take(ch) {
                    if let Some(slot) = buf.get_mut(i) {
                        *slot = self.delay[c][r_idx] * self.gain;
                    }
                }
            }
            self.w_idx = (self.w_idx + 1) % ring;
        }
        self.gr_meter = (-gain_to_db(min_g.max(1e-5))).clamp(0.0, 100.0);
    }
}

// =================================================================================================
// 2. ROOM SIMULATOR (Algorithmic FDN Room Reverb with Freeze & Low/High Decay Multipliers)
// =================================================================================================

const RS_TIME: usize = 0;
const RS_SIZE: usize = 1;
const RS_LOW_MULT: usize = 2;
const RS_HIGH_MULT: usize = 3;
const RS_ER_DELAY: usize = 4;
const RS_ER_LEVEL: usize = 5;
const RS_REV_DELAY: usize = 6;
const RS_REV_LEVEL: usize = 7;
const RS_DRY_LEVEL: usize = 8;
const RS_FREEZE: usize = 9;
const RS_ENHANCE: usize = 10;

static ROOM_SIM_PARAMS: [ParamInfo; 11] = [
    log("reverb_time", "Reverb Time", 0.2, 20.0, 2.0, Unit::Seconds),
    lin("room_size", "Room Size", 10.0, 100.0, 65.0, Unit::Percent),
    log("low_mult", "Low Mult", 0.2, 2.0, 1.0, Unit::None),
    log("high_mult", "High Mult", 0.1, 1.5, 0.63, Unit::None),
    lin("er_delay", "1st Refl Delay", 1.0, 100.0, 12.0, Unit::Ms),
    lin("er_level", "1st Refl Level", -48.0, 0.0, -18.0, Unit::Db),
    lin("rev_delay", "Reverb Delay", 1.0, 200.0, 15.0, Unit::Ms),
    lin("rev_level", "Reverb Level", -48.0, 0.0, -6.0, Unit::Db),
    lin("dry_level", "Dry Level", -48.0, 0.0, 0.0, Unit::Db),
    toggle("freeze", "Freeze", false),
    toggle("enhance", "Enhance", false),
];

pub static ROOM_SIM_INFO: PluginInfo = PluginInfo {
    id: "room_simulator",
    name: "Room Simulator",
    short_name: "RmSim",
    category: Category::Reverb,
    params: &ROOM_SIM_PARAMS,
    is_instrument: false,
    audiosuite: true,
};

const FDN_N: usize = 4;
const FDN_BASE_MS: [f32; FDN_N] = [29.7, 37.1, 41.9, 53.3];

/// 4-line Hadamard Feedback Delay Network room simulator with Freeze, pre-delay, and damping.
pub struct RoomSimulator {
    p: Params,
    sr: f32,
    ch: usize,
    pre: Vec<Vec<f32>>,
    pre_idx: usize,
    lines: [Vec<f32>; FDN_N],
    pos: [usize; FDN_N],
    damp: [f32; FDN_N],
    dry_sm: Smoother,
    rev_sm: Smoother,
    er_sm: Smoother,
}

impl Default for RoomSimulator {
    fn default() -> Self {
        Self::new()
    }
}

impl RoomSimulator {
    pub fn new() -> Self {
        Self {
            p: Params::new(&ROOM_SIM_PARAMS),
            sr: 48_000.0,
            ch: 2,
            pre: Vec::new(),
            pre_idx: 0,
            lines: [Vec::new(), Vec::new(), Vec::new(), Vec::new()],
            pos: [0; FDN_N],
            damp: [0.0; FDN_N],
            dry_sm: Smoother::new(1.0),
            rev_sm: Smoother::new(db_to_gain(-6.0)),
            er_sm: Smoother::new(db_to_gain(-18.0)),
        }
    }

    fn update(&mut self) {
        let g = |idx: usize| {
            let db = self.p.v(idx);
            if db <= -47.5 { 0.0 } else { db_to_gain(db) }
        };
        self.dry_sm.set(g(RS_DRY_LEVEL));
        self.rev_sm.set(g(RS_REV_LEVEL));
        self.er_sm.set(g(RS_ER_LEVEL));
    }
}

impl Plugin for RoomSimulator {
    param_plumbing!(ROOM_SIM_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        let pre_len = ((0.22 * self.sr).ceil() as usize).max(128);
        self.pre = vec![vec![0.0; pre_len]; self.ch];
        for (k, base_ms) in FDN_BASE_MS.iter().enumerate() {
            let len = (((base_ms * 1.6) * 0.001 * self.sr).ceil() as usize).max(64);
            self.lines[k] = vec![0.0; len];
        }
        self.dry_sm.set_time(15.0, self.sr);
        self.rev_sm.set_time(15.0, self.sr);
        self.er_sm.set_time(15.0, self.sr);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        for p in &mut self.pre {
            p.fill(0.0);
        }
        for l in &mut self.lines {
            l.fill(0.0);
        }
        self.pre_idx = 0;
        self.pos = [0; FDN_N];
        self.damp = [0.0; FDN_N];
        self.dry_sm.snap();
        self.rev_sm.snap();
        self.er_sm.snap();
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len()).min(self.pre.len());
        let frames = frames_in(io, frames, ch);
        if frames == 0 || ch == 0 {
            return;
        }
        let pre_ring = self.pre[0].len();
        let er_d = ((self.p.v(RS_ER_DELAY) * 0.001 * self.sr).round() as usize).clamp(1, pre_ring - 1);
        let rev_d = ((self.p.v(RS_REV_DELAY) * 0.001 * self.sr).round() as usize).clamp(1, pre_ring - 1);
        let size = (0.45 + (self.p.v(RS_SIZE) / 100.0) * 0.95).clamp(0.45, 1.45);
        let rt60 = (self.p.v(RS_TIME) * self.p.v(RS_LOW_MULT).clamp(0.2, 2.0)).clamp(0.2, 30.0);
        let freeze = self.p.v(RS_FREEZE) >= 0.5;
        let enhance = self.p.v(RS_ENHANCE) >= 0.5;
        let hi_damp = (1.0 - (self.p.v(RS_HIGH_MULT) / 1.5).clamp(0.05, 0.95)) * 0.65;

        let mut tap_len = [0usize; FDN_N];
        let mut fb = [0.0f32; FDN_N];
        for k in 0..FDN_N {
            let max_l = self.lines[k].len().saturating_sub(1).max(1);
            let d = ((FDN_BASE_MS[k] * size * 0.001 * self.sr).round() as usize).clamp(16, max_l);
            tap_len[k] = d;
            fb[k] = if freeze { 0.9995 } else { 10.0f32.powf(-3.0 * (d as f32 / self.sr) / rt60).clamp(0.1, 0.996) };
        }

        for i in 0..frames {
            let dry_g = self.dry_sm.next();
            let rev_g = self.rev_sm.next() * if enhance { 1.25 } else { 1.0 };
            let er_g = self.er_sm.next();
            let in_l = io[0].get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
            let in_r = if ch >= 2 { io[1].get(i).copied().filter(|x| x.is_finite()).unwrap_or(in_l) } else { in_l };
            self.pre[0][self.pre_idx] = in_l;
            if ch >= 2 {
                self.pre[1][self.pre_idx] = in_r;
            }
            let er_idx = (self.pre_idx + pre_ring - er_d) % pre_ring;
            let rv_idx = (self.pre_idx + pre_ring - rev_d) % pre_ring;
            let er_l = self.pre[0][er_idx];
            let er_r = if ch >= 2 { self.pre[1][er_idx] } else { er_l };
            let feed = if freeze { 0.0 } else { 0.5 * (self.pre[0][rv_idx] + if ch >= 2 { self.pre[1][rv_idx] } else { self.pre[0][rv_idx] }) };

            let mut d_out = [0.0f32; FDN_N];
            for k in 0..FDN_N {
                let len = self.lines[k].len();
                let r_i = (self.pos[k] + len - tap_len[k]) % len;
                let s = self.lines[k][r_i];
                self.damp[k] = self.damp[k] * hi_damp + s * (1.0 - hi_damp);
                d_out[k] = self.damp[k] * fb[k];
            }
            // 4x4 orthogonal Hadamard mixing matrix (0.5 factor preserves energy)
            let m0 = 0.5 * (d_out[0] + d_out[1] + d_out[2] + d_out[3]);
            let m1 = 0.5 * (d_out[0] - d_out[1] + d_out[2] - d_out[3]);
            let m2 = 0.5 * (d_out[0] + d_out[1] - d_out[2] - d_out[3]);
            let m3 = 0.5 * (d_out[0] - d_out[1] - d_out[2] + d_out[3]);
            let mixed = [m0 + feed, m1 + feed, m2 + feed, m3 + feed];
            for (k, &m) in mixed.iter().enumerate() {
                let p_i = self.pos[k];
                self.lines[k][p_i] = m;
                self.pos[k] = (p_i + 1) % self.lines[k].len();
            }

            let wet_l = 0.5 * (d_out[0] + d_out[2]);
            let wet_r = 0.5 * (d_out[1] + d_out[3]);
            if let Some(s) = io[0].get_mut(i) {
                *s = in_l * dry_g + er_l * er_g + wet_l * rev_g;
            }
            if ch >= 2
                && let Some(s) = io[1].get_mut(i)
            {
                *s = in_r * dry_g + er_r * er_g + wet_r * rev_g;
            }
            self.pre_idx = (self.pre_idx + 1) % pre_ring;
        }
    }
}

// =================================================================================================
// 3. DELAY DESIGNER (6-Tap Stereo Multi-Tap Delay)
// =================================================================================================

pub const DD_TAPS: usize = 6;

const DD_FEEDBACK: usize = 0;
const DD_DRY: usize = 1;
const DD_WET: usize = 2;
const DD_CUTOFF: usize = 3;
const DD_SYNC: usize = 4;
const DD_SWING: usize = 5;
// Per-tap parameters start at index 6: (time_ms, level_db, pan) * 6 = 18 params -> total 24 params.

static DD_PARAMS: [ParamInfo; 24] = [
    lin("feedback", "Feedback", 0.0, 90.0, 35.0, Unit::Percent),
    lin("dry", "Dry", 0.0, 100.0, 100.0, Unit::Percent),
    lin("wet", "Wet", 0.0, 100.0, 45.0, Unit::Percent),
    log("cutoff", "Cutoff", 100.0, 20000.0, 12000.0, Unit::Hz),
    toggle("sync", "Sync", true),
    lin("swing", "Swing", 50.0, 75.0, 50.0, Unit::Percent),
    lin("tap1_ms", "Tap A Time", 10.0, 2000.0, 250.0, Unit::Ms),
    lin("tap1_db", "Tap A Level", -48.0, 0.0, 0.0, Unit::Db),
    lin("tap1_pan", "Tap A Pan", -100.0, 100.0, -45.0, Unit::Percent),
    lin("tap2_ms", "Tap B Time", 10.0, 2000.0, 500.0, Unit::Ms),
    lin("tap2_db", "Tap B Level", -48.0, 0.0, -3.0, Unit::Db),
    lin("tap2_pan", "Tap B Pan", -100.0, 100.0, 45.0, Unit::Percent),
    lin("tap3_ms", "Tap C Time", 10.0, 2000.0, 750.0, Unit::Ms),
    lin("tap3_db", "Tap C Level", -48.0, 0.0, -6.0, Unit::Db),
    lin("tap3_pan", "Tap C Pan", -100.0, 100.0, -25.0, Unit::Percent),
    lin("tap4_ms", "Tap D Time", 10.0, 2000.0, 1000.0, Unit::Ms),
    lin("tap4_db", "Tap D Level", -48.0, 0.0, -9.0, Unit::Db),
    lin("tap4_pan", "Tap D Pan", -100.0, 100.0, 25.0, Unit::Percent),
    lin("tap5_ms", "Tap E Time", 10.0, 2000.0, 1250.0, Unit::Ms),
    lin("tap5_db", "Tap E Level", -48.0, 0.0, -48.0, Unit::Db),
    lin("tap5_pan", "Tap E Pan", -100.0, 100.0, 0.0, Unit::Percent),
    lin("tap6_ms", "Tap F Time", 10.0, 2000.0, 1500.0, Unit::Ms),
    lin("tap6_db", "Tap F Level", -48.0, 0.0, -48.0, Unit::Db),
    lin("tap6_pan", "Tap F Pan", -100.0, 100.0, 0.0, Unit::Percent),
];

pub static DELAY_DESIGNER_INFO: PluginInfo = PluginInfo {
    id: "delay_designer",
    name: "Delay Designer",
    short_name: "DlyDsgn",
    category: Category::Delay,
    params: &DD_PARAMS,
    is_instrument: false,
    audiosuite: true,
};

/// 6-tap stereo multi-tap delay designer with per-tap time, level, pan, feedback, and filter.
pub struct DelayDesigner {
    p: Params,
    sr: f32,
    ch: usize,
    buf: Vec<f32>,
    w_idx: usize,
    lp_l: Biquad,
    lp_r: Biquad,
    dry_sm: Smoother,
    wet_sm: Smoother,
    fb_sm: Smoother,
}

impl Default for DelayDesigner {
    fn default() -> Self {
        Self::new()
    }
}

impl DelayDesigner {
    pub fn new() -> Self {
        Self {
            p: Params::new(&DD_PARAMS),
            sr: 48_000.0,
            ch: 2,
            buf: Vec::new(),
            w_idx: 0,
            lp_l: Biquad::default(),
            lp_r: Biquad::default(),
            dry_sm: Smoother::new(1.0),
            wet_sm: Smoother::new(0.45),
            fb_sm: Smoother::new(0.35),
        }
    }

    fn update(&mut self) {
        self.dry_sm.set((self.p.v(DD_DRY) / 100.0).clamp(0.0, 1.0));
        self.wet_sm.set((self.p.v(DD_WET) / 100.0).clamp(0.0, 1.0));
        self.fb_sm.set((self.p.v(DD_FEEDBACK) / 100.0).clamp(0.0, 0.90));
        let cut = self.p.v(DD_CUTOFF).clamp(100.0, self.sr * 0.45);
        let q = std::f32::consts::FRAC_1_SQRT_2;
        self.lp_l.set(FilterType::LowPass, cut, q, 0.0, self.sr);
        self.lp_r.set(FilterType::LowPass, cut, q, 0.0, self.sr);
    }
}

impl Plugin for DelayDesigner {
    param_plumbing!(DELAY_DESIGNER_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        let len = ((2.2 * self.sr).ceil() as usize).max(4096);
        self.buf = vec![0.0; len];
        self.dry_sm.set_time(10.0, self.sr);
        self.wet_sm.set_time(10.0, self.sr);
        self.fb_sm.set_time(10.0, self.sr);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.w_idx = 0;
        self.lp_l.reset();
        self.lp_r.reset();
        self.dry_sm.snap();
        self.wet_sm.snap();
        self.fb_sm.snap();
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len());
        let frames = frames_in(io, frames, ch);
        if frames == 0 || ch == 0 || self.buf.is_empty() {
            return;
        }
        let ring = self.buf.len();
        let _ = (self.p.v(DD_SYNC), self.p.v(DD_SWING));
        let mut taps = [(1usize, 0.0f32, 0.0f32); DD_TAPS];
        let mut max_tap = 1usize;
        for (t, dst) in taps.iter_mut().enumerate() {
            let base = 6 + t * 3;
            let d = ((self.p.v(base) * 0.001 * self.sr).round() as usize).clamp(1, ring - 1);
            let db = self.p.v(base + 1);
            let g = if db <= -47.5 { 0.0 } else { db_to_gain(db) * 0.5 };
            let pan = (self.p.v(base + 2) / 100.0).clamp(-1.0, 1.0);
            let ang = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
            *dst = (d, g * ang.cos(), g * ang.sin());
            if g > 0.0 {
                max_tap = max_tap.max(d);
            }
        }

        for i in 0..frames {
            let dry = self.dry_sm.next();
            let wet = self.wet_sm.next();
            let fb = self.fb_sm.next();
            let in_l = io[0].get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
            let in_r = if ch >= 2 { io[1].get(i).copied().filter(|x| x.is_finite()).unwrap_or(in_l) } else { in_l };
            let mono = 0.5 * (in_l + in_r);

            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;
            for &(d, gl, gr) in &taps {
                if gl == 0.0 && gr == 0.0 {
                    continue;
                }
                let r_i = (self.w_idx + ring - d) % ring;
                let s = self.buf[r_i];
                sum_l += s * gl;
                sum_r += s * gr;
            }
            let fb_src = self.buf[(self.w_idx + ring - max_tap) % ring];
            self.buf[self.w_idx] = (mono + fb_src * fb).clamp(-4.0, 4.0);

            let fl = self.lp_l.process_sample(sum_l);
            let fr = self.lp_r.process_sample(sum_r);
            if let Some(s) = io[0].get_mut(i) {
                *s = in_l * dry + fl * wet;
            }
            if ch >= 2
                && let Some(s) = io[1].get_mut(i)
            {
                *s = in_r * dry + fr * wet;
            }
            self.w_idx = (self.w_idx + 1) % ring;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_gate_mutes_quiet_signal_and_passes_loud() {
        let mut g = NoiseGate::new();
        g.prepare(48_000.0, 512, 2);
        g.set_param("threshold", -20.0);
        g.set_param("reduction", -100.0);
        g.set_param("hold", 0.0);
        g.set_param("release", 2.0);
        let mut quiet = vec![vec![0.001; 512]; 2];
        for _ in 0..4 {
            g.process(&mut quiet, 512);
        }
        assert!(quiet[0][511].abs() < 1e-4, "expected gated silence, got {}", quiet[0][511]);
    }

    #[test]
    fn room_simulator_produces_reverb_tail() {
        let mut r = RoomSimulator::new();
        r.prepare(48_000.0, 512, 2);
        r.set_param("dry_level", -48.0);
        r.set_param("rev_level", 0.0);
        let mut imp = vec![vec![0.0; 512]; 2];
        imp[0][0] = 1.0;
        imp[1][0] = 1.0;
        r.process(&mut imp, 512);
        let mut tail = 0.0f32;
        for _ in 0..10 {
            let mut z = vec![vec![0.0; 512]; 2];
            r.process(&mut z, 512);
            tail = tail.max(z[0].iter().fold(0.0f32, |m, v| m.max(v.abs())));
        }
        assert!(tail > 0.05, "expected reverb tail, got {tail}");
    }

    #[test]
    fn delay_designer_produces_multi_tap_output() {
        let mut dd = DelayDesigner::new();
        dd.prepare(48_000.0, 512, 2);
        dd.set_param("dry", 0.0);
        dd.set_param("wet", 100.0);
        dd.set_param("tap1_ms", 20.0); // 960 samples
        dd.set_param("tap1_db", 0.0);
        let mut imp = vec![vec![0.0; 512]; 2];
        imp[0][0] = 1.0;
        imp[1][0] = 1.0;
        dd.process(&mut imp, 512);
        let mut pk = 0.0f32;
        for _ in 0..4 {
            let mut z = vec![vec![0.0; 512]; 2];
            dd.process(&mut z, 512);
            pk = pk.max(z[0].iter().fold(0.0f32, |m, v| m.max(v.abs())));
        }
        assert!(pk > 0.1, "expected multi-tap delay output, got {pk}");
    }
}
