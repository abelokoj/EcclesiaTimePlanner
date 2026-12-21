//! Synthesized horological chimes, bells, and mechanical escapement ticks.

use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::error::{AudioError, soft_limit, validate_sample_rate};
use crate::wav::encode_wav_pcm16;

/// Built-in procedural chime and mechanical tick presets.
///
/// Every preset is synthesized from additive harmonic/inharmonic partials and smooth
/// exponential decay envelopes, keeping binary footprint tiny and licensing completely clean.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ChimePreset {
    /// Warm Tibetan singing bowl with subtle stereo shimmer.
    ZenBowl,
    /// Crisp mechanical Swiss escapement tick for focus intervals.
    PomodoroTick,
    /// Clear brass desk bell for work/break transitions.
    BreakBell,
    /// Four-note Westminster quarter-hour carillon motif (E4-D4-C4-G3).
    WestminsterQuarter,
    /// Bright dual-tone pulse designed for alarm crescendo sequences.
    AlarmCrescendoPulse,
}

impl ChimePreset {
    /// Returns the total rendered duration of this chime preset in seconds.
    #[must_use]
    pub const fn duration_secs(self) -> f32 {
        match self {
            Self::ZenBowl => 2.8,
            Self::PomodoroTick => 0.045,
            Self::BreakBell => 1.8,
            Self::WestminsterQuarter => 2.4,
            Self::AlarmCrescendoPulse => 0.75,
        }
    }
}

/// Owned interleaved-free stereo floating-point audio buffer.
#[derive(Debug, Clone, PartialEq)]
pub struct StereoBuffer {
    sample_rate: u32,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl StereoBuffer {
    /// Creates a new stereo buffer after checking sample rate and equal channel lengths.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidSampleRate`] if `sample_rate` is zero, or
    /// [`AudioError::ChannelLengthMismatch`] if `left.len() != right.len()`.
    pub fn try_new(sample_rate: u32, left: Vec<f32>, right: Vec<f32>) -> Result<Self, AudioError> {
        let sample_rate = validate_sample_rate(sample_rate)?;
        if left.len() != right.len() {
            return Err(AudioError::ChannelLengthMismatch {
                left_len: left.len(),
                right_len: right.len(),
            });
        }
        Ok(Self {
            sample_rate,
            left,
            right,
        })
    }

    /// Returns the buffer sample rate in Hertz.
    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Returns the left-channel samples.
    #[must_use]
    pub fn left(&self) -> &[f32] {
        &self.left
    }

    /// Returns the right-channel samples.
    #[must_use]
    pub fn right(&self) -> &[f32] {
        &self.right
    }

    /// Returns the number of stereo frames.
    #[must_use]
    pub fn len(&self) -> usize {
        self.left.len()
    }

    /// Returns `true` if the buffer contains zero frames.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.left.is_empty()
    }

    /// Encodes this buffer as a 16-bit stereo RIFF/WAVE payload.
    ///
    /// # Errors
    ///
    /// Propagates any [`AudioError`] from [`encode_wav_pcm16`].
    pub fn to_wav_pcm16(&self) -> Result<Vec<u8>, AudioError> {
        encode_wav_pcm16(self.sample_rate, &self.left, &self.right)
    }
}

/// Specification of a single additive sinusoidal partial inside a chime strike.
#[derive(Debug, Clone, Copy)]
struct PartialSpec {
    /// Start delay from the beginning of the chime in seconds.
    onset_secs: f64,
    /// Left-channel partial frequency in Hertz.
    freq_left_hz: f64,
    /// Right-channel partial frequency in Hertz (slight detune creates natural stereo shimmer).
    freq_right_hz: f64,
    /// Relative partial amplitude.
    amplitude: f64,
    /// Exponential attack time constant in seconds.
    attack_secs: f64,
    /// Exponential decay time constant in seconds.
    decay_secs: f64,
}

const ZEN_BOWL_PARTIALS: &[PartialSpec] = &[
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 220.0,
        freq_right_hz: 220.9,
        amplitude: 0.52,
        attack_secs: 0.018,
        decay_secs: 1.05,
    },
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 606.3,
        freq_right_hz: 607.6,
        amplitude: 0.28,
        attack_secs: 0.010,
        decay_secs: 0.72,
    },
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 1188.9,
        freq_right_hz: 1187.4,
        amplitude: 0.14,
        attack_secs: 0.006,
        decay_secs: 0.42,
    },
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 1965.3,
        freq_right_hz: 1967.1,
        amplitude: 0.06,
        attack_secs: 0.004,
        decay_secs: 0.20,
    },
];

const POMODORO_TICK_PARTIALS: &[PartialSpec] = &[
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 1150.0,
        freq_right_hz: 1165.0,
        amplitude: 0.36,
        attack_secs: 0.0005,
        decay_secs: 0.009,
    },
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 2420.0,
        freq_right_hz: 2405.0,
        amplitude: 0.42,
        attack_secs: 0.0004,
        decay_secs: 0.006,
    },
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 4180.0,
        freq_right_hz: 4210.0,
        amplitude: 0.28,
        attack_secs: 0.0003,
        decay_secs: 0.004,
    },
    PartialSpec {
        onset_secs: 0.0015,
        freq_left_hz: 6250.0,
        freq_right_hz: 6200.0,
        amplitude: 0.16,
        attack_secs: 0.0002,
        decay_secs: 0.0025,
    },
];

const BREAK_BELL_PARTIALS: &[PartialSpec] = &[
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 587.33,
        freq_right_hz: 588.1,
        amplitude: 0.48,
        attack_secs: 0.003,
        decay_secs: 0.62,
    },
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 1174.66,
        freq_right_hz: 1173.8,
        amplitude: 0.24,
        attack_secs: 0.002,
        decay_secs: 0.42,
    },
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 1409.59,
        freq_right_hz: 1411.0,
        amplitude: 0.15,
        attack_secs: 0.002,
        decay_secs: 0.30,
    },
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 1761.99,
        freq_right_hz: 1760.5,
        amplitude: 0.10,
        attack_secs: 0.0015,
        decay_secs: 0.18,
    },
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 2466.79,
        freq_right_hz: 2468.2,
        amplitude: 0.05,
        attack_secs: 0.001,
        decay_secs: 0.10,
    },
];

/// Westminster quarter-hour motif: E4 (329.63), D4 (293.66), C4 (261.63), G3 (196.00).
const WESTMINSTER_PARTIALS: &[PartialSpec] = &[
    // Note 1: E4 at 0.00 s
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 329.63,
        freq_right_hz: 330.1,
        amplitude: 0.42,
        attack_secs: 0.004,
        decay_secs: 0.48,
    },
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 659.26,
        freq_right_hz: 658.8,
        amplitude: 0.18,
        attack_secs: 0.003,
        decay_secs: 0.28,
    },
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 988.89,
        freq_right_hz: 989.4,
        amplitude: 0.08,
        attack_secs: 0.002,
        decay_secs: 0.16,
    },
    // Note 2: D4 at 0.48 s
    PartialSpec {
        onset_secs: 0.48,
        freq_left_hz: 293.66,
        freq_right_hz: 294.1,
        amplitude: 0.42,
        attack_secs: 0.004,
        decay_secs: 0.48,
    },
    PartialSpec {
        onset_secs: 0.48,
        freq_left_hz: 587.32,
        freq_right_hz: 586.9,
        amplitude: 0.18,
        attack_secs: 0.003,
        decay_secs: 0.28,
    },
    PartialSpec {
        onset_secs: 0.48,
        freq_left_hz: 880.98,
        freq_right_hz: 881.5,
        amplitude: 0.08,
        attack_secs: 0.002,
        decay_secs: 0.16,
    },
    // Note 3: C4 at 0.96 s
    PartialSpec {
        onset_secs: 0.96,
        freq_left_hz: 261.63,
        freq_right_hz: 262.0,
        amplitude: 0.42,
        attack_secs: 0.004,
        decay_secs: 0.48,
    },
    PartialSpec {
        onset_secs: 0.96,
        freq_left_hz: 523.26,
        freq_right_hz: 522.8,
        amplitude: 0.18,
        attack_secs: 0.003,
        decay_secs: 0.28,
    },
    PartialSpec {
        onset_secs: 0.96,
        freq_left_hz: 784.89,
        freq_right_hz: 785.3,
        amplitude: 0.08,
        attack_secs: 0.002,
        decay_secs: 0.16,
    },
    // Note 4: G3 at 1.44 s (longer resolving resonance)
    PartialSpec {
        onset_secs: 1.44,
        freq_left_hz: 196.00,
        freq_right_hz: 196.4,
        amplitude: 0.48,
        attack_secs: 0.005,
        decay_secs: 0.65,
    },
    PartialSpec {
        onset_secs: 1.44,
        freq_left_hz: 392.00,
        freq_right_hz: 391.6,
        amplitude: 0.20,
        attack_secs: 0.003,
        decay_secs: 0.38,
    },
    PartialSpec {
        onset_secs: 1.44,
        freq_left_hz: 588.00,
        freq_right_hz: 588.5,
        amplitude: 0.09,
        attack_secs: 0.002,
        decay_secs: 0.22,
    },
];

/// Dual-note ascending pulse (A5 -> C#6) designed to layer cleanly with a crescendo ramp.
const ALARM_PULSE_PARTIALS: &[PartialSpec] = &[
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 880.0,
        freq_right_hz: 881.0,
        amplitude: 0.44,
        attack_secs: 0.003,
        decay_secs: 0.18,
    },
    PartialSpec {
        onset_secs: 0.0,
        freq_left_hz: 1760.0,
        freq_right_hz: 1759.0,
        amplitude: 0.18,
        attack_secs: 0.002,
        decay_secs: 0.11,
    },
    PartialSpec {
        onset_secs: 0.22,
        freq_left_hz: 1108.73,
        freq_right_hz: 1109.8,
        amplitude: 0.46,
        attack_secs: 0.003,
        decay_secs: 0.26,
    },
    PartialSpec {
        onset_secs: 0.22,
        freq_left_hz: 2217.46,
        freq_right_hz: 2216.2,
        amplitude: 0.16,
        attack_secs: 0.002,
        decay_secs: 0.14,
    },
];

fn partials_for_preset(preset: ChimePreset) -> &'static [PartialSpec] {
    match preset {
        ChimePreset::ZenBowl => ZEN_BOWL_PARTIALS,
        ChimePreset::PomodoroTick => POMODORO_TICK_PARTIALS,
        ChimePreset::BreakBell => BREAK_BELL_PARTIALS,
        ChimePreset::WestminsterQuarter => WESTMINSTER_PARTIALS,
        ChimePreset::AlarmCrescendoPulse => ALARM_PULSE_PARTIALS,
    }
}

/// Synthesizes a complete stereo [`StereoBuffer`] for a built-in [`ChimePreset`].
///
/// Partials at or above the Nyquist limit for `sample_rate` are automatically omitted to
/// avoid aliasing. Every output sample is soft-limited strictly inside `(-1.0, 1.0)`.
///
/// # Errors
///
/// Returns [`AudioError::InvalidSampleRate`] if `sample_rate` is zero.
pub fn synthesize_chime(preset: ChimePreset, sample_rate: u32) -> Result<StereoBuffer, AudioError> {
    let sample_rate = validate_sample_rate(sample_rate)?;
    let frames = ((preset.duration_secs() as f64) * f64::from(sample_rate)).ceil() as usize;
    let frames = frames.max(1);
    let mut left = vec![0.0_f32; frames];
    let mut right = vec![0.0_f32; frames];

    let partials = partials_for_preset(preset);
    let sr = f64::from(sample_rate);
    let nyquist = sr * 0.5;
    let total_secs = frames as f64 / sr;
    let fade_out_secs = (0.012_f64).min(total_secs * 0.25);

    for frame_idx in 0..frames {
        let t = frame_idx as f64 / sr;
        let mut sum_l = 0.0_f64;
        let mut sum_r = 0.0_f64;

        for partial in partials {
            if t < partial.onset_secs {
                continue;
            }
            let local_t = t - partial.onset_secs;
            let attack = 1.0 - (-local_t / partial.attack_secs).exp();
            let decay = (-local_t / partial.decay_secs).exp();
            let env = partial.amplitude * attack * decay;

            if partial.freq_left_hz < nyquist {
                sum_l += env * (TAU * partial.freq_left_hz * local_t).sin();
            }
            if partial.freq_right_hz < nyquist {
                sum_r += env * (TAU * partial.freq_right_hz * local_t).sin();
            }
        }

        // Smooth tail fade prevents any end-of-buffer discontinuity.
        let remaining = total_secs - t;
        let tail_gain = if remaining < fade_out_secs && fade_out_secs > 0.0 {
            (remaining / fade_out_secs).clamp(0.0, 1.0)
        } else {
            1.0
        };

        left[frame_idx] = soft_limit((sum_l * tail_gain) as f32);
        right[frame_idx] = soft_limit((sum_r * tail_gain) as f32);
    }

    StereoBuffer::try_new(sample_rate, left, right)
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync + 'static>() {}
    assert_send_sync::<ChimePreset>();
    assert_send_sync::<StereoBuffer>();
};
