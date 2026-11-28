//! Ambient focus soundscape mixer and procedural DSP engine (Phase 2).

/// Supported procedural noise profiles for focus soundscapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NoiseKind {
    /// Flat-spectrum white noise.
    White,
    /// Soft 1/f pink noise.
    Pink,
    /// Deep 1/f^2 brown noise.
    Brown,
}
