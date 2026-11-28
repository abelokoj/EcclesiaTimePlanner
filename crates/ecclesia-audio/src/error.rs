//! Error types for procedural audio generation, mixing, and WAV encoding.

use thiserror::Error;

/// Errors returned by `ecclesia-audio` generators, mixers, and encoders.
#[derive(Debug, Clone, PartialEq, Error)]
#[non_exhaustive]
pub enum AudioError {
    /// The provided sample rate is zero or exceeds supported encoding bounds.
    #[error("invalid sample rate: {sample_rate} Hz")]
    InvalidSampleRate {
        /// The rejected sample rate in Hertz.
        sample_rate: u32,
    },

    /// Stereo left and right buffers did not have the same frame count.
    #[error("stereo channel length mismatch: left={left_len}, right={right_len}")]
    ChannelLengthMismatch {
        /// Frame count of the left channel slice.
        left_len: usize,
        /// Frame count of the right channel slice.
        right_len: usize,
    },

    /// A frequency parameter was non-finite, non-positive, or at/above Nyquist.
    #[error("invalid {name} frequency: {value_hz} Hz")]
    InvalidFrequency {
        /// Parameter name (for example, `"carrier"` or `"beat"`).
        name: &'static str,
        /// The rejected frequency in Hertz.
        value_hz: f32,
    },

    /// A normalized gain or intensity parameter fell outside `0.0..=1.0`.
    #[error("invalid {name}: {value} (expected finite value in 0.0..=1.0)")]
    InvalidNormalizedValue {
        /// Parameter name (for example, `"gain"` or `"intensity"`).
        name: &'static str,
        /// The rejected value.
        value: f32,
    },

    /// A duty cycle parameter fell outside `(0.0, 1.0]`.
    #[error("invalid duty cycle: {value} (expected finite value in (0.0, 1.0])")]
    InvalidDutyCycle {
        /// The rejected duty cycle fraction.
        value: f32,
    },

    /// A duration parameter was non-finite or negative.
    #[error("invalid duration: {value_secs} s (expected finite non-negative value)")]
    InvalidDuration {
        /// The rejected duration in seconds.
        value_secs: f32,
    },

    /// A crescendo gain range had `min_gain > max_gain`.
    #[error("invalid gain range: min_gain ({min_gain}) exceeds max_gain ({max_gain})")]
    InvalidGainRange {
        /// Starting gain.
        min_gain: f32,
        /// Ending gain.
        max_gain: f32,
    },

    /// A channel index exceeded the mixer's current channel count.
    #[error("channel index {index} out of bounds for {channel_count} channels")]
    ChannelOutOfBounds {
        /// Requested channel index.
        index: usize,
        /// Total channels currently registered in the mixer.
        channel_count: usize,
    },

    /// The PCM audio payload exceeded the 32-bit RIFF/WAVE chunk size limit.
    #[error("WAV payload too large for RIFF container: {sample_frames} stereo frames")]
    PayloadTooLarge {
        /// Requested stereo frame count.
        sample_frames: usize,
    },
}

/// Validates that a sample rate is non-zero.
pub(crate) const fn validate_sample_rate(sample_rate: u32) -> Result<u32, AudioError> {
    if sample_rate == 0 {
        return Err(AudioError::InvalidSampleRate { sample_rate });
    }
    Ok(sample_rate)
}

/// Validates that a floating-point value is finite and within `0.0..=1.0`.
pub(crate) fn validate_unit_range(name: &'static str, value: f32) -> Result<f32, AudioError> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(AudioError::InvalidNormalizedValue { name, value });
    }
    Ok(value)
}

/// Soft-limits an audio sample strictly into `(-1.0, 1.0)` while guarding against NaN/Inf.
#[inline]
pub(crate) fn soft_limit(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.tanh()
    } else {
        0.0
    }
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync + 'static>() {}
    assert_send_sync::<AudioError>();
};
