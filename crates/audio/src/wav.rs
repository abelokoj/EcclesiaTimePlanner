//! Spec-compliant 16-bit stereo PCM RIFF/WAVE encoder.

use crate::error::{AudioError, validate_sample_rate};

/// Fixed RIFF/WAVE header size in bytes for uncompressed PCM.
pub const WAV_HEADER_BYTES: usize = 44;

/// Number of interleaved channels emitted by [`encode_wav_pcm16`].
const STEREO_CHANNELS: u16 = 2;

/// Bits per PCM sample emitted by [`encode_wav_pcm16`].
const BITS_PER_SAMPLE: u16 = 16;

/// Bytes per stereo frame (`2 channels * 2 bytes`).
const BLOCK_ALIGN: u16 = STEREO_CHANNELS * (BITS_PER_SAMPLE / 8);

/// Standard PCM format tag (`WAVE_FORMAT_PCM`).
const WAVE_FORMAT_PCM: u16 = 1;

/// Size in bytes of the standard PCM `fmt ` chunk payload.
const FMT_CHUNK_SIZE: u32 = 16;

/// Encodes stereo floating-point audio slices into a 16-bit PCM RIFF/WAVE byte buffer.
///
/// The returned bytes conform to the standard 44-byte RIFF/WAVE header followed by
/// little-endian interleaved `[L0, R0, L1, R1, ...]` signed 16-bit samples, ready to pass
/// directly into `nsh_core::audio::SoundSource::Bytes`.
///
/// Non-finite samples are safely mapped to `0`, and out-of-range values are clamped to
/// `[-1.0, 1.0]` before quantization.
///
/// # Errors
///
/// Returns [`AudioError::InvalidSampleRate`] if `sample_rate` is zero or its byte rate
/// overflows `u32`, [`AudioError::ChannelLengthMismatch`] if `left.len() != right.len()`,
/// or [`AudioError::PayloadTooLarge`] if the total RIFF chunk size exceeds `u32::MAX`.
pub fn encode_wav_pcm16(
    sample_rate: u32,
    left: &[f32],
    right: &[f32],
) -> Result<Vec<u8>, AudioError> {
    let sample_rate = validate_sample_rate(sample_rate)?;
    if left.len() != right.len() {
        return Err(AudioError::ChannelLengthMismatch {
            left_len: left.len(),
            right_len: right.len(),
        });
    }

    let frames = left.len();
    let byte_rate = sample_rate
        .checked_mul(u32::from(BLOCK_ALIGN))
        .ok_or(AudioError::InvalidSampleRate { sample_rate })?;

    let data_bytes_usize =
        frames
            .checked_mul(usize::from(BLOCK_ALIGN))
            .ok_or(AudioError::PayloadTooLarge {
                sample_frames: frames,
            })?;
    let data_bytes = u32::try_from(data_bytes_usize).map_err(|_| AudioError::PayloadTooLarge {
        sample_frames: frames,
    })?;
    // RIFF chunk size = 4 ("WAVE") + 8 + 16 ("fmt ") + 8 ("data" header) + data_bytes = 36 + data_bytes.
    let riff_chunk_size = 36_u32
        .checked_add(data_bytes)
        .ok_or(AudioError::PayloadTooLarge {
            sample_frames: frames,
        })?;

    let total_bytes =
        WAV_HEADER_BYTES
            .checked_add(data_bytes_usize)
            .ok_or(AudioError::PayloadTooLarge {
                sample_frames: frames,
            })?;
    let mut out = Vec::with_capacity(total_bytes);

    // RIFF header
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_chunk_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");

    // fmt chunk
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&FMT_CHUNK_SIZE.to_le_bytes());
    out.extend_from_slice(&WAVE_FORMAT_PCM.to_le_bytes());
    out.extend_from_slice(&STEREO_CHANNELS.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&BLOCK_ALIGN.to_le_bytes());
    out.extend_from_slice(&BITS_PER_SAMPLE.to_le_bytes());

    // data chunk
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());

    // Interleaved little-endian signed 16-bit PCM frames
    for (&l, &r) in left.iter().zip(right.iter()) {
        out.extend_from_slice(&f32_to_pcm16(l).to_le_bytes());
        out.extend_from_slice(&f32_to_pcm16(r).to_le_bytes());
    }

    Ok(out)
}

/// Quantizes a normalized `f32` sample in `[-1.0, 1.0]` to symmetric signed 16-bit PCM.
#[inline]
fn f32_to_pcm16(sample: f32) -> i16 {
    if !sample.is_finite() {
        return 0;
    }
    let clamped = sample.clamp(-1.0, 1.0);
    (clamped * f32::from(i16::MAX)).round() as i16
}
