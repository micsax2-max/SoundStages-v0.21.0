//! The built-in plugins and their registry.

pub mod adaptive_limiter;
pub mod auto_pan;
pub mod clip_distortion;
pub mod drums;
pub mod dynamics;
pub mod eq;
pub mod freq_shifter;
pub mod harmonic;
pub mod logic_fx;
pub mod logic_fx_master;
pub mod logic_fx_pro;
pub mod modulation;
pub mod nksp;
pub mod pitch;
pub mod reverb;
pub mod sampler;
pub mod strip;
pub mod synth;
pub mod trisynth;
pub mod utility;
pub mod zone_sampler;

use crate::{Plugin, PluginInfo};

/// Every built-in plugin, in menu order.
pub(crate) static REGISTRY: &[&PluginInfo] = &[
    &eq::EQ1_INFO,
    &eq::EQ7_INFO,
    &dynamics::COMP_INFO,
    &logic_fx_master::MULTIPRESSOR_INFO,
    &dynamics::GATE_INFO,
    &logic_fx_pro::NOISE_GATE_INFO,
    &dynamics::DEESS_INFO,
    &dynamics::MAX_INFO,
    &adaptive_limiter::ADLIM_INFO,
    &logic_fx::ENVELOPER_INFO,
    &strip::STRIP_INFO,
    &reverb::ROOM_INFO,
    &reverb::PLATE_INFO,
    &logic_fx_pro::ROOM_SIM_INFO,
    &modulation::DELAY_INFO,
    &logic_fx::ECHO_INFO,
    &logic_fx_pro::DELAY_DESIGNER_INFO,
    &auto_pan::AUTOPAN_INFO,
    &modulation::CHORUS_INFO,
    &logic_fx::TREMOLO_INFO,
    &modulation::FLANGER_INFO,
    &modulation::PHASER_INFO,
    &modulation::RING_INFO,
    &freq_shifter::FREQ_SHIFTER_INFO,
    &harmonic::SAT_INFO,
    &clip_distortion::CLIP_DIST_INFO,
    &harmonic::LOFI_INFO,
    &harmonic::RECT_INFO,
    &harmonic::SUB_INFO,
    &pitch::PITCH_INFO,
    &logic_fx_master::PITCH_CORR_INFO,
    &utility::SHIFT_INFO,
    &utility::GAIN_INFO,
    &utility::TRIM_INFO,
    &utility::INVERT_INFO,
    &utility::DC_INFO,
    &utility::GEN_INFO,
    &utility::DITHER_INFO,
    &synth::SYNTH_INFO,
    &trisynth::TRISYNTH_INFO,
    &drums::DRUM_INFO,
    &sampler::SAMPLER_INFO,
    &zone_sampler::ZONE_SAMPLER_INFO,
];

/// Constructs an (unprepared) plugin by id.
pub(crate) fn instantiate(id: &str) -> Option<Box<dyn Plugin>> {
    Some(match id {
        "eq_1band" => Box::new(eq::Eq1::new()),
        "eq_7band" => Box::new(eq::Eq7::new()),
        "compressor" => Box::new(dynamics::Compressor::new()),
        "multipressor" => Box::new(logic_fx_master::Multipressor::new()),
        "expander_gate" => Box::new(dynamics::ExpanderGate::new()),
        "noise_gate" => Box::new(logic_fx_pro::NoiseGate::new()),
        "de_esser" => Box::new(dynamics::DeEsser::new()),
        "maximizer" => Box::new(dynamics::Maximizer::new()),
        "adaptive_limiter" => Box::new(adaptive_limiter::AdaptiveLimiter::new()),
        "enveloper" => Box::new(logic_fx::Enveloper::new()),
        "channel_strip" => Box::new(strip::ChannelStrip::new()),
        "room_reverb" => Box::new(reverb::Reverb::room()),
        "plate_reverb" => Box::new(reverb::Reverb::plate()),
        "room_simulator" => Box::new(logic_fx_pro::RoomSimulator::new()),
        "mod_delay" => Box::new(modulation::ModDelay::new()),
        "echo" => Box::new(logic_fx::Echo::new()),
        "delay_designer" => Box::new(logic_fx_pro::DelayDesigner::new()),
        "auto_pan" => Box::new(auto_pan::AutoPan::new()),
        "chorus" => Box::new(modulation::ModFx::chorus()),
        "tremolo" => Box::new(logic_fx::Tremolo::new()),
        "flanger" => Box::new(modulation::ModFx::flanger()),
        "phaser" => Box::new(modulation::Phaser::new()),
        "ring_mod" => Box::new(modulation::RingMod::new()),
        "freq_shifter" => Box::new(freq_shifter::FreqShifter::new()),
        "saturator" => Box::new(harmonic::Saturator::new()),
        "clip_distortion" => Box::new(clip_distortion::ClipDistortion::new()),
        "lofi" => Box::new(harmonic::LoFi::new()),
        "rectifier" => Box::new(harmonic::Rectifier::new()),
        "subharmonic" => Box::new(harmonic::SubHarmonic::new()),
        "pitch_shifter" => Box::new(pitch::PitchShifter::new()),
        "pitch_correction" => Box::new(logic_fx_master::PitchCorrection::new()),
        "time_shift" => Box::new(utility::TimeShift::new()),
        "gain" => Box::new(utility::Gain::new()),
        "trim" => Box::new(utility::Trim::new()),
        "invert" => Box::new(utility::Invert::default()),
        "dc_offset_removal" => Box::new(utility::DcRemoval::new()),
        "signal_generator" => Box::new(utility::SignalGenerator::new()),
        "dither" => Box::new(utility::Dither::new()),
        "subtractive_synth" => Box::new(synth::SubtractiveSynth::new()),
        "trisynth" => Box::new(trisynth::TriSynth::new()),
        "drum_synth" => Box::new(drums::DrumSynth::new()),
        "sampler" => Box::new(sampler::Sampler::new()),
        "zone_sampler" => Box::new(zone_sampler::ZoneSampler::new()),
        _ => return None,
    })
}
