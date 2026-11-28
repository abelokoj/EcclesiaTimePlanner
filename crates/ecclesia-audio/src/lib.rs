//! Pure-Rust procedural focus audio DSP, horological chimes, and soundscape mixer (Phase 2).
//!
//! This crate has zero native OS audio bindings so it compiles identically across Windows,
//! macOS, Linux, Android, iOS, and WebAssembly, emitting bounded floating-point stereo audio
//! and 16-bit RIFF/WAVE buffers ready for playback layers.

pub mod chimes;
mod error;
pub mod mixer;
pub mod noise;
pub mod tones;
pub mod wav;

pub use chimes::{ChimePreset, StereoBuffer, synthesize_chime};
pub use error::AudioError;
pub use mixer::{
    ChannelState, CrescendoController, CrescendoCurve, SoundscapeChannel, SoundscapeMixer,
    SoundscapePreset, SoundscapeSource,
};
pub use noise::{BrownNoise, NoiseGenerator, NoiseKind, PinkNoise, WhiteNoise};
pub use tones::{BinauralGenerator, BrainwaveBand, IsochronicGenerator};
pub use wav::{WAV_HEADER_BYTES, encode_wav_pcm16};

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_SAMPLE_RATE: u32 = 44_100;

    fn rms(samples: &[f32]) -> f32 {
        assert!(!samples.is_empty(), "cannot compute RMS of empty slice");
        let mean_sq = samples
            .iter()
            .map(|&s| f64::from(s) * f64::from(s))
            .sum::<f64>()
            / (samples.len() as f64);
        mean_sq.sqrt() as f32
    }

    fn assert_bounded_finite(samples: &[f32], context: &str) {
        for (idx, &sample) in samples.iter().enumerate() {
            assert!(
                sample.is_finite(),
                "{context}: non-finite sample {sample} at frame {idx}"
            );
            assert!(
                (-1.0..=1.0).contains(&sample),
                "{context}: sample {sample} out of [-1.0, 1.0] at frame {idx}"
            );
        }
    }

    /// Estimates relative high-frequency energy via normalized first-difference variance.
    fn high_freq_energy_ratio(samples: &[f32]) -> f64 {
        let total_power = samples
            .iter()
            .map(|&s| f64::from(s) * f64::from(s))
            .sum::<f64>()
            / (samples.len() as f64);
        let diff_power = samples
            .windows(2)
            .map(|w| {
                let d = f64::from(w[1]) - f64::from(w[0]);
                d * d
            })
            .sum::<f64>()
            / ((samples.len() - 1) as f64);
        diff_power / total_power
    }

    #[test]
    fn noise_generators_are_deterministic_bounded_and_spectrally_ordered() {
        let frames = 32_768;
        let mut white_l = vec![0.0_f32; frames];
        let mut white_r = vec![0.0_f32; frames];
        let mut pink_l = vec![0.0_f32; frames];
        let mut pink_r = vec![0.0_f32; frames];
        let mut brown_l = vec![0.0_f32; frames];
        let mut brown_r = vec![0.0_f32; frames];

        WhiteNoise::new(42).fill_stereo(&mut white_l, &mut white_r);
        PinkNoise::new(42).fill_stereo(&mut pink_l, &mut pink_r);
        BrownNoise::new(42).fill_stereo(&mut brown_l, &mut brown_r);

        // Determinism check (same seed reproduces identical output).
        let mut white_l_repeat = vec![0.0_f32; frames];
        let mut white_r_repeat = vec![0.0_f32; frames];
        WhiteNoise::new(42).fill_stereo(&mut white_l_repeat, &mut white_r_repeat);
        assert_eq!(white_l, white_l_repeat, "white noise must be deterministic");
        assert_eq!(
            white_r, white_r_repeat,
            "white right channel must be deterministic"
        );

        // Stereo decorrelation check: left and right channels must not be identical.
        assert_ne!(
            white_l, white_r,
            "white stereo channels should be decorrelated"
        );
        assert_ne!(
            pink_l, pink_r,
            "pink stereo channels should be decorrelated"
        );
        assert_ne!(
            brown_l, brown_r,
            "brown stereo channels should be decorrelated"
        );

        for (name, l, r) in [
            ("white", &white_l, &white_r),
            ("pink", &pink_l, &pink_r),
            ("brown", &brown_l, &brown_r),
        ] {
            assert_bounded_finite(l, name);
            assert_bounded_finite(r, name);
            assert!(rms(l) > 0.05, "{name} left RMS too low: {}", rms(l));
            assert!(rms(r) > 0.05, "{name} right RMS too low: {}", rms(r));
        }

        // Verify distinct spectral energy profiles: Brown < Pink < White high-frequency energy.
        let brown_hf = high_freq_energy_ratio(&brown_l);
        let pink_hf = high_freq_energy_ratio(&pink_l);
        let white_hf = high_freq_energy_ratio(&white_l);
        assert!(
            brown_hf < pink_hf && pink_hf < white_hf,
            "expected Brown ({brown_hf:.4}) < Pink ({pink_hf:.4}) < White ({white_hf:.4}) high-frequency ratio"
        );

        // Brown noise DC-offset removal keeps long-term mean near zero.
        let brown_mean =
            brown_l.iter().map(|&s| f64::from(s)).sum::<f64>() / (brown_l.len() as f64);
        assert!(
            brown_mean.abs() < 0.03,
            "brown noise mean drifted from zero: {brown_mean}"
        );
    }

    #[test]
    fn binaural_and_isochronic_tones_maintain_continuity_and_bounds() {
        let mut binaural =
            BinauralGenerator::try_new(TEST_SAMPLE_RATE, 200.0, BrainwaveBand::Alpha)
                .expect("valid binaural config");
        let frames = TEST_SAMPLE_RATE as usize;
        let mut l = vec![0.0_f32; frames];
        let mut r = vec![0.0_f32; frames];
        binaural.fill_stereo(&mut l, &mut r);

        assert_bounded_finite(&l, "binaural left");
        assert_bounded_finite(&r, "binaural right");
        assert!(rms(&l) > 0.25, "binaural left RMS too low: {}", rms(&l));
        assert!(rms(&r) > 0.25, "binaural right RMS too low: {}", rms(&r));
        assert_ne!(l, r, "binaural L/R channels must differ by beat_hz");

        // Changing band preserves phase continuity (no huge sample-to-sample jump).
        let last_l = *l.last().expect("non-empty buffer");
        binaural
            .set_band(BrainwaveBand::Beta)
            .expect("valid Beta transition");
        let (next_l, _next_r) = binaural.next_stereo_sample();
        assert!(
            (next_l - last_l).abs() < 0.05,
            "binaural phase discontinuity detected: last={last_l}, next={next_l}"
        );

        // Isochronic pulse envelope has clear active pulses and silent gaps.
        let mut iso = IsochronicGenerator::try_new(TEST_SAMPLE_RATE, 240.0, BrainwaveBand::Theta)
            .expect("valid isochronic config");
        let mut iso_l = vec![0.0_f32; frames];
        let mut iso_r = vec![0.0_f32; frames];
        iso.fill_stereo(&mut iso_l, &mut iso_r);
        assert_bounded_finite(&iso_l, "isochronic left");
        assert_eq!(iso_l, iso_r, "isochronic tone should be centered stereo");
        assert!(rms(&iso_l) > 0.1, "isochronic RMS too low: {}", rms(&iso_l));
        let silent_frames = iso_l.iter().filter(|&&s| s.abs() < 1e-6).count();
        assert!(
            silent_frames > frames / 4,
            "expected distinct silent gaps in isochronic pulse: silent_frames={silent_frames}"
        );

        // Nyquist rejection check.
        assert!(matches!(
            BinauralGenerator::try_new(8_000, 3_995.0, BrainwaveBand::Alpha),
            Err(AudioError::InvalidFrequency { name: "beat", .. })
        ));
    }

    #[test]
    fn all_chime_presets_synthesize_clean_bounded_audio() {
        let presets = [
            ChimePreset::ZenBowl,
            ChimePreset::PomodoroTick,
            ChimePreset::BreakBell,
            ChimePreset::WestminsterQuarter,
            ChimePreset::AlarmCrescendoPulse,
        ];

        for preset in presets {
            let buf =
                synthesize_chime(preset, TEST_SAMPLE_RATE).expect("chime synthesis should succeed");
            assert!(!buf.is_empty(), "{preset:?} produced empty buffer");
            assert_bounded_finite(buf.left(), "chime left");
            assert_bounded_finite(buf.right(), "chime right");
            assert!(
                rms(buf.left()) > 0.01,
                "{preset:?} left RMS unexpectedly silent: {}",
                rms(buf.left())
            );
            assert!(
                rms(buf.right()) > 0.01,
                "{preset:?} right RMS unexpectedly silent: {}",
                rms(buf.right())
            );
        }
    }

    #[test]
    fn mixer_supports_presets_all_sources_ducking_and_soft_limiting() {
        // Test serialization round-trip of SoundscapePreset including all source kinds.
        let preset = SoundscapePreset::try_new(
            "Complete Sanctuary",
            0.9,
            0.2,
            vec![
                SoundscapeChannel::try_new(
                    "Pink",
                    SoundscapeSource::Noise {
                        kind: NoiseKind::Pink,
                        seed: 7,
                    },
                    0.8,
                    ChannelState::Active,
                )
                .expect("valid channel"),
                SoundscapeChannel::try_new(
                    "Binaural",
                    SoundscapeSource::Binaural {
                        carrier_hz: 180.0,
                        band: BrainwaveBand::Custom(8.5),
                    },
                    0.5,
                    ChannelState::Active,
                )
                .expect("valid channel"),
                SoundscapeChannel::try_new(
                    "Isochronic",
                    SoundscapeSource::Isochronic {
                        carrier_hz: 220.0,
                        band: BrainwaveBand::Gamma,
                    },
                    0.4,
                    ChannelState::Muted,
                )
                .expect("valid channel"),
                SoundscapeChannel::try_new(
                    "Rain",
                    SoundscapeSource::Rain {
                        seed: 11,
                        intensity: 0.7,
                    },
                    0.8,
                    ChannelState::Active,
                )
                .expect("valid channel"),
                SoundscapeChannel::try_new(
                    "Wind",
                    SoundscapeSource::Wind {
                        seed: 13,
                        gustiness: 0.6,
                    },
                    0.8,
                    ChannelState::Active,
                )
                .expect("valid channel"),
                SoundscapeChannel::try_new(
                    "Fireplace",
                    SoundscapeSource::Fireplace {
                        seed: 17,
                        crackle: 0.8,
                    },
                    0.8,
                    ChannelState::Active,
                )
                .expect("valid channel"),
            ],
        )
        .expect("valid preset");

        let json = serde_json::to_string(&preset).expect("preset serializes");
        let restored: SoundscapePreset = serde_json::from_str(&json).expect("preset deserializes");
        assert_eq!(preset, restored, "preset round-trip mismatch");

        let mut mixer =
            SoundscapeMixer::from_preset(TEST_SAMPLE_RATE, &restored).expect("mixer builds");
        assert_eq!(mixer.channel_count(), 6);
        assert!((mixer.ducking_gain() - 1.0).abs() < 1e-6);

        // Even with 5 loud active channels, master soft limiter keeps samples strictly in [-1, 1].
        let hot_buf = mixer.render_stereo(4_096);
        assert_bounded_finite(hot_buf.left(), "hot mix left");
        assert_bounded_finite(hot_buf.right(), "hot mix right");
        assert!(rms(hot_buf.left()) > 0.1, "mixed output should be audible");

        // Trigger a chime and verify smooth ducking drops toward ducking_floor (0.2), then recovers.
        mixer
            .trigger_chime(ChimePreset::BreakBell, 0.7)
            .expect("trigger chime");
        assert_eq!(mixer.active_chime_count(), 1);

        // Render 150 ms while bell rings -> ducking_gain should drop well below 0.5.
        let during = mixer.render_stereo((TEST_SAMPLE_RATE as f32 * 0.15) as usize);
        assert_bounded_finite(during.left(), "ducked mix left");
        assert_bounded_finite(during.right(), "ducked mix right");
        assert!(
            mixer.ducking_gain() < 0.35,
            "expected ducking gain to drop toward 0.2 during chime, got {}",
            mixer.ducking_gain()
        );

        // Render past the 1.8 s bell + 1.5 s release -> chime completes and ducking recovers toward 1.0.
        let after = mixer.render_stereo(TEST_SAMPLE_RATE as usize * 3);
        assert_bounded_finite(after.left(), "post-chime mix left");
        assert_eq!(mixer.active_chime_count(), 0);
        assert!(
            mixer.ducking_gain() > 0.9,
            "expected ducking gain to recover near 1.0 after chime, got {}",
            mixer.ducking_gain()
        );
    }

    #[test]
    fn crescendo_curves_are_strictly_monotonic_and_respect_bounds() {
        for curve in [CrescendoCurve::Linear, CrescendoCurve::Exponential] {
            let ctrl =
                CrescendoController::try_new(curve, 30.0, 0.05, 0.95).expect("valid crescendo");
            assert!((ctrl.gain_at(0.0) - 0.05).abs() < 1e-6);
            assert!((ctrl.gain_at(30.0) - 0.95).abs() < 1e-6);
            assert!((ctrl.gain_at(99.0) - 0.95).abs() < 1e-6);

            let mut prev = ctrl.gain_at(0.0);
            for step in 1..=60 {
                let t = step as f32 * 0.5;
                let g = ctrl.gain_at(t);
                assert!(
                    g > prev,
                    "{curve:?} curve not strictly increasing at t={t}: prev={prev}, g={g}"
                );
                assert!((0.05..=0.95).contains(&g));
                prev = g;
            }
        }

        // Exponential curve must start quieter than linear at midpoint.
        let lin = CrescendoController::try_new(CrescendoCurve::Linear, 20.0, 0.0, 1.0)
            .expect("valid linear");
        let exp = CrescendoController::try_new(CrescendoCurve::Exponential, 20.0, 0.0, 1.0)
            .expect("valid exponential");
        assert!(
            exp.gain_at(10.0) < lin.gain_at(10.0),
            "exponential midpoint ({}) should sit below linear midpoint ({})",
            exp.gain_at(10.0),
            lin.gain_at(10.0)
        );
    }

    #[test]
    fn wav_encoder_produces_spec_compliant_riff_wave_header_and_payload() {
        let left = [0.0_f32, 0.5, 1.0, -1.0, f32::NAN];
        let right = [0.0_f32, -0.5, -1.0, 1.0, f32::INFINITY];
        let wav = encode_wav_pcm16(48_000, &left, &right).expect("encode wav");

        let expected_data_bytes = (left.len() * 4) as u32;
        let expected_riff_size = 36 + expected_data_bytes;
        assert_eq!(wav.len(), WAV_HEADER_BYTES + expected_data_bytes as usize);

        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(
            u32::from_le_bytes(wav[4..8].try_into().unwrap()),
            expected_riff_size
        );
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(u32::from_le_bytes(wav[16..20].try_into().unwrap()), 16);
        assert_eq!(u16::from_le_bytes(wav[20..22].try_into().unwrap()), 1); // PCM
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 2); // Stereo
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 48_000);
        assert_eq!(
            u32::from_le_bytes(wav[28..32].try_into().unwrap()),
            48_000 * 4
        );
        assert_eq!(u16::from_le_bytes(wav[32..34].try_into().unwrap()), 4); // Block align
        assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16); // Bits/sample
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(
            u32::from_le_bytes(wav[40..44].try_into().unwrap()),
            expected_data_bytes
        );

        // Verify quantized PCM16 samples including NaN/Inf mapped cleanly to 0.
        let (chunks, remainder) = wav[WAV_HEADER_BYTES..].as_chunks::<2>();
        assert!(remainder.is_empty(), "PCM16 payload must be 2-byte aligned");
        let pcm: Vec<i16> = chunks.iter().map(|&c| i16::from_le_bytes(c)).collect();
        assert_eq!(pcm[0], 0);
        assert_eq!(pcm[1], 0);
        assert_eq!(pcm[4], i16::MAX);
        assert_eq!(pcm[5], -i16::MAX);
        assert_eq!(pcm[8], 0, "NaN must encode as silence");
        assert_eq!(pcm[9], 0, "Inf must encode as silence");

        // Mismatched stereo lengths return structured error.
        assert!(matches!(
            encode_wav_pcm16(44_100, &[0.0, 0.1], &[0.0]),
            Err(AudioError::ChannelLengthMismatch {
                left_len: 2,
                right_len: 1
            })
        ));
        assert!(matches!(
            encode_wav_pcm16(0, &[0.0], &[0.0]),
            Err(AudioError::InvalidSampleRate { sample_rate: 0 })
        ));
    }

    #[test]
    fn curated_presets_muting_crescendo_apply_and_chime_wav_pipeline() {
        // Curated presets load cleanly, render non-zero bounded audio, and round-trip via to_preset.
        for preset in [
            SoundscapePreset::deep_focus(),
            SoundscapePreset::rainy_study(),
        ] {
            let mut mixer =
                SoundscapeMixer::from_preset(TEST_SAMPLE_RATE, &preset).expect("valid preset");
            let buf = mixer.render_stereo(4_096);
            assert_bounded_finite(buf.left(), preset.name());
            assert_bounded_finite(buf.right(), preset.name());
            assert!(rms(buf.left()) > 0.02, "{} was silent", preset.name());
            assert_eq!(mixer.to_preset(preset.name()), preset);
        }

        // Muting all channels smoothly decays output toward silence.
        let mut mixer = SoundscapeMixer::try_new(TEST_SAMPLE_RATE).expect("valid mixer");
        let ch = mixer
            .add_channel(
                SoundscapeChannel::try_new(
                    "White",
                    SoundscapeSource::Noise {
                        kind: NoiseKind::White,
                        seed: 0,
                    },
                    0.8,
                    ChannelState::Active,
                )
                .expect("valid channel"),
            )
            .expect("add channel");
        assert_eq!(ch, 0);
        mixer
            .set_channel_state(0, ChannelState::Muted)
            .expect("mute channel");
        // Advance past smoothing tail (200 ms) then confirm near-silence.
        let _ = mixer.render_stereo(TEST_SAMPLE_RATE as usize / 5);
        let muted = mixer.render_stereo(2_048);
        assert!(
            rms(muted.left()) < 1e-4,
            "muted channel should settle to silence, got RMS {}",
            rms(muted.left())
        );
        assert!(matches!(
            mixer.set_channel_gain(9, 0.5),
            Err(AudioError::ChannelOutOfBounds {
                index: 9,
                channel_count: 1
            })
        ));

        // Crescendo apply_stereo produces strictly rising envelope over a constant tone.
        let mut crescendo =
            CrescendoController::try_new(CrescendoCurve::Exponential, 1.0, 0.05, 0.9)
                .expect("valid crescendo");
        let mut l = vec![0.8_f32; TEST_SAMPLE_RATE as usize];
        let mut r = vec![0.8_f32; TEST_SAMPLE_RATE as usize];
        crescendo
            .apply_stereo(TEST_SAMPLE_RATE, &mut l, &mut r)
            .expect("apply crescendo");
        assert_bounded_finite(&l, "crescendo left");
        assert_bounded_finite(&r, "crescendo right");
        assert!(crescendo.is_finished());
        let first_quarter_rms = rms(&l[..10_000]);
        let last_quarter_rms = rms(&l[34_000..]);
        assert!(
            last_quarter_rms > first_quarter_rms * 3.0,
            "crescendo should swell significantly: start={first_quarter_rms}, end={last_quarter_rms}"
        );

        // Chime synthesis directly encodes to spec-compliant RIFF/WAVE bytes.
        let chime = synthesize_chime(ChimePreset::ZenBowl, TEST_SAMPLE_RATE).expect("zen bowl");
        let wav = chime.to_wav_pcm16().expect("chime wav");
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), WAV_HEADER_BYTES + chime.len() * 4);
    }

    #[test]
    fn validation_errors_reject_invalid_parameters() {
        assert!(matches!(
            CrescendoController::try_new(CrescendoCurve::Linear, -1.0, 0.1, 0.9),
            Err(AudioError::InvalidDuration { .. })
        ));
        assert!(matches!(
            CrescendoController::try_new(CrescendoCurve::Linear, 5.0, 0.8, 0.2),
            Err(AudioError::InvalidGainRange { .. })
        ));
        assert!(matches!(
            SoundscapeChannel::try_new(
                "Bad Gain",
                SoundscapeSource::Noise {
                    kind: NoiseKind::Brown,
                    seed: 1,
                },
                1.5,
                ChannelState::Active,
            ),
            Err(AudioError::InvalidNormalizedValue { name: "gain", .. })
        ));
        let mut iso = IsochronicGenerator::try_new(TEST_SAMPLE_RATE, 220.0, BrainwaveBand::Delta)
            .expect("valid iso");
        assert!(matches!(
            iso.set_duty_cycle(0.0),
            Err(AudioError::InvalidDutyCycle { .. })
        ));
        assert!(matches!(
            iso.set_duty_cycle(1.2),
            Err(AudioError::InvalidDutyCycle { .. })
        ));
    }
}
