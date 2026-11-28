//! Independent cryptographic self-verification audit (`ecclesia-time verify-crypto`).

use std::collections::HashSet;
use std::io::Write;

use ecclesia_crypto::{
    AadContext, CryptoError, ECSP_MAGIC, EcspEnvelope, InboxPublicKey, ObjectKind, PADME_MIN_LEN,
    RecoveryMnemonic, VAULT_HKDF_SALT, VaultKeyring, generate_nonce, open_from_inbox,
    open_xchacha20, pad_padme, padme_bucket_len, seal_to_inbox, seal_xchacha20, unpad_padme,
};

use crate::error::CliError;

/// Standard BIP-39 24-word all-zero entropy Known-Answer Test (KAT) mnemonic.
const BIP39_KAT_MNEMONIC_24: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon art";

/// Pass/fail status of an individual cryptographic audit check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CryptoCheckStatus {
    /// Verification check succeeded.
    Passed,
    /// Verification check failed.
    Failed,
}

/// Outcome of a single check within [`CryptoVerificationReport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CryptoCheckResult {
    /// Short human-readable check name.
    pub name: &'static str,
    /// Pass or fail status.
    pub status: CryptoCheckStatus,
    /// Concise diagnostic detail for audit output.
    pub detail: String,
}

/// Aggregate audit report produced by [`run_crypto_verification`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CryptoVerificationReport {
    /// Ordered list of executed cryptographic checks.
    pub checks: Vec<CryptoCheckResult>,
}

impl CryptoVerificationReport {
    /// Returns the number of checks that passed.
    #[must_use]
    pub fn passed_count(&self) -> usize {
        self.checks
            .iter()
            .filter(|check| check.status == CryptoCheckStatus::Passed)
            .count()
    }

    /// Returns the total number of checks executed.
    #[must_use]
    pub fn total_count(&self) -> usize {
        self.checks.len()
    }

    /// Returns `true` only when every check in the suite passed.
    #[must_use]
    pub fn all_passed(&self) -> bool {
        self.passed_count() == self.total_count()
    }
}

/// Runs the independent 5-check cryptographic self-verification suite in memory.
#[must_use]
pub fn run_crypto_verification() -> CryptoVerificationReport {
    let checks = vec![
        eval_check("BIP-39 KAT & HKDF derivation", verify_bip39_kat),
        eval_check(
            "XChaCha20-Poly1305 + CBOR AAD tamper",
            verify_xchacha20_aad_tamper,
        ),
        eval_check(
            "Ed25519 signature & ECSP envelope",
            verify_ed25519_signature,
        ),
        eval_check("PADME logarithmic padding buckets", verify_padme_buckets),
        eval_check("X25519 sealed inbox round-trip", verify_sealed_inbox),
    ];
    CryptoVerificationReport { checks }
}

/// Executes `ecclesia-time verify-crypto` and prints the audit report.
pub(crate) fn run<W: Write>(out: &mut W) -> Result<(), CliError> {
    let report = run_crypto_verification();
    writeln!(out, "Ecclesia Time Planner Cryptographic Self-Verification")?;
    writeln!(out, "-----------------------------------------------------")?;
    for check in &report.checks {
        let badge = match check.status {
            CryptoCheckStatus::Passed => "PASS",
            CryptoCheckStatus::Failed => "FAIL",
        };
        writeln!(out, "[{badge}] {:<38} {}", check.name, check.detail)?;
    }
    writeln!(
        out,
        "Summary: {}/{} checks passed",
        report.passed_count(),
        report.total_count()
    )?;

    if report.all_passed() {
        Ok(())
    } else {
        Err(CliError::CryptoVerificationFailed {
            passed: report.passed_count(),
            total: report.total_count(),
        })
    }
}

fn eval_check(name: &'static str, check_fn: fn() -> Result<String, String>) -> CryptoCheckResult {
    match check_fn() {
        Ok(detail) => CryptoCheckResult {
            name,
            status: CryptoCheckStatus::Passed,
            detail,
        },
        Err(detail) => CryptoCheckResult {
            name,
            status: CryptoCheckStatus::Failed,
            detail,
        },
    }
}

fn derive_kat_keyring(passphrase: Option<&str>) -> Result<VaultKeyring, String> {
    let mnemonic = RecoveryMnemonic::parse(BIP39_KAT_MNEMONIC_24)
        .map_err(|err| format!("KAT mnemonic parse failed: {err}"))?;
    VaultKeyring::from_mnemonic(&mnemonic, passphrase)
        .map_err(|err| format!("keyring derivation failed: {err}"))
}

fn verify_bip39_kat() -> Result<String, String> {
    if VAULT_HKDF_SALT != b"ecclesiatimeplanner-v1" {
        return Err("unexpected VAULT_HKDF_SALT domain separator".to_owned());
    }

    let kr_a = derive_kat_keyring(None)?;
    let kr_b = derive_kat_keyring(None)?;
    if kr_a.vault_id() != kr_b.vault_id() || kr_a.inbox_public_key() != kr_b.inbox_public_key() {
        return Err("non-deterministic BIP-39 / HKDF derivation".to_owned());
    }

    let epoch0 = kr_a
        .derive_epoch_key(0)
        .map_err(|err| format!("epoch 0 derivation failed: {err}"))?;
    let epoch1 = kr_a
        .derive_epoch_key(1)
        .map_err(|err| format!("epoch 1 derivation failed: {err}"))?;

    let keys = [
        *kr_a.vault_id().as_bytes(),
        *kr_a.inbox_public_key().as_bytes(),
        *kr_a.sync_master().as_bytes(),
        *kr_a.local_db().as_bytes(),
        *kr_a.local_seal().as_bytes(),
        *kr_a.remote_path_prf().as_bytes(),
        *kr_a.cred_seal().as_bytes(),
        *kr_a.lan_psk().as_bytes(),
        *kr_a.backup().as_bytes(),
        *epoch0.as_bytes(),
        *epoch1.as_bytes(),
    ];
    let unique: HashSet<[u8; 32]> = keys.into_iter().collect();
    if unique.len() != keys.len() {
        return Err("domain-separated HKDF subkeys collided".to_owned());
    }

    let kr_passphrase = derive_kat_keyring(Some("ecclesia-25th-passphrase"))?;
    if kr_a.vault_id() == kr_passphrase.vault_id() {
        return Err("25th passphrase did not isolate vault identity".to_owned());
    }

    let vault_hex = kr_a.vault_id().to_hex();
    Ok(format!(
        "deterministic 11 subkeys isolated (vault {}..)",
        &vault_hex[..12]
    ))
}

fn verify_xchacha20_aad_tamper() -> Result<String, String> {
    let kr = derive_kat_keyring(None)?;
    let other_kr = derive_kat_keyring(Some("other-vault"))?;
    let key = kr
        .derive_epoch_key(3)
        .map_err(|err| format!("epoch key failed: {err}"))?;
    let nonce = generate_nonce().map_err(|err| format!("nonce failed: {err}"))?;
    let object_id = [0x42_u8; 32];
    let aad = AadContext::v1(kr.vault_id(), ObjectKind::DeltaPack, object_id, 3);
    let plaintext = b"Ecclesia Time Planner AEAD verification probe";

    let ciphertext = seal_xchacha20(&key, &nonce, &aad, plaintext)
        .map_err(|err| format!("seal_xchacha20 failed: {err}"))?;
    let opened = open_xchacha20(&key, &nonce, &aad, &ciphertext)
        .map_err(|err| format!("open_xchacha20 failed: {err}"))?;
    if opened != plaintext {
        return Err("decrypted plaintext mismatch".to_owned());
    }

    // 1-bit ciphertext flip must fail authentication.
    let mut bad_ct = ciphertext.clone();
    bad_ct[0] ^= 0x01;
    if !matches!(
        open_xchacha20(&key, &nonce, &aad, &bad_ct),
        Err(CryptoError::AeadDecryption)
    ) {
        return Err("tampered ciphertext was not rejected".to_owned());
    }

    // 1-bit Poly1305 tag flip must fail authentication.
    let mut bad_tag = ciphertext.clone();
    if let Some(last) = bad_tag.last_mut() {
        *last ^= 0x80;
    }
    if !matches!(
        open_xchacha20(&key, &nonce, &aad, &bad_tag),
        Err(CryptoError::AeadDecryption)
    ) {
        return Err("tampered Poly1305 tag was not rejected".to_owned());
    }

    // Swapped AAD context (kind, epoch, object_id, vault_id) must fail.
    let swapped_aads = [
        AadContext::v1(kr.vault_id(), ObjectKind::Snapshot, object_id, 3),
        AadContext::v1(kr.vault_id(), ObjectKind::DeltaPack, object_id, 4),
        AadContext::v1(kr.vault_id(), ObjectKind::DeltaPack, [0x43_u8; 32], 3),
        AadContext::v1(other_kr.vault_id(), ObjectKind::DeltaPack, object_id, 3),
    ];
    for wrong_aad in &swapped_aads {
        if !matches!(
            open_xchacha20(&key, &nonce, wrong_aad, &ciphertext),
            Err(CryptoError::AeadDecryption)
        ) {
            return Err("swapped CBOR AAD was not rejected".to_owned());
        }
    }

    Ok("round-trip OK; ciphertext, tag & 4 AAD swap tampers rejected".to_owned())
}

fn verify_ed25519_signature() -> Result<String, String> {
    let kr = derive_kat_keyring(None)?;
    let msg = b"ecclesia-merkle-head-v1";
    let sig = kr.identity().sign(msg);
    kr.vault_id()
        .verify_signature(msg, &sig)
        .map_err(|err| format!("valid Ed25519 signature rejected: {err}"))?;

    let mut bad_sig = sig;
    bad_sig[0] ^= 0x01;
    if !matches!(
        kr.vault_id().verify_signature(msg, &bad_sig),
        Err(CryptoError::InvalidSignature)
    ) {
        return Err("tampered Ed25519 signature was accepted".to_owned());
    }

    let object_id = kr.blind_id("verify-crypto-head");
    let env = EcspEnvelope::seal_signed(&kr, ObjectKind::Head, object_id, 1, msg)
        .map_err(|err| format!("EcspEnvelope::seal_signed failed: {err}"))?;
    let wire = env
        .encode()
        .map_err(|err| format!("EcspEnvelope::encode failed: {err}"))?;
    if &wire[..4] != ECSP_MAGIC {
        return Err("encoded envelope missing ECSP magic header".to_owned());
    }
    let decoded =
        EcspEnvelope::decode(&wire).map_err(|err| format!("EcspEnvelope::decode failed: {err}"))?;
    let opened = decoded
        .open_verified_as(&kr, ObjectKind::Head, object_id)
        .map_err(|err| format!("open_verified_as failed: {err}"))?;
    if opened != msg {
        return Err("envelope payload mismatch".to_owned());
    }

    let mut tampered_wire = wire;
    if let Some(last) = tampered_wire.last_mut() {
        *last ^= 0x01;
    }
    let decoded_bad = EcspEnvelope::decode(&tampered_wire)
        .map_err(|err| format!("decode tampered wire failed: {err}"))?;
    if !matches!(
        decoded_bad.open_verified(&kr, object_id),
        Err(CryptoError::InvalidSignature)
    ) {
        return Err("tampered signed ECSP envelope was accepted".to_owned());
    }

    Ok("Ed25519 strict verify & signed ECSP Head tamper rejected".to_owned())
}

fn verify_padme_buckets() -> Result<String, String> {
    let expected_buckets = [
        (0_usize, PADME_MIN_LEN),
        (4_096, 4_096),
        (4_097, 4_352),
        (8_192, 8_192),
        (8_193, 8_704),
        (65_537, 67_584),
    ];
    for (input_len, want) in expected_buckets {
        let got = padme_bucket_len(input_len);
        if got != want {
            return Err(format!(
                "padme_bucket_len({input_len}) = {got}, expected {want}"
            ));
        }
    }

    let probe = vec![0xA5_u8; 5_000];
    let padded = pad_padme(&probe).map_err(|err| format!("pad_padme failed: {err}"))?;
    if padded.len() < PADME_MIN_LEN || !padded.len().is_multiple_of(256) {
        return Err(format!("invalid PADME padded length {}", padded.len()));
    }
    let unpadded = unpad_padme(&padded).map_err(|err| format!("unpad_padme failed: {err}"))?;
    if unpadded != probe.as_slice() {
        return Err("PADME unpadded payload mismatch".to_owned());
    }

    let mut tampered_tail = padded;
    if let Some(last) = tampered_tail.last_mut() {
        *last = 0x01;
    }
    if !matches!(
        unpad_padme(&tampered_tail),
        Err(CryptoError::InvalidPadding(_))
    ) {
        return Err("non-zero PADME padding tail was accepted".to_owned());
    }

    Ok("4 KiB floor, logarithmic buckets & non-zero tail check OK".to_owned())
}

fn verify_sealed_inbox() -> Result<String, String> {
    let kr = derive_kat_keyring(None)?;
    let other_kr = derive_kat_keyring(Some("wrong-recipient"))?;
    let object_id = [0x7A_u8; 32];
    let payload = b"Sealed quick-add task payload while vault is locked";

    let sealed_a = seal_to_inbox(&kr.inbox_public_key(), kr.vault_id(), object_id, payload)
        .map_err(|err| format!("seal_to_inbox failed: {err}"))?;
    let sealed_b = seal_to_inbox(&kr.inbox_public_key(), kr.vault_id(), object_id, payload)
        .map_err(|err| format!("second seal_to_inbox failed: {err}"))?;
    if sealed_a == sealed_b {
        return Err("sealed inbox did not randomize ephemeral X25519 keys".to_owned());
    }

    let opened = open_from_inbox(&kr, object_id, &sealed_a)
        .map_err(|err| format!("open_from_inbox failed: {err}"))?;
    if opened != payload {
        return Err("sealed inbox decrypted payload mismatch".to_owned());
    }

    if !matches!(
        open_from_inbox(&other_kr, object_id, &sealed_a),
        Err(CryptoError::AeadDecryption)
    ) {
        return Err("wrong recipient decrypted sealed inbox payload".to_owned());
    }

    let mut wrong_object_id = object_id;
    wrong_object_id[0] ^= 0x01;
    if !matches!(
        open_from_inbox(&kr, wrong_object_id, &sealed_a),
        Err(CryptoError::AeadDecryption)
    ) {
        return Err("swapped object_id decrypted sealed inbox payload".to_owned());
    }

    let zero_key = InboxPublicKey::from_bytes([0_u8; 32]);
    if !matches!(
        seal_to_inbox(&zero_key, kr.vault_id(), object_id, payload),
        Err(CryptoError::InvalidPublicKey)
    ) {
        return Err("all-zero non-contributory X25519 key was accepted".to_owned());
    }

    Ok("ephemeral X25519 round-trip, isolation & low-order reject OK".to_owned())
}
