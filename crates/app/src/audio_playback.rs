//! Native cross-platform audio playback bridging `ecclesia-audio` pure-Rust DSP
//! with NSH v0.7.2's built-in `Sound` playback engine.
//!
//! Works across Windows, macOS, Linux, iOS, and Android with zero external audio crates,
//! and gracefully no-ops in headless test environments where audio hardware is unavailable.

use std::time::Duration;

use ecclesia_audio::{
    BrainwaveBand, ChannelState, ChimePreset, NoiseKind, SoundscapeChannel, SoundscapeMixer,
    SoundscapePreset, SoundscapeSource, encode_wav_pcm16, synthesize_chime,
};
use nsh_core::prelude::*;

/// Sample rate for crisp one-shot horological chimes (`44.1 kHz` CD quality).
const CHIME_SAMPLE_RATE: u32 = 44_100;

/// Sample rate for lightweight looping ambient soundscapes (`22.05 kHz` stereo, ~441 KiB per 5s loop).
const AMBIENT_SAMPLE_RATE: u32 = 22_050;

/// Duration of each seamlessly crossfaded ambient soundscape loop segment.
const AMBIENT_LOOP_SECS: f32 = 5.0;

/// Crossfade overlap length at loop boundaries to eliminate clicks/pops.
const AMBIENT_XFADE_SECS: f32 = 0.40;

/// Synthesizes and plays a one-shot [`ChimePreset`] asynchronously via NSH's native audio stack.
///
/// Silently no-ops if the host reports audio unavailable (e.g., headless tests or muted sandbox).
pub(crate) fn play_chime_preset(preset: ChimePreset, volume: f32) {
    let Ok(buffer) = synthesize_chime(preset, CHIME_SAMPLE_RATE) else {
        return;
    };
    let Ok(wav) = encode_wav_pcm16(buffer.sample_rate(), buffer.left(), buffer.right()) else {
        return;
    };
    play_wav_bytes(wav, volume);
}

/// Plays already-encoded stereo PCM16 WAV bytes natively on the current platform.
pub(crate) fn play_wav_bytes(wav: Vec<u8>, volume: f32) {
    let vol = volume.clamp(0.0, 1.0);
    let _task = spawn(async move {
        if let Ok(sound) = load_sound(wav).await {
            sound.play(vol, 1.0);
        }
    });
}

/// Synthesizes a seamless, click-free stereo PCM16 WAV loop for the active ambient
/// soundscape preset, procedural noise color, and binaural focus band.
#[must_use]
pub(crate) fn synthesize_ambient_loop_wav(
    preset: &SoundscapePreset,
    noise: NoiseKind,
    band: Option<BrainwaveBand>,
    noise_level: u8,
    binaural_level: u8,
) -> Option<Vec<u8>> {
    let mut mixer = SoundscapeMixer::from_preset(AMBIENT_SAMPLE_RATE, preset).ok()?;
    let noise_gain = (f32::from(noise_level.min(100)) / 100.0) * 0.34;
    if noise_gain > 0.001 {
        let _ = mixer.add_channel(
            SoundscapeChannel::try_new(
                "User Noise Layer",
                SoundscapeSource::Noise {
                    kind: noise,
                    seed: 0xEC_C1_E5_1A,
                },
                noise_gain,
                ChannelState::Active,
            )
            .ok()?,
        );
    }
    let band_gain = (f32::from(binaural_level.min(100)) / 100.0) * 0.24;
    if let Some(active_band) = band
        && band_gain > 0.001
    {
        let _ = mixer.add_channel(
            SoundscapeChannel::try_new(
                "User Binaural Band",
                SoundscapeSource::Binaural {
                    carrier_hz: 210.0,
                    band: active_band,
                },
                band_gain,
                ChannelState::Active,
            )
            .ok()?,
        );
    }

    let loop_frames = (AMBIENT_SAMPLE_RATE as f32 * AMBIENT_LOOP_SECS) as usize;
    let xfade_frames = (AMBIENT_SAMPLE_RATE as f32 * AMBIENT_XFADE_SECS) as usize;
    let total_frames = loop_frames + xfade_frames;

    let mut left = vec![0.0_f32; total_frames];
    let mut right = vec![0.0_f32; total_frames];
    mixer.fill_stereo(&mut left, &mut right);

    // Equal-power crossfade tail into head so looping is completely click-free.
    for i in 0..xfade_frames {
        let t = (i as f32) / (xfade_frames as f32);
        let fade_in = t.sqrt();
        let fade_out = (1.0 - t).sqrt();
        left[i] = left[i] * fade_in + left[loop_frames + i] * fade_out;
        right[i] = right[i] * fade_in + right[loop_frames + i] * fade_out;
    }

    encode_wav_pcm16(
        AMBIENT_SAMPLE_RATE,
        &left[..loop_frames],
        &right[..loop_frames],
    )
    .ok()
}

/// Reactive ambient loop handle managed inside the app shell.
#[derive(Clone, Copy)]
pub(crate) struct AmbientAudioHandle {
    current_sound: Stored<Option<Sound>>,
    generation: Signal<u64>,
    playing_flag: Signal<bool>,
}

impl AmbientAudioHandle {
    /// Creates an idle ambient soundscape audio controller.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            current_sound: stored(None),
            generation: signal(0),
            playing_flag: signal(false),
        }
    }

    /// Stops any currently playing ambient sound immediately.
    pub(crate) fn stop(self) {
        self.playing_flag.set(false);
        self.generation.update(|g| *g = g.wrapping_add(1));
        if let Some(sound) = self.current_sound.try_with(Option::take).flatten() {
            sound.stop();
        }
    }

    /// Starts (or restarts with updated layers) seamless looping playback for the given
    /// preset, noise color, optional binaural band, and mixer gain levels (`0..=100`).
    pub(crate) fn start(
        self,
        preset: SoundscapePreset,
        noise: NoiseKind,
        band: Option<BrainwaveBand>,
        noise_level: u8,
        binaural_level: u8,
    ) {
        self.stop();
        self.playing_flag.set(true);
        let mut my_gen = 0_u64;
        self.generation.update(|g| {
            *g = g.wrapping_add(1);
            my_gen = *g;
        });

        let Some(wav) =
            synthesize_ambient_loop_wav(&preset, noise, band, noise_level, binaural_level)
        else {
            return;
        };

        let _task = spawn(async move {
            let Ok(sound) = load_sound(wav).await else {
                return;
            };
            if self.generation.get_untracked() != my_gen || !self.playing_flag.get_untracked() {
                return;
            }
            let _ = self.current_sound.replace(Some(sound.clone()));
            sound.play(0.72, 1.0);
        });
    }

    /// Called on a periodic interval (~4.8s) to re-trigger the loaded seamless loop while active.
    pub(crate) fn tick_loop(self) {
        if !self.playing_flag.get_untracked() {
            return;
        }
        let _ = self.current_sound.try_with(|slot| {
            if let Some(sound) = slot.as_ref() {
                sound.play(0.72, 1.0);
            }
        });
    }

    /// Loop re-trigger interval matching the synthesized loop duration minus tiny overlap.
    #[must_use]
    pub(crate) const fn loop_interval() -> Duration {
        Duration::from_millis(4_850)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambient_loop_wav_synthesizes_valid_bounded_stereo_riff_wave() {
        let wav = synthesize_ambient_loop_wav(
            &SoundscapePreset::deep_focus(),
            NoiseKind::Pink,
            Some(BrainwaveBand::Alpha),
            70,
            45,
        )
        .expect("ambient WAV synthesis must succeed");
        assert!(wav.len() > 44);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
    }
}
