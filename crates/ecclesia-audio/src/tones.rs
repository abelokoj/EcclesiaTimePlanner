//! Binaural beat and isochronic tone entrainment generators.

use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::error::{AudioError, validate_sample_rate, validate_unit_range};

/// Default peak amplitude for pure entrainment oscillators.
const DEFAULT_TONE_AMPLITUDE: f32 = 0.5;

/// Default pulse duty cycle for isochronic tones (50% raised-cosine pulse, 50% silent gap).
const DEFAULT_ISOCHRONIC_DUTY_CYCLE: f32 = 0.5;

/// Target brainwave entrainment frequency bands.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum BrainwaveBand {
    /// Deep restorative sleep band (2 Hz).
    Delta,
    /// Meditative calm band (6 Hz).
    Theta,
    /// Relaxed focus band (10 Hz).
    Alpha,
    /// Active analytical concentration band (14 Hz).
    Beta,
    /// Peak cognitive synthesis band (40 Hz).
    Gamma,
    /// Custom entrainment beat frequency in Hertz.
    Custom(f32),
}

impl BrainwaveBand {
    /// Returns the beat frequency in Hertz associated with this band.
    #[must_use]
    pub const fn beat_hz(self) -> f32 {
        match self {
            Self::Delta => 2.0,
            Self::Theta => 6.0,
            Self::Alpha => 10.0,
            Self::Beta => 14.0,
            Self::Gamma => 40.0,
            Self::Custom(hz) => hz,
        }
    }
}

/// Validates carrier and beat frequencies against the sample rate's Nyquist limit.
fn validate_carrier_and_beat(
    sample_rate: u32,
    carrier_hz: f32,
    beat_hz: f32,
) -> Result<(f32, f32), AudioError> {
    let nyquist = sample_rate as f32 * 0.5;
    if !carrier_hz.is_finite() || carrier_hz <= 0.0 || carrier_hz >= nyquist {
        return Err(AudioError::InvalidFrequency {
            name: "carrier",
            value_hz: carrier_hz,
        });
    }
    if !beat_hz.is_finite() || beat_hz <= 0.0 || carrier_hz + beat_hz >= nyquist {
        return Err(AudioError::InvalidFrequency {
            name: "beat",
            value_hz: beat_hz,
        });
    }
    Ok((carrier_hz, beat_hz))
}

/// Pure stereo sine binaural beat generator with drift-free `f64` phase continuity.
///
/// Renders `carrier_hz` on the left channel and `carrier_hz + beat_hz` on the right channel.
#[derive(Debug, Clone)]
pub struct BinauralGenerator {
    sample_rate: u32,
    carrier_hz: f32,
    band: BrainwaveBand,
    amplitude: f32,
    left_phase: f64,
    right_phase: f64,
}

impl BinauralGenerator {
    /// Creates a new binaural beat generator after validating frequencies against Nyquist.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidSampleRate`] if `sample_rate` is zero, or
    /// [`AudioError::InvalidFrequency`] if `carrier_hz` or `band.beat_hz()` is non-finite,
    /// non-positive, or pushes either channel to/above the Nyquist frequency.
    pub fn try_new(
        sample_rate: u32,
        carrier_hz: f32,
        band: BrainwaveBand,
    ) -> Result<Self, AudioError> {
        let sample_rate = validate_sample_rate(sample_rate)?;
        let (carrier_hz, _) = validate_carrier_and_beat(sample_rate, carrier_hz, band.beat_hz())?;
        Ok(Self {
            sample_rate,
            carrier_hz,
            band,
            amplitude: DEFAULT_TONE_AMPLITUDE,
            left_phase: 0.0,
            right_phase: 0.0,
        })
    }

    /// Returns the configured sample rate in Hertz.
    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Returns the left-channel carrier frequency in Hertz.
    #[must_use]
    pub const fn carrier_hz(&self) -> f32 {
        self.carrier_hz
    }

    /// Returns the configured [`BrainwaveBand`].
    #[must_use]
    pub const fn band(&self) -> BrainwaveBand {
        self.band
    }

    /// Returns the right-minus-left beat frequency in Hertz.
    #[must_use]
    pub const fn beat_hz(&self) -> f32 {
        self.band.beat_hz()
    }

    /// Returns the oscillator peak amplitude in `0.0..=1.0`.
    #[must_use]
    pub const fn amplitude(&self) -> f32 {
        self.amplitude
    }

    /// Updates the oscillator peak amplitude without disturbing oscillator phase.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidNormalizedValue`] if `amplitude` is outside `0.0..=1.0`.
    pub fn set_amplitude(&mut self, amplitude: f32) -> Result<(), AudioError> {
        self.amplitude = validate_unit_range("amplitude", amplitude)?;
        Ok(())
    }

    /// Updates the entrainment band while preserving exact oscillator phase continuity.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidFrequency`] if the new beat frequency is invalid or
    /// causes `carrier_hz + beat_hz` to reach or exceed Nyquist.
    pub fn set_band(&mut self, band: BrainwaveBand) -> Result<(), AudioError> {
        validate_carrier_and_beat(self.sample_rate, self.carrier_hz, band.beat_hz())?;
        self.band = band;
        Ok(())
    }

    /// Updates the carrier frequency while preserving exact oscillator phase continuity.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidFrequency`] if `carrier_hz` is invalid or pushes
    /// `carrier_hz + beat_hz` to or above Nyquist.
    pub fn set_carrier_hz(&mut self, carrier_hz: f32) -> Result<(), AudioError> {
        validate_carrier_and_beat(self.sample_rate, carrier_hz, self.band.beat_hz())?;
        self.carrier_hz = carrier_hz;
        Ok(())
    }

    /// Generates the next stereo `(left, right)` sample pair.
    #[inline]
    #[must_use]
    pub fn next_stereo_sample(&mut self) -> (f32, f32) {
        let left = (self.left_phase.sin() as f32) * self.amplitude;
        let right = (self.right_phase.sin() as f32) * self.amplitude;

        let sr = f64::from(self.sample_rate);
        let left_inc = TAU * f64::from(self.carrier_hz) / sr;
        let right_inc = TAU * (f64::from(self.carrier_hz) + f64::from(self.band.beat_hz())) / sr;

        self.left_phase = (self.left_phase + left_inc).rem_euclid(TAU);
        self.right_phase = (self.right_phase + right_inc).rem_euclid(TAU);

        (left, right)
    }

    /// Fills stereo left and right output slices up to `left.len().min(right.len())` frames.
    pub fn fill_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l_out, r_out) in left.iter_mut().zip(right.iter_mut()) {
            let (l, r) = self.next_stereo_sample();
            *l_out = l;
            *r_out = r;
        }
    }
}

/// Smooth cosine-windowed amplitude-modulated isochronic pulse tone generator.
///
/// Renders a pure carrier tone gated by a `C^1`-continuous raised-cosine pulse envelope
/// repeating at `band.beat_hz()`, eliminating switching clicks.
#[derive(Debug, Clone)]
pub struct IsochronicGenerator {
    sample_rate: u32,
    carrier_hz: f32,
    band: BrainwaveBand,
    amplitude: f32,
    duty_cycle: f32,
    carrier_phase: f64,
    pulse_phase: f64,
}

impl IsochronicGenerator {
    /// Creates a new isochronic pulse generator after validating frequencies.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidSampleRate`] if `sample_rate` is zero, or
    /// [`AudioError::InvalidFrequency`] if `carrier_hz` or `band.beat_hz()` is invalid.
    pub fn try_new(
        sample_rate: u32,
        carrier_hz: f32,
        band: BrainwaveBand,
    ) -> Result<Self, AudioError> {
        let sample_rate = validate_sample_rate(sample_rate)?;
        let nyquist = sample_rate as f32 * 0.5;
        if !carrier_hz.is_finite() || carrier_hz <= 0.0 || carrier_hz >= nyquist {
            return Err(AudioError::InvalidFrequency {
                name: "carrier",
                value_hz: carrier_hz,
            });
        }
        let beat_hz = band.beat_hz();
        if !beat_hz.is_finite() || beat_hz <= 0.0 || beat_hz >= nyquist {
            return Err(AudioError::InvalidFrequency {
                name: "beat",
                value_hz: beat_hz,
            });
        }
        Ok(Self {
            sample_rate,
            carrier_hz,
            band,
            amplitude: DEFAULT_TONE_AMPLITUDE,
            duty_cycle: DEFAULT_ISOCHRONIC_DUTY_CYCLE,
            carrier_phase: 0.0,
            pulse_phase: 0.0,
        })
    }

    /// Returns the configured sample rate in Hertz.
    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Returns the carrier frequency in Hertz.
    #[must_use]
    pub const fn carrier_hz(&self) -> f32 {
        self.carrier_hz
    }

    /// Returns the configured [`BrainwaveBand`].
    #[must_use]
    pub const fn band(&self) -> BrainwaveBand {
        self.band
    }

    /// Returns the pulse repetition rate in Hertz.
    #[must_use]
    pub const fn beat_hz(&self) -> f32 {
        self.band.beat_hz()
    }

    /// Returns the oscillator peak amplitude in `0.0..=1.0`.
    #[must_use]
    pub const fn amplitude(&self) -> f32 {
        self.amplitude
    }

    /// Returns the raised-cosine pulse duty cycle in `(0.0, 1.0]`.
    #[must_use]
    pub const fn duty_cycle(&self) -> f32 {
        self.duty_cycle
    }

    /// Updates the oscillator peak amplitude in `0.0..=1.0`.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidNormalizedValue`] if `amplitude` is outside `0.0..=1.0`.
    pub fn set_amplitude(&mut self, amplitude: f32) -> Result<(), AudioError> {
        self.amplitude = validate_unit_range("amplitude", amplitude)?;
        Ok(())
    }

    /// Updates the pulse duty cycle fraction in `(0.0, 1.0]`.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidDutyCycle`] if `duty_cycle` is non-finite, `<= 0.0`, or `> 1.0`.
    pub fn set_duty_cycle(&mut self, duty_cycle: f32) -> Result<(), AudioError> {
        if !duty_cycle.is_finite() || duty_cycle <= 0.0 || duty_cycle > 1.0 {
            return Err(AudioError::InvalidDutyCycle { value: duty_cycle });
        }
        self.duty_cycle = duty_cycle;
        Ok(())
    }

    /// Updates the pulse repetition band while preserving phase continuity.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::InvalidFrequency`] if the beat frequency is invalid.
    pub fn set_band(&mut self, band: BrainwaveBand) -> Result<(), AudioError> {
        let nyquist = self.sample_rate as f32 * 0.5;
        let beat_hz = band.beat_hz();
        if !beat_hz.is_finite() || beat_hz <= 0.0 || beat_hz >= nyquist {
            return Err(AudioError::InvalidFrequency {
                name: "beat",
                value_hz: beat_hz,
            });
        }
        self.band = band;
        Ok(())
    }

    /// Generates the next stereo `(left, right)` sample pair (identical centered mono pulse).
    #[inline]
    #[must_use]
    pub fn next_stereo_sample(&mut self) -> (f32, f32) {
        let duty = f64::from(self.duty_cycle);
        let envelope = if self.pulse_phase < duty {
            // Raised cosine (Hann window) smoothly rises from 0 to 1 and back to 0.
            0.5 * (1.0 - (TAU * (self.pulse_phase / duty)).cos())
        } else {
            0.0
        };

        let sample = (self.carrier_phase.sin() * envelope) as f32 * self.amplitude;

        let sr = f64::from(self.sample_rate);
        self.carrier_phase =
            (self.carrier_phase + TAU * f64::from(self.carrier_hz) / sr).rem_euclid(TAU);
        self.pulse_phase = (self.pulse_phase + f64::from(self.band.beat_hz()) / sr).rem_euclid(1.0);

        (sample, sample)
    }

    /// Fills stereo left and right output slices up to `left.len().min(right.len())` frames.
    pub fn fill_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l_out, r_out) in left.iter_mut().zip(right.iter_mut()) {
            let (l, r) = self.next_stereo_sample();
            *l_out = l;
            *r_out = r;
        }
    }
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync + 'static>() {}
    assert_send_sync::<BrainwaveBand>();
    assert_send_sync::<BinauralGenerator>();
    assert_send_sync::<IsochronicGenerator>();
};
