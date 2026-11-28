#![no_main]

use std::sync::OnceLock;

use ecclesia_crypto::{EcspEnvelope, VaultKeyring, open_from_inbox, unpad_padme};
use ecclesia_sync::RemotePath;
use libfuzzer_sys::fuzz_target;

/// Fixed 32-byte object identifier bound into AEAD AAD during fuzzing.
const FUZZ_OBJECT_ID: [u8; 32] = [0xA5; 32];

fn fuzz_keyring() -> Option<&'static VaultKeyring> {
    static KEYRING: OnceLock<Option<VaultKeyring>> = OnceLock::new();
    KEYRING
        .get_or_init(|| VaultKeyring::from_seed(&[0x42; 64]).ok())
        .as_ref()
}

fuzz_target!(|data: &[u8]| {
    // 1. Untrusted ECSP v1 wire envelope framing, signature check, AEAD open, PADME unpad, and bounded Zstd decompression.
    if let Ok(envelope) = EcspEnvelope::decode(data) {
        let _ = envelope.header_bytes();
        let _ = envelope.signing_digest();
        let _ = envelope.encode();
        if let Some(keyring) = fuzz_keyring() {
            let _ = envelope.open_verified(keyring, FUZZ_OBJECT_ID);
        }
    }

    // 2. Standalone PADME unpadding on raw bytes.
    let _ = unpad_padme(data);

    // 3. Untrusted X25519 sealed inbox payload decoding and authentication.
    if let Some(keyring) = fuzz_keyring() {
        let _ = open_from_inbox(keyring, FUZZ_OBJECT_ID, data);
    }

    // 4. Untrusted remote path validation against the blinded ECSP v1 schema.
    if let Ok(path_str) = std::str::from_utf8(data) {
        let _ = RemotePath::parse(path_str);
    }
});
