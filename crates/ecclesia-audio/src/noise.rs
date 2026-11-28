//! Deterministic procedural colored noise generators (white, pink, and brown).

use serde::{Deserialize, Serialize};

use crate::error::soft_limit;

/// Golden-ratio offset applied to derive an independent right-channel PRNG stream.
const STEREO_SEED_OFFSET: u64 = 0x9E37_79B9_7F4A_7C15;

/// Scaling factor applied to uniform `[-1.0, 1.0)` white noise before soft limiting.
///
/// Keeps perceived loudness balanced alongside pink and brown noise (~0.32 RMS).
const WHITE_OUTPUT_GAIN: f32 = 0.55;

/// Scaling factor applied to Paul Kellet's 7-stage pink noise filter sum.
const PINK_OUTPUT_GAIN: f32 = 0.18;

/// Leaky integrator feedback coefficient for brown noise (`1/f^2` spectral slope).
const BROWN_LEAK: f32 = 0.995;

/// Integrator input step size for brown noise.
const BROWN_STEP: f32 = 0.06;

/// One-pole DC-blocking high-pass coefficient for brown noise (~7 Hz at 44.1 kHz).
const BROWN_DC_BLOCK_R: f32 = 0.999;

/// Supported procedural noise profiles for focus soundscapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum NoiseKind {
    /// Flat-spectrum white noise.
    White,
    /// Soft 1/f pink noise.
    Pink,
    /// Deep 1/f^2 brown noise.
    Brown,
}

/// Deterministic `SplitMix64` expander used to initialize `Xoshiro256StarStar` state.
#[derive(Debug, Clone, Copy)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// Fast, deterministic `Xoshiro256**` pseudo-random number generator.
///
/// Uses zero external RNG dependencies so DSP output is bit-identical across all
/// desktop, mobile, and WebAssembly targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Xoshiro256StarStar {
    state: [u64; 4],
}

impl Xoshiro256StarStar {
    /// Seeds a generator via `SplitMix64`, guaranteeing a non-zero state even for `seed == 0`.
    pub(crate) fn from_seed(seed: u64) -> Self {
        let mut sm = SplitMix64::new(seed);
        let mut state = [sm.next_u64(), sm.next_u64(), sm.next_u64(), sm.next_u64()];
        if state == [0, 0, 0, 0] {
            state[0] = STEREO_SEED_OFFSET;
        }
        Self { state }
    }

    /// Returns the next 64-bit pseudo-random integer.
    #[inline]
    pub(crate) fn next_u64(&mut self) -> u64 {
        let result = self.state[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = self.state[1] << 17;

        self.state[2] ^= self.state[0];
        self.state[3] ^= self.state[1];
        self.state[1] ^= self.state[2];
        self.state[0] ^= self.state[3];

        self.state[2] ^= t;
        self.state[3] = self.state[3].rotate_left(45);

        result
    }

    /// Returns a uniform sample in `[0.0, 1.0)`.
    #[inline]
    pub(crate) fn next_unit_f32(&mut self) -> f32 {
        // Use the upper 24 bits to fill the f32 significand evenly.
        const SCALE: f32 = 1.0 / ((1u32 << 24) as f32);
        ((self.next_u64() >> 40) as u32) as f32 * SCALE
    }

    /// Returns a uniform bipolar sample in `[-1.0, 1.0)`.
    #[inline]
    pub(crate) fn next_bipolar_f32(&mut self) -> f32 {
        self.next_unit_f32() * 2.0 - 1.0
    }
}

/// Deterministic stereo-decorrelated flat-spectrum white noise generator.
#[derive(Debug, Clone)]
pub struct WhiteNoise {
    left_rng: Xoshiro256StarStar,
    right_rng: Xoshiro256StarStar,
}

impl WhiteNoise {
    /// Creates a new stereo white noise generator from a deterministic seed.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            left_rng: Xoshiro256StarStar::from_seed(seed),
            right_rng: Xoshiro256StarStar::from_seed(seed.wrapping_add(STEREO_SEED_OFFSET)),
        }
    }

    /// Generates the next stereo `(left, right)` sample pair bounded strictly within `(-1.0, 1.0)`.
    #[inline]
    #[must_use]
    pub fn next_stereo_sample(&mut self) -> (f32, f32) {
        let l = soft_limit(self.left_rng.next_bipolar_f32() * WHITE_OUTPUT_GAIN);
        let r = soft_limit(self.right_rng.next_bipolar_f32() * WHITE_OUTPUT_GAIN);
        (l, r)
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

/// Per-channel state for Paul Kellet's 7-stage `1/f` pinking filter.
#[derive(Debug, Clone, Copy, Default)]
struct PinkFilterState {
    b0: f32,
    b1: f32,
    b2: f32,
    b3: f32,
    b4: f32,
    b5: f32,
    b6: f32,
}

impl PinkFilterState {
    #[inline]
    fn process(&mut self, white: f32) -> f32 {
        // Paul Kellet's precision 7-pole approximation of a -3 dB/octave pink filter.
        self.b0 = 0.99886 * self.b0 + white * 0.055_517_9;
        self.b1 = 0.99332 * self.b1 + white * 0.075_075_9;
        self.b2 = 0.96900 * self.b2 + white * 0.153_852;
        self.b3 = 0.86650 * self.b3 + white * 0.310_485_6;
        self.b4 = 0.55000 * self.b4 + white * 0.532_952_2;
        self.b5 = -0.7616 * self.b5 - white * 0.016_898_0;
        let pink =
            self.b0 + self.b1 + self.b2 + self.b3 + self.b4 + self.b5 + self.b6 + white * 0.5362;
        self.b6 = white * 0.115_926;
        soft_limit(pink * PINK_OUTPUT_GAIN)
    }
}

/// Deterministic stereo-decorrelated `1/f` pink noise generator using Paul Kellet's filter.
#[derive(Debug, Clone)]
pub struct PinkNoise {
    left_rng: Xoshiro256StarStar,
    right_rng: Xoshiro256StarStar,
    left_filter: PinkFilterState,
    right_filter: PinkFilterState,
}

impl PinkNoise {
    /// Creates a new stereo pink noise generator from a deterministic seed.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            left_rng: Xoshiro256StarStar::from_seed(seed),
            right_rng: Xoshiro256StarStar::from_seed(seed.wrapping_add(STEREO_SEED_OFFSET)),
            left_filter: PinkFilterState::default(),
            right_filter: PinkFilterState::default(),
        }
    }

    /// Generates the next stereo `(left, right)` sample pair bounded strictly within `(-1.0, 1.0)`.
    #[inline]
    #[must_use]
    pub fn next_stereo_sample(&mut self) -> (f32, f32) {
        let l = self.left_filter.process(self.left_rng.next_bipolar_f32());
        let r = self.right_filter.process(self.right_rng.next_bipolar_f32());
        (l, r)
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

/// Per-channel leaky integrator with DC-offset removal for `1/f^2` brown noise.
#[derive(Debug, Clone, Copy, Default)]
struct BrownFilterState {
    integrator: f32,
    dc_prev_in: f32,
    dc_prev_out: f32,
}

impl BrownFilterState {
    #[inline]
    fn process(&mut self, white: f32) -> f32 {
        self.integrator = self.integrator * BROWN_LEAK + white * BROWN_STEP;
        // One-pole DC-blocking high-pass filter removes sub-audible drift.
        let dc_free = self.integrator - self.dc_prev_in + BROWN_DC_BLOCK_R * self.dc_prev_out;
        self.dc_prev_in = self.integrator;
        self.dc_prev_out = dc_free;
        soft_limit(dc_free)
    }
}

/// Deterministic stereo-decorrelated `1/f^2` brown noise generator with DC-offset removal.
#[derive(Debug, Clone)]
pub struct BrownNoise {
    left_rng: Xoshiro256StarStar,
    right_rng: Xoshiro256StarStar,
    left_filter: BrownFilterState,
    right_filter: BrownFilterState,
}

impl BrownNoise {
    /// Creates a new stereo brown noise generator from a deterministic seed.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            left_rng: Xoshiro256StarStar::from_seed(seed),
            right_rng: Xoshiro256StarStar::from_seed(seed.wrapping_add(STEREO_SEED_OFFSET)),
            left_filter: BrownFilterState::default(),
            right_filter: BrownFilterState::default(),
        }
    }

    /// Generates the next stereo `(left, right)` sample pair bounded strictly within `(-1.0, 1.0)`.
    #[inline]
    #[must_use]
    pub fn next_stereo_sample(&mut self) -> (f32, f32) {
        let l = self.left_filter.process(self.left_rng.next_bipolar_f32());
        let r = self.right_filter.process(self.right_rng.next_bipolar_f32());
        (l, r)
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

/// Unified procedural noise generator dispatching over [`NoiseKind`].
#[derive(Debug, Clone)]
pub enum NoiseGenerator {
    /// Flat-spectrum white noise runtime.
    White(WhiteNoise),
    /// `1/f` pink noise runtime.
    Pink(PinkNoise),
    /// `1/f^2` brown noise runtime.
    Brown(BrownNoise),
}

impl NoiseGenerator {
    /// Creates a stereo noise generator matching the requested [`NoiseKind`] and seed.
    #[must_use]
    pub fn new(kind: NoiseKind, seed: u64) -> Self {
        match kind {
            NoiseKind::White => Self::White(WhiteNoise::new(seed)),
            NoiseKind::Pink => Self::Pink(PinkNoise::new(seed)),
            NoiseKind::Brown => Self::Brown(BrownNoise::new(seed)),
        }
    }

    /// Returns the [`NoiseKind`] produced by this generator.
    #[must_use]
    pub const fn kind(&self) -> NoiseKind {
        match self {
            Self::White(_) => NoiseKind::White,
            Self::Pink(_) => NoiseKind::Pink,
            Self::Brown(_) => NoiseKind::Brown,
        }
    }

    /// Generates the next stereo `(left, right)` sample pair.
    #[inline]
    #[must_use]
    pub fn next_stereo_sample(&mut self) -> (f32, f32) {
        match self {
            Self::White(gen_white) => gen_white.next_stereo_sample(),
            Self::Pink(gen_pink) => gen_pink.next_stereo_sample(),
            Self::Brown(gen_brown) => gen_brown.next_stereo_sample(),
        }
    }

    /// Fills stereo left and right slices up to `left.len().min(right.len())` frames.
    pub fn fill_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        match self {
            Self::White(gen_white) => gen_white.fill_stereo(left, right),
            Self::Pink(gen_pink) => gen_pink.fill_stereo(left, right),
            Self::Brown(gen_brown) => gen_brown.fill_stereo(left, right),
        }
    }
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync + 'static>() {}
    assert_send_sync::<NoiseKind>();
    assert_send_sync::<WhiteNoise>();
    assert_send_sync::<PinkNoise>();
    assert_send_sync::<BrownNoise>();
    assert_send_sync::<NoiseGenerator>();
};
