//! Multi-channel ambient soundscape mixer, chime ducking, and alarm crescendo controller.

use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::chimes::{ChimePreset, StereoBuffer, synthesize_chime};
use crate::error::{AudioError, soft_limit, validate_sample_rate, validate_unit_range};
use crate::noise::{BrownNoise, NoiseGenerator, NoiseKind, PinkNoise, Xoshiro256StarStar};
use crate::tones::{BinauralGenerator, BrainwaveBand, IsochronicGenerator};

/// Default master output gain applied to the mixer bus.
const DEFAULT_MASTER_GAIN: f32 = 0.85;

/// Default ducking gain multiplier applied to ambient channels while a chime plays.
const DEFAULT_DUCKING_FLOOR: f32 = 0.25;

/// Time constant for per-channel gain and mute/unmute smoothing (~15 ms).
const CHANNEL_SMOOTH_SECS: f32 = 0.015;

/// Fast attack time constant when ducking ambient beds beneath a ringing chime (~25 ms).
const DUCKING_ATTACK_SECS: f32 = 0.025;

/// Gentle release time constant when restoring ambient beds after a chime ends (~350 ms).
const DUCKING_RELEASE_SECS: f32 = 0.35;

/// Steepness factor `k` for the normalized exponential crescendo curve `(e^(k*t)-1)/(e^k-1)`.
const EXPONENTIAL_CURVE_K: f32 = 4.0;

/// Golden-ratio offset for stereo-decorrelated ambient textures.
const AMBIENT_STEREO_OFFSET: u64 = 0x9E37_79B9_7F4A_7C15;

/// Active or muted routing state for a soundscape channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChannelState {
    /// Channel contributes audio to the mix at its configured gain.
    Active,
    /// Channel is smoothly silenced while preserving internal oscillator phase.
    Muted,
}

/// Serializable description of a procedural audio source for a [`SoundscapeChannel`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum SoundscapeSource {
    /// Procedural colored noise (white, pink, or brown).
    Noise {
        /// Spectral profile.
        kind: NoiseKind,
        /// Deterministic PRNG seed.
        seed: u64,
    },
    /// Stereo binaural beat pair.
    Binaural {
        /// Left-channel carrier frequency in Hertz.
        carrier_hz: f32,
        /// Target brainwave entrainment band.
        band: BrainwaveBand,
    },
    /// Smooth cosine-windowed isochronic pulse tone.
    Isochronic {
        /// Carrier frequency in Hertz.
        carrier_hz: f32,
        /// Target pulse entrainment band.
        band: BrainwaveBand,
    },
    /// Procedural rainfall with band-shaped noise and stochastic water droplet pings.
    Rain {
        /// Deterministic PRNG seed.
        seed: u64,
        /// Rain intensity in `0.0..=1.0`.
        intensity: f32,
    },
    /// Procedural wind with slowly LFO-swept low-pass filtered gusts.
    Wind {
        /// Deterministic PRNG seed.
        seed: u64,
        /// Gust modulation depth in `0.0..=1.0`.
        gustiness: f32,
    },
    /// Procedural fireplace with warm hearth rumble and crisp stochastic crackles.
    Fireplace {
        /// Deterministic PRNG seed.
        seed: u64,
        /// Crackle density in `0.0..=1.0`.
        crackle: f32,
    },
}

/// Serializable channel configuration inside a [`SoundscapePreset`] or [`SoundscapeMixer`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundscapeChannel {
    label: String,
    source: SoundscapeSource,
    gain: f32,
    state: ChannelState,
}

impl SoundscapeChannel {
    /// Creates a validated channel configuration.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidNormalizedValue`] if `gain` or an ambient texture intensity
    /// parameter falls outside `0.0..=1.0`.
    pub fn try_new(
        label: impl Into<String>,
        source: SoundscapeSource,
        gain: f32,
        state: ChannelState,
    ) -> Result<Self, AudioError> {
        let gain = validate_unit_range("gain", gain)?;
        validate_source_params(&source)?;
        Ok(Self {
            label: label.into(),
            source,
            gain,
            state,
        })
    }

    /// Returns the human-readable channel label.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Returns the channel's procedural audio source descriptor.
    #[must_use]
    pub const fn source(&self) -> &SoundscapeSource {
        &self.source
    }

    /// Returns the channel gain in `0.0..=1.0`.
    #[must_use]
    pub const fn gain(&self) -> f32 {
        self.gain
    }

    /// Returns whether the channel is active or muted.
    #[must_use]
    pub const fn state(&self) -> ChannelState {
        self.state
    }

    /// Updates the channel gain after validating it lies within `0.0..=1.0`.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidNormalizedValue`] if `gain` is invalid.
    pub fn set_gain(&mut self, gain: f32) -> Result<(), AudioError> {
        self.gain = validate_unit_range("gain", gain)?;
        Ok(())
    }

    /// Updates whether the channel is active or muted.
    pub const fn set_state(&mut self, state: ChannelState) {
        self.state = state;
    }
}

fn validate_source_params(source: &SoundscapeSource) -> Result<(), AudioError> {
    match *source {
        SoundscapeSource::Noise { .. }
        | SoundscapeSource::Binaural { .. }
        | SoundscapeSource::Isochronic { .. } => Ok(()),
        SoundscapeSource::Rain { intensity, .. } => {
            validate_unit_range("intensity", intensity)?;
            Ok(())
        }
        SoundscapeSource::Wind { gustiness, .. } => {
            validate_unit_range("gustiness", gustiness)?;
            Ok(())
        }
        SoundscapeSource::Fireplace { crackle, .. } => {
            validate_unit_range("crackle", crackle)?;
            Ok(())
        }
    }
}

/// Serializable multi-channel focus soundscape preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundscapePreset {
    name: String,
    master_gain: f32,
    ducking_floor: f32,
    channels: Vec<SoundscapeChannel>,
}

impl SoundscapePreset {
    /// Creates a validated soundscape preset.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidNormalizedValue`] if `master_gain`, `ducking_floor`, or any
    /// channel parameter is outside `0.0..=1.0`.
    pub fn try_new(
        name: impl Into<String>,
        master_gain: f32,
        ducking_floor: f32,
        channels: Vec<SoundscapeChannel>,
    ) -> Result<Self, AudioError> {
        let master_gain = validate_unit_range("master_gain", master_gain)?;
        let ducking_floor = validate_unit_range("ducking_floor", ducking_floor)?;
        for channel in &channels {
            validate_unit_range("gain", channel.gain)?;
            validate_source_params(&channel.source)?;
        }
        Ok(Self {
            name: name.into(),
            master_gain,
            ducking_floor,
            channels,
        })
    }

    /// Returns a curated deep-focus preset blending warm brown noise and Alpha binaural beats.
    #[must_use]
    pub fn deep_focus() -> Self {
        Self {
            name: String::from("Deep Focus"),
            master_gain: DEFAULT_MASTER_GAIN,
            ducking_floor: DEFAULT_DUCKING_FLOOR,
            channels: vec![
                SoundscapeChannel {
                    label: String::from("Warm Brown Noise"),
                    source: SoundscapeSource::Noise {
                        kind: NoiseKind::Brown,
                        seed: 101,
                    },
                    gain: 0.65,
                    state: ChannelState::Active,
                },
                SoundscapeChannel {
                    label: String::from("Alpha Binaural"),
                    source: SoundscapeSource::Binaural {
                        carrier_hz: 200.0,
                        band: BrainwaveBand::Alpha,
                    },
                    gain: 0.22,
                    state: ChannelState::Active,
                },
            ],
        }
    }

    /// Returns a curated rainy-study preset blending procedural rain and gentle wind.
    #[must_use]
    pub fn rainy_study() -> Self {
        Self {
            name: String::from("Rainy Study"),
            master_gain: DEFAULT_MASTER_GAIN,
            ducking_floor: DEFAULT_DUCKING_FLOOR,
            channels: vec![
                SoundscapeChannel {
                    label: String::from("Steady Rain"),
                    source: SoundscapeSource::Rain {
                        seed: 202,
                        intensity: 0.6,
                    },
                    gain: 0.72,
                    state: ChannelState::Active,
                },
                SoundscapeChannel {
                    label: String::from("Window Breeze"),
                    source: SoundscapeSource::Wind {
                        seed: 303,
                        gustiness: 0.45,
                    },
                    gain: 0.35,
                    state: ChannelState::Active,
                },
            ],
        }
    }

    /// Returns the preset display name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the master output gain in `0.0..=1.0`.
    #[must_use]
    pub const fn master_gain(&self) -> f32 {
        self.master_gain
    }

    /// Returns the ambient ducking floor multiplier in `0.0..=1.0`.
    #[must_use]
    pub const fn ducking_floor(&self) -> f32 {
        self.ducking_floor
    }

    /// Returns the channels saved in this preset.
    #[must_use]
    pub fn channels(&self) -> &[SoundscapeChannel] {
        &self.channels
    }
}

/// Procedural rainfall texture: band-shaped pink bed plus damped water droplet pings.
#[derive(Debug, Clone)]
struct RainTexture {
    sample_rate: u32,
    intensity: f32,
    bed: PinkNoise,
    drop_rng: Xoshiro256StarStar,
    hp_prev_in: [f32; 2],
    hp_prev_out: [f32; 2],
    lp_state: [f32; 2],
    drop_env: [f32; 2],
    drop_phase: [f64; 2],
    drop_freq_hz: [f64; 2],
}

impl RainTexture {
    fn new(sample_rate: u32, seed: u64, intensity: f32) -> Self {
        Self {
            sample_rate,
            intensity,
            bed: PinkNoise::new(seed),
            drop_rng: Xoshiro256StarStar::from_seed(seed.wrapping_add(AMBIENT_STEREO_OFFSET)),
            hp_prev_in: [0.0; 2],
            hp_prev_out: [0.0; 2],
            lp_state: [0.0; 2],
            drop_env: [0.0; 2],
            drop_phase: [0.0; 2],
            drop_freq_hz: [1800.0, 2200.0],
        }
    }

    fn next_stereo_sample(&mut self) -> (f32, f32) {
        let (raw_l, raw_r) = self.bed.next_stereo_sample();
        let raw = [raw_l, raw_r];
        let sr = f64::from(self.sample_rate);
        // Subtle rain shimmer: gentle high-pass (~300 Hz) + low-pass (~4.5 kHz) envelope.
        let hp_r = (-TAU * 300.0 / sr).exp() as f32;
        let lp_a = (1.0 - (-TAU * 4_500.0 / sr).exp()) as f32;
        let drop_decay = (-1.0 / (0.012 * sr)).exp() as f32;
        let drop_prob = (0.00015 + 0.00085 * self.intensity) * (44_100.0 / self.sample_rate as f32);
        let bed_level = 0.35 + 0.55 * self.intensity;

        let mut out = [0.0_f32; 2];
        for ch in 0..2 {
            let hp = raw[ch] - self.hp_prev_in[ch] + hp_r * self.hp_prev_out[ch];
            self.hp_prev_in[ch] = raw[ch];
            self.hp_prev_out[ch] = hp;
            self.lp_state[ch] += lp_a * (hp - self.lp_state[ch]);

            if self.drop_env[ch] < 0.02 && self.drop_rng.next_unit_f32() < drop_prob {
                self.drop_env[ch] = 0.12 + 0.18 * self.drop_rng.next_unit_f32();
                self.drop_phase[ch] = 0.0;
                self.drop_freq_hz[ch] =
                    1_400.0 + f64::from(self.drop_rng.next_unit_f32()) * 2_400.0;
            }

            let drop_sample = if self.drop_env[ch] > 1e-4 {
                let s = (self.drop_phase[ch].sin() as f32) * self.drop_env[ch];
                self.drop_phase[ch] =
                    (self.drop_phase[ch] + TAU * self.drop_freq_hz[ch] / sr).rem_euclid(TAU);
                self.drop_env[ch] *= drop_decay;
                s
            } else {
                0.0
            };

            out[ch] = soft_limit(self.lp_state[ch] * bed_level + drop_sample);
        }

        (out[0], out[1])
    }
}

/// Procedural wind texture: slow stereo LFOs sweeping a resonant low-pass filter over pink noise.
#[derive(Debug, Clone)]
struct WindTexture {
    sample_rate: u32,
    gustiness: f32,
    noise: PinkNoise,
    lp1: [f32; 2],
    lp2: [f32; 2],
    lfo_phase_a: f64,
    lfo_phase_b: f64,
}

impl WindTexture {
    fn new(sample_rate: u32, seed: u64, gustiness: f32) -> Self {
        Self {
            sample_rate,
            gustiness,
            noise: PinkNoise::new(seed),
            lp1: [0.0; 2],
            lp2: [0.0; 2],
            lfo_phase_a: 0.0,
            lfo_phase_b: 1.7,
        }
    }

    fn next_stereo_sample(&mut self) -> (f32, f32) {
        let (n_l, n_r) = self.noise.next_stereo_sample();
        let inputs = [n_l, n_r];
        let sr = f64::from(self.sample_rate);

        let mod_l = 0.5 + 0.5 * (0.65 * self.lfo_phase_a.sin() + 0.35 * self.lfo_phase_b.sin());
        let mod_r = 0.5
            + 0.5 * (0.65 * (self.lfo_phase_a + 1.1).sin() + 0.35 * (self.lfo_phase_b - 0.8).sin());
        let mods = [mod_l as f32, mod_r as f32];

        self.lfo_phase_a = (self.lfo_phase_a + TAU * 0.11 / sr).rem_euclid(TAU);
        self.lfo_phase_b = (self.lfo_phase_b + TAU * 0.19 / sr).rem_euclid(TAU);

        let mut out = [0.0_f32; 2];
        for ch in 0..2 {
            let sweep = 0.25 + 0.75 * (1.0 - self.gustiness + self.gustiness * mods[ch]);
            let cutoff_hz = (180.0 + 920.0 * sweep).min(self.sample_rate as f32 * 0.4);
            let alpha = (1.0 - (-TAU * f64::from(cutoff_hz) / sr).exp()) as f32;
            // Cascaded two-pole low-pass gives smooth wind-through-trees coloration.
            self.lp1[ch] += alpha * (inputs[ch] - self.lp1[ch]);
            self.lp2[ch] += alpha * (self.lp1[ch] - self.lp2[ch]);
            let env = 0.45 + 0.55 * sweep;
            out[ch] = soft_limit(self.lp2[ch] * env * 1.4);
        }

        (out[0], out[1])
    }
}

/// Procedural fireplace texture: warm hearth rumble layered with crisp stochastic crackle pops.
#[derive(Debug, Clone)]
struct FireplaceTexture {
    sample_rate: u32,
    crackle: f32,
    rumble: BrownNoise,
    crackle_rng: Xoshiro256StarStar,
    rumble_lp: [f32; 2],
    pop_env: [f32; 2],
    pop_sign: [f32; 2],
}

impl FireplaceTexture {
    fn new(sample_rate: u32, seed: u64, crackle: f32) -> Self {
        Self {
            sample_rate,
            crackle,
            rumble: BrownNoise::new(seed),
            crackle_rng: Xoshiro256StarStar::from_seed(seed.wrapping_add(AMBIENT_STEREO_OFFSET)),
            rumble_lp: [0.0; 2],
            pop_env: [0.0; 2],
            pop_sign: [1.0, -1.0],
        }
    }

    fn next_stereo_sample(&mut self) -> (f32, f32) {
        let (r_l, r_r) = self.rumble.next_stereo_sample();
        let rumbles = [r_l, r_r];
        let sr = f64::from(self.sample_rate);
        let lp_a = (1.0 - (-TAU * 260.0 / sr).exp()) as f32;
        let pop_decay = (-1.0 / (0.0025 * sr)).exp() as f32;
        let pop_prob = (0.0001 + 0.0009 * self.crackle) * (44_100.0 / self.sample_rate as f32);

        let mut out = [0.0_f32; 2];
        for ch in 0..2 {
            self.rumble_lp[ch] += lp_a * (rumbles[ch] - self.rumble_lp[ch]);

            if self.pop_env[ch] < 0.01 && self.crackle_rng.next_unit_f32() < pop_prob {
                self.pop_env[ch] = 0.25 + 0.55 * self.crackle_rng.next_unit_f32();
                self.pop_sign[ch] = if self.crackle_rng.next_unit_f32() < 0.5 {
                    1.0
                } else {
                    -1.0
                };
            }

            let pop = if self.pop_env[ch] > 1e-4 {
                // Modulate the short spike with noise for woody crackle texture.
                let burst = self.pop_env[ch]
                    * self.pop_sign[ch]
                    * (0.5 + 0.5 * self.crackle_rng.next_bipolar_f32());
                self.pop_env[ch] *= pop_decay;
                burst
            } else {
                0.0
            };

            out[ch] = soft_limit(self.rumble_lp[ch] * 0.95 + pop);
        }

        (out[0], out[1])
    }
}

/// Live DSP engine behind a single channel in [`SoundscapeMixer`].
#[derive(Debug, Clone)]
enum ChannelRuntime {
    Noise(NoiseGenerator),
    Binaural(BinauralGenerator),
    Isochronic(IsochronicGenerator),
    Rain(RainTexture),
    Wind(WindTexture),
    Fireplace(FireplaceTexture),
}

impl ChannelRuntime {
    fn try_from_source(sample_rate: u32, source: &SoundscapeSource) -> Result<Self, AudioError> {
        match *source {
            SoundscapeSource::Noise { kind, seed } => {
                Ok(Self::Noise(NoiseGenerator::new(kind, seed)))
            }
            SoundscapeSource::Binaural { carrier_hz, band } => Ok(Self::Binaural(
                BinauralGenerator::try_new(sample_rate, carrier_hz, band)?,
            )),
            SoundscapeSource::Isochronic { carrier_hz, band } => Ok(Self::Isochronic(
                IsochronicGenerator::try_new(sample_rate, carrier_hz, band)?,
            )),
            SoundscapeSource::Rain { seed, intensity } => {
                let intensity = validate_unit_range("intensity", intensity)?;
                Ok(Self::Rain(RainTexture::new(sample_rate, seed, intensity)))
            }
            SoundscapeSource::Wind { seed, gustiness } => {
                let gustiness = validate_unit_range("gustiness", gustiness)?;
                Ok(Self::Wind(WindTexture::new(sample_rate, seed, gustiness)))
            }
            SoundscapeSource::Fireplace { seed, crackle } => {
                let crackle = validate_unit_range("crackle", crackle)?;
                Ok(Self::Fireplace(FireplaceTexture::new(
                    sample_rate,
                    seed,
                    crackle,
                )))
            }
        }
    }

    #[inline]
    fn next_stereo_sample(&mut self) -> (f32, f32) {
        match self {
            Self::Noise(noise) => noise.next_stereo_sample(),
            Self::Binaural(binaural) => binaural.next_stereo_sample(),
            Self::Isochronic(iso) => iso.next_stereo_sample(),
            Self::Rain(rain) => rain.next_stereo_sample(),
            Self::Wind(wind) => wind.next_stereo_sample(),
            Self::Fireplace(fire) => fire.next_stereo_sample(),
        }
    }
}

/// Active channel strip combining serializable configuration, live DSP, and smoothed gain.
#[derive(Debug, Clone)]
struct MixerStrip {
    config: SoundscapeChannel,
    runtime: ChannelRuntime,
    current_gain: f32,
}

impl MixerStrip {
    fn target_gain(&self) -> f32 {
        match self.config.state {
            ChannelState::Active => self.config.gain,
            ChannelState::Muted => 0.0,
        }
    }
}

/// Active one-shot chime playback cursor inside [`SoundscapeMixer`].
#[derive(Debug, Clone)]
struct ActiveChime {
    buffer: StereoBuffer,
    gain: f32,
    cursor: usize,
}

impl ActiveChime {
    fn next_stereo_sample(&mut self) -> Option<(f32, f32)> {
        if self.cursor >= self.buffer.len() {
            return None;
        }
        let idx = self.cursor;
        self.cursor += 1;
        Some((
            self.buffer.left()[idx] * self.gain,
            self.buffer.right()[idx] * self.gain,
        ))
    }

    fn is_finished(&self) -> bool {
        self.cursor >= self.buffer.len()
    }
}

/// Multi-channel procedural focus soundscape mixer with chime ducking and soft limiting.
///
/// Guarantees every emitted sample is finite and strictly inside `(-1.0, 1.0)` via a
/// master `tanh` soft limiter.
#[derive(Debug, Clone)]
pub struct SoundscapeMixer {
    sample_rate: u32,
    master_gain: f32,
    ducking_floor: f32,
    ducking_gain: f32,
    strips: Vec<MixerStrip>,
    active_chimes: Vec<ActiveChime>,
}

impl SoundscapeMixer {
    /// Creates an empty mixer operating at `sample_rate` Hertz.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidSampleRate`] if `sample_rate` is zero.
    pub fn try_new(sample_rate: u32) -> Result<Self, AudioError> {
        let sample_rate = validate_sample_rate(sample_rate)?;
        Ok(Self {
            sample_rate,
            master_gain: DEFAULT_MASTER_GAIN,
            ducking_floor: DEFAULT_DUCKING_FLOOR,
            ducking_gain: 1.0,
            strips: Vec::new(),
            active_chimes: Vec::new(),
        })
    }

    /// Instantiates a live mixer from a serializable [`SoundscapePreset`].
    ///
    /// # Errors
    ///
    /// Returns an [`AudioError`] if `sample_rate` is zero or any gain/frequency in `preset`
    /// fails validation.
    pub fn from_preset(sample_rate: u32, preset: &SoundscapePreset) -> Result<Self, AudioError> {
        let mut mixer = Self::try_new(sample_rate)?;
        mixer.set_master_gain(preset.master_gain)?;
        mixer.set_ducking_floor(preset.ducking_floor)?;
        for channel in &preset.channels {
            mixer.add_channel(channel.clone())?;
        }
        Ok(mixer)
    }

    /// Returns the mixer sample rate in Hertz.
    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Returns the master output gain in `0.0..=1.0`.
    #[must_use]
    pub const fn master_gain(&self) -> f32 {
        self.master_gain
    }

    /// Returns the configured ducking floor multiplier applied to ambient channels during chimes.
    #[must_use]
    pub const fn ducking_floor(&self) -> f32 {
        self.ducking_floor
    }

    /// Returns the current live ducking envelope multiplier in `[ducking_floor, 1.0]`.
    #[must_use]
    pub const fn ducking_gain(&self) -> f32 {
        self.ducking_gain
    }

    /// Returns the number of registered soundscape channels.
    #[must_use]
    pub fn channel_count(&self) -> usize {
        self.strips.len()
    }

    /// Returns `true` if no channels have been added to the mixer.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.strips.is_empty()
    }

    /// Returns the number of currently ringing one-shot chimes.
    #[must_use]
    pub fn active_chime_count(&self) -> usize {
        self.active_chimes.len()
    }

    /// Adds a validated channel to the mixer and returns its channel index.
    ///
    /// # Errors
    ///
    /// Returns an [`AudioError`] if any channel gain or DSP frequency parameter is invalid.
    pub fn add_channel(&mut self, channel: SoundscapeChannel) -> Result<usize, AudioError> {
        validate_unit_range("gain", channel.gain)?;
        let runtime = ChannelRuntime::try_from_source(self.sample_rate, &channel.source)?;
        let initial_gain = match channel.state {
            ChannelState::Active => channel.gain,
            ChannelState::Muted => 0.0,
        };
        self.strips.push(MixerStrip {
            config: channel,
            runtime,
            current_gain: initial_gain,
        });
        Ok(self.strips.len() - 1)
    }

    /// Updates the master bus gain in `0.0..=1.0`.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidNormalizedValue`] if `gain` is invalid.
    pub fn set_master_gain(&mut self, gain: f32) -> Result<(), AudioError> {
        self.master_gain = validate_unit_range("master_gain", gain)?;
        Ok(())
    }

    /// Updates the ambient ducking floor multiplier in `0.0..=1.0`.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidNormalizedValue`] if `floor` is invalid.
    pub fn set_ducking_floor(&mut self, floor: f32) -> Result<(), AudioError> {
        self.ducking_floor = validate_unit_range("ducking_floor", floor)?;
        Ok(())
    }

    /// Updates a channel's target gain (smoothly crossfaded on subsequent renders).
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::ChannelOutOfBounds`] if `index` is out of range, or
    /// [`AudioError::InvalidNormalizedValue`] if `gain` is outside `0.0..=1.0`.
    pub fn set_channel_gain(&mut self, index: usize, gain: f32) -> Result<(), AudioError> {
        let gain = validate_unit_range("gain", gain)?;
        let channel_count = self.strips.len();
        let Some(strip) = self.strips.get_mut(index) else {
            return Err(AudioError::ChannelOutOfBounds {
                index,
                channel_count,
            });
        };
        strip.config.gain = gain;
        Ok(())
    }

    /// Updates a channel's active/muted state (smoothly crossfaded on subsequent renders).
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::ChannelOutOfBounds`] if `index` is out of range.
    pub fn set_channel_state(
        &mut self,
        index: usize,
        state: ChannelState,
    ) -> Result<(), AudioError> {
        let channel_count = self.strips.len();
        let Some(strip) = self.strips.get_mut(index) else {
            return Err(AudioError::ChannelOutOfBounds {
                index,
                channel_count,
            });
        };
        strip.config.state = state;
        Ok(())
    }

    /// Triggers a synthesized [`ChimePreset`] on top of the soundscape, smoothly ducking
    /// ambient channels for the chime's duration.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidNormalizedValue`] if `gain` is outside `0.0..=1.0`.
    pub fn trigger_chime(&mut self, preset: ChimePreset, gain: f32) -> Result<(), AudioError> {
        let gain = validate_unit_range("gain", gain)?;
        let buffer = synthesize_chime(preset, self.sample_rate)?;
        self.active_chimes.push(ActiveChime {
            buffer,
            gain,
            cursor: 0,
        });
        Ok(())
    }

    /// Captures the mixer's current channel setup as a serializable [`SoundscapePreset`].
    #[must_use]
    pub fn to_preset(&self, name: impl Into<String>) -> SoundscapePreset {
        SoundscapePreset {
            name: name.into(),
            master_gain: self.master_gain,
            ducking_floor: self.ducking_floor,
            channels: self.strips.iter().map(|s| s.config.clone()).collect(),
        }
    }

    /// Fills stereo left and right slices up to `left.len().min(right.len())` frames.
    pub fn fill_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        let sr = f64::from(self.sample_rate);
        let smooth_alpha = (1.0 - (-1.0 / (f64::from(CHANNEL_SMOOTH_SECS) * sr)).exp()) as f32;
        let duck_attack_alpha = (1.0 - (-1.0 / (f64::from(DUCKING_ATTACK_SECS) * sr)).exp()) as f32;
        let duck_release_alpha =
            (1.0 - (-1.0 / (f64::from(DUCKING_RELEASE_SECS) * sr)).exp()) as f32;

        for (l_out, r_out) in left.iter_mut().zip(right.iter_mut()) {
            let mut ambient_l = 0.0_f32;
            let mut ambient_r = 0.0_f32;

            for strip in &mut self.strips {
                let target = strip.target_gain();
                strip.current_gain += smooth_alpha * (target - strip.current_gain);
                let (sl, sr_sample) = strip.runtime.next_stereo_sample();
                ambient_l += sl * strip.current_gain;
                ambient_r += sr_sample * strip.current_gain;
            }

            let chime_active = !self.active_chimes.is_empty();
            let target_duck = if chime_active {
                self.ducking_floor
            } else {
                1.0
            };
            let duck_alpha = if target_duck < self.ducking_gain {
                duck_attack_alpha
            } else {
                duck_release_alpha
            };
            self.ducking_gain += duck_alpha * (target_duck - self.ducking_gain);

            let mut chime_l = 0.0_f32;
            let mut chime_r = 0.0_f32;
            if chime_active {
                for chime in &mut self.active_chimes {
                    if let Some((cl, cr)) = chime.next_stereo_sample() {
                        chime_l += cl;
                        chime_r += cr;
                    }
                }
                self.active_chimes.retain(|c| !c.is_finished());
            }

            let mix_l = (ambient_l * self.ducking_gain + chime_l) * self.master_gain;
            let mix_r = (ambient_r * self.ducking_gain + chime_r) * self.master_gain;

            *l_out = soft_limit(mix_l);
            *r_out = soft_limit(mix_r);
        }
    }

    /// Renders `frames` stereo frames into an owned [`StereoBuffer`].
    #[must_use]
    pub fn render_stereo(&mut self, frames: usize) -> StereoBuffer {
        let mut left = vec![0.0_f32; frames];
        let mut right = vec![0.0_f32; frames];
        self.fill_stereo(&mut left, &mut right);
        // `self.sample_rate` is already validated non-zero and `left.len() == right.len()`.
        StereoBuffer::try_new(self.sample_rate, left, right)
            .expect("mixer sample rate and stereo lengths are invariant-checked")
    }
}

/// Volume ramp shape for [`CrescendoController`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CrescendoCurve {
    /// Constant-rate linear volume ramp.
    Linear,
    /// Gentle exponential wake-up swell from `min_gain` to `max_gain`.
    Exponential,
}

/// Alarm crescendo volume ramp controller supporting linear and exponential curves.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CrescendoController {
    curve: CrescendoCurve,
    duration_secs: f32,
    min_gain: f32,
    max_gain: f32,
    elapsed_secs: f32,
}

impl CrescendoController {
    /// Creates a validated crescendo controller starting at `elapsed_secs = 0.0`.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidDuration`] if `duration_secs` is non-finite or negative,
    /// [`AudioError::InvalidNormalizedValue`] if `min_gain` or `max_gain` is outside `0.0..=1.0`,
    /// or [`AudioError::InvalidGainRange`] if `min_gain > max_gain`.
    pub fn try_new(
        curve: CrescendoCurve,
        duration_secs: f32,
        min_gain: f32,
        max_gain: f32,
    ) -> Result<Self, AudioError> {
        if !duration_secs.is_finite() || duration_secs < 0.0 {
            return Err(AudioError::InvalidDuration {
                value_secs: duration_secs,
            });
        }
        let min_gain = validate_unit_range("min_gain", min_gain)?;
        let max_gain = validate_unit_range("max_gain", max_gain)?;
        if min_gain > max_gain {
            return Err(AudioError::InvalidGainRange { min_gain, max_gain });
        }
        Ok(Self {
            curve,
            duration_secs,
            min_gain,
            max_gain,
            elapsed_secs: 0.0,
        })
    }

    /// Returns the configured ramp curve.
    #[must_use]
    pub const fn curve(&self) -> CrescendoCurve {
        self.curve
    }

    /// Returns the total ramp duration in seconds.
    #[must_use]
    pub const fn duration_secs(&self) -> f32 {
        self.duration_secs
    }

    /// Returns the starting gain in `0.0..=1.0`.
    #[must_use]
    pub const fn min_gain(&self) -> f32 {
        self.min_gain
    }

    /// Returns the ending gain in `0.0..=1.0`.
    #[must_use]
    pub const fn max_gain(&self) -> f32 {
        self.max_gain
    }

    /// Returns the currently accumulated elapsed time in seconds.
    #[must_use]
    pub const fn elapsed_secs(&self) -> f32 {
        self.elapsed_secs
    }

    /// Returns `true` once the ramp has reached or passed `duration_secs`.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.elapsed_secs >= self.duration_secs
    }

    /// Resets the accumulated elapsed time back to zero.
    pub const fn reset(&mut self) {
        self.elapsed_secs = 0.0;
    }

    /// Evaluates the crescendo gain at an arbitrary `elapsed_secs` timestamp.
    ///
    /// Monotonically non-decreasing over `[0.0, duration_secs]` and clamped to
    /// `[min_gain, max_gain]`.
    #[must_use]
    pub fn gain_at(&self, elapsed_secs: f32) -> f32 {
        if !elapsed_secs.is_finite() || elapsed_secs <= 0.0 {
            return self.min_gain;
        }
        if self.duration_secs == 0.0 || elapsed_secs >= self.duration_secs {
            return self.max_gain;
        }
        let progress = (elapsed_secs / self.duration_secs).clamp(0.0, 1.0);
        let shaped = match self.curve {
            CrescendoCurve::Linear => progress,
            CrescendoCurve::Exponential => {
                let denom = EXPONENTIAL_CURVE_K.exp_m1();
                (EXPONENTIAL_CURVE_K * progress).exp_m1() / denom
            }
        };
        (self.min_gain + (self.max_gain - self.min_gain) * shaped)
            .clamp(self.min_gain, self.max_gain)
    }

    /// Advances the internal clock by `delta_secs` (ignoring negative/non-finite deltas)
    /// and returns the new gain.
    #[must_use]
    pub fn advance(&mut self, delta_secs: f32) -> f32 {
        if delta_secs.is_finite() && delta_secs > 0.0 {
            self.elapsed_secs = (self.elapsed_secs + delta_secs).min(self.duration_secs);
        }
        self.gain_at(self.elapsed_secs)
    }

    /// Applies the crescendo gain envelope sample-by-sample in place over a stereo buffer.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidSampleRate`] if `sample_rate` is zero.
    pub fn apply_stereo(
        &mut self,
        sample_rate: u32,
        left: &mut [f32],
        right: &mut [f32],
    ) -> Result<(), AudioError> {
        let sample_rate = validate_sample_rate(sample_rate)?;
        let frames = left.len().min(right.len());
        let sr = f64::from(sample_rate);
        let start_elapsed = f64::from(self.elapsed_secs);
        for (idx, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let t = (start_elapsed + (idx as f64) / sr) as f32;
            let g = self.gain_at(t);
            *l = soft_limit(*l * g);
            *r = soft_limit(*r * g);
        }
        let end_elapsed = (start_elapsed + (frames as f64) / sr) as f32;
        self.elapsed_secs = end_elapsed.min(self.duration_secs);
        Ok(())
    }
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync + 'static>() {}
    assert_send_sync::<ChannelState>();
    assert_send_sync::<SoundscapeSource>();
    assert_send_sync::<SoundscapeChannel>();
    assert_send_sync::<SoundscapePreset>();
    assert_send_sync::<SoundscapeMixer>();
    assert_send_sync::<CrescendoCurve>();
    assert_send_sync::<CrescendoController>();
};
