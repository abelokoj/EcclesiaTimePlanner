//! Zero-knowledge cryptographic primitives for Ecclesia Time Planner (Phase 1).
//!
//! Domain-separated HKDF-SHA256 salt ensures cryptographic independence from sibling
//! Ecclesia applications even when importing the same BIP-39 recovery phrase.

/// HKDF-SHA256 domain-separation salt for Ecclesia Time Planner v1 vaults.
pub const VAULT_HKDF_SALT: &[u8] = b"ecclesiatimeplanner-v1";

/// Wire magic header for ECSP v1 encrypted sync envelopes.
pub const ECSP_MAGIC: &[u8; 4] = b"ECSP";
