//! Deterministic Known-Answer Tests (KATs) and negative tamper tests for `ecclesia-crypto`.

use std::collections::HashSet;

use ecclesia_crypto::{
    AadContext, Argon2Profile, CryptoError, ECSP_HEADER_LEN, ECSP_MAGIC, ECSP_PROTOCOL_VERSION,
    ED25519_SIGNATURE_LEN, EcspEnvelope, ObjectKind, PADME_MIN_LEN, RecoveryMnemonic, SymmetricKey,
    VAULT_HKDF_SALT, VaultId, VaultKeyring, WordCount, decode_pairing_qr, decrypt_framed,
    encode_pairing_qr, encrypt_framed, generate_nonce, open_from_inbox, open_xchacha20, pad_padme,
    padme_bucket_len, seal_to_inbox, seal_xchacha20, unpad_padme, unwrap_secret_with_passcode,
    validate_pairing_qr, wrap_secret_with_passcode,
};

/// Standard BIP-39 24-word test vector (all-zero 256-bit entropy).
const KAT_MNEMONIC_24: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon art";

fn kat_keyring(passphrase: Option<&str>) -> VaultKeyring {
    let mnemonic = RecoveryMnemonic::parse(KAT_MNEMONIC_24).expect("valid 24-word KAT mnemonic");
    VaultKeyring::from_mnemonic(&mnemonic, passphrase).expect("derive KAT keyring")
}

#[test]
fn exported_constants_match_protocol_spec() {
    assert_eq!(VAULT_HKDF_SALT, b"ecclesiatimeplanner-v1");
    assert_eq!(ECSP_MAGIC, b"ECSP");
    assert_eq!(ECSP_PROTOCOL_VERSION, 1);
    assert_eq!(ECSP_HEADER_LEN, 35);
    assert_eq!(PADME_MIN_LEN, 4096);
}

#[test]
fn generate_and_parse_12_and_24_word_mnemonics() {
    let m12 = RecoveryMnemonic::generate(WordCount::Words12).expect("generate 12-word mnemonic");
    assert_eq!(m12.word_count(), WordCount::Words12);
    assert_eq!(m12.phrase().split_whitespace().count(), 12);
    let parsed12 = RecoveryMnemonic::parse(m12.phrase()).expect("parse generated 12-word");
    assert_eq!(parsed12.word_count(), WordCount::Words12);

    let m24 = RecoveryMnemonic::generate(WordCount::Words24).expect("generate 24-word mnemonic");
    assert_eq!(m24.word_count(), WordCount::Words24);
    assert_eq!(m24.phrase().split_whitespace().count(), 24);
    let parsed24 = RecoveryMnemonic::parse(m24.phrase()).expect("parse generated 24-word");
    assert_eq!(parsed24.word_count(), WordCount::Words24);

    // Invalid checksum or word count must fail cleanly.
    assert!(matches!(
        RecoveryMnemonic::parse(
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon"
        ),
        Err(CryptoError::InvalidMnemonic(_))
    ));
    assert!(matches!(
        RecoveryMnemonic::parse("notaword notaword notaword"),
        Err(CryptoError::InvalidMnemonic(_))
    ));
}

#[test]
fn debug_formatting_redacts_all_secret_key_types() {
    let mnemonic = RecoveryMnemonic::parse(KAT_MNEMONIC_24).expect("parse KAT mnemonic");
    let keyring = VaultKeyring::from_mnemonic(&mnemonic, None).expect("derive keyring");

    let mnemonic_dbg = format!("{mnemonic:?}");
    assert!(mnemonic_dbg.contains("<redacted>"));
    assert!(!mnemonic_dbg.contains("abandon"));

    let keyring_dbg = format!("{keyring:?}");
    assert!(keyring_dbg.contains("<redacted>"));
    assert!(!keyring_dbg.contains(&hex::encode(keyring.local_db().as_bytes())));
    assert!(!keyring_dbg.contains(&hex::encode(keyring.sync_master().as_bytes())));

    let sym_dbg = format!("{:?}", keyring.local_db());
    assert!(sym_dbg.contains("<redacted>"));

    let id_dbg = format!("{:?}", keyring.identity());
    assert!(id_dbg.contains("<redacted>"));

    let inbox_dbg = format!("{:?}", keyring.capture_inbox());
    assert!(inbox_dbg.contains("<redacted>"));
}

#[test]
fn kat_deterministic_key_derivation_and_domain_separation() {
    let kr_a = kat_keyring(None);
    let kr_b = kat_keyring(None);

    // Deterministic across independent derivations.
    assert_eq!(kr_a.vault_id(), kr_b.vault_id());
    assert_eq!(kr_a.inbox_public_key(), kr_b.inbox_public_key());
    assert_eq!(kr_a.sync_master().as_bytes(), kr_b.sync_master().as_bytes());
    assert_eq!(kr_a.local_db().as_bytes(), kr_b.local_db().as_bytes());
    assert_eq!(kr_a.local_seal().as_bytes(), kr_b.local_seal().as_bytes());
    assert_eq!(
        kr_a.remote_path_prf().as_bytes(),
        kr_b.remote_path_prf().as_bytes()
    );
    assert_eq!(kr_a.cred_seal().as_bytes(), kr_b.cred_seal().as_bytes());
    assert_eq!(kr_a.lan_psk().as_bytes(), kr_b.lan_psk().as_bytes());
    assert_eq!(kr_a.backup().as_bytes(), kr_b.backup().as_bytes());

    // All derived 32-byte key outputs must be pairwise distinct.
    let epoch0 = kr_a.derive_epoch_key(0).expect("epoch 0");
    let epoch1 = kr_a.derive_epoch_key(1).expect("epoch 1");
    let epoch0_again = kr_b.derive_epoch_key(0).expect("epoch 0 deterministic");
    assert_eq!(epoch0.as_bytes(), epoch0_again.as_bytes());
    assert_ne!(epoch0.as_bytes(), epoch1.as_bytes());

    let mut distinct = HashSet::new();
    for key in [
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
    ] {
        assert!(
            distinct.insert(key),
            "derived keys must be cryptographically disjoint"
        );
    }

    // Blinded IDs and keyed BLAKE3 chunk IDs are deterministic and label/content sensitive.
    let blind_a = kr_a.blind_hex("device-desktop-01");
    let blind_b = kr_b.blind_hex("device-desktop-01");
    assert_eq!(blind_a.len(), 64);
    assert_eq!(blind_a, blind_b);
    assert_ne!(
        kr_a.blind_id("device-desktop-01"),
        kr_a.blind_id("device-phone-02")
    );

    let chunk_a = kr_a.keyed_chunk_id(b"attachment-bytes");
    let chunk_b = kr_b.keyed_chunk_id(b"attachment-bytes");
    assert_eq!(chunk_a, chunk_b);
    assert_ne!(chunk_a, *blake3::hash(b"attachment-bytes").as_bytes());

    // VaultId hex round-trip.
    let parsed_id = VaultId::from_hex(&kr_a.vault_id().to_hex()).expect("parse VaultId hex");
    assert_eq!(parsed_id, kr_a.vault_id());

    // All 11 ObjectKind discriminants round-trip cleanly; unknown values fail.
    for code in 1u8..=11u8 {
        let kind = ObjectKind::try_from(code).expect("valid ObjectKind");
        assert_eq!(kind.as_u8(), code);
        assert_eq!(
            kind.requires_signature(),
            matches!(
                kind,
                ObjectKind::Head | ObjectKind::ClockFastLane | ObjectKind::Tombstone
            )
        );
    }
    assert!(matches!(
        ObjectKind::try_from(0),
        Err(CryptoError::InvalidEnvelope(_))
    ));
    assert!(matches!(
        ObjectKind::try_from(12),
        Err(CryptoError::InvalidEnvelope(_))
    ));
}

#[test]
fn kat_25th_passphrase_yields_disjoint_vault_and_keys() {
    let kr_plain = kat_keyring(None);
    let kr_empty = kat_keyring(Some(""));
    let kr_duress = kat_keyring(Some("hidden-decoy-passphrase-25"));

    // Empty passphrase matches None per BIP-39.
    assert_eq!(kr_plain.vault_id(), kr_empty.vault_id());

    // Distinct 25th word yields completely disjoint vault identity, keys, blinded paths, and chunks.
    assert_ne!(kr_plain.vault_id(), kr_duress.vault_id());
    assert_ne!(kr_plain.inbox_public_key(), kr_duress.inbox_public_key());
    assert_ne!(
        kr_plain.sync_master().as_bytes(),
        kr_duress.sync_master().as_bytes()
    );
    assert_ne!(
        kr_plain.local_db().as_bytes(),
        kr_duress.local_db().as_bytes()
    );
    assert_ne!(
        kr_plain.local_seal().as_bytes(),
        kr_duress.local_seal().as_bytes()
    );
    assert_ne!(
        kr_plain.remote_path_prf().as_bytes(),
        kr_duress.remote_path_prf().as_bytes()
    );
    assert_ne!(
        kr_plain.cred_seal().as_bytes(),
        kr_duress.cred_seal().as_bytes()
    );
    assert_ne!(
        kr_plain.lan_psk().as_bytes(),
        kr_duress.lan_psk().as_bytes()
    );
    assert_ne!(kr_plain.backup().as_bytes(), kr_duress.backup().as_bytes());
    assert_ne!(
        kr_plain.blind_id("device-01"),
        kr_duress.blind_id("device-01")
    );
    assert_ne!(
        kr_plain.keyed_chunk_id(b"same-file"),
        kr_duress.keyed_chunk_id(b"same-file")
    );
}

#[test]
fn kat_padme_bucket_bounds_and_roundtrip() {
    // 4 KiB minimum floor.
    assert_eq!(padme_bucket_len(0), 4096);
    assert_eq!(padme_bucket_len(1), 4096);
    assert_eq!(padme_bucket_len(4096), 4096);

    // Exact PADME logarithmic buckets above the 4 KiB floor.
    assert_eq!(padme_bucket_len(4097), 4352);
    assert_eq!(padme_bucket_len(4352), 4352);
    assert_eq!(padme_bucket_len(4353), 4608);
    assert_eq!(padme_bucket_len(8192), 8192);
    assert_eq!(padme_bucket_len(8193), 8704);
    assert_eq!(padme_bucket_len(65_536), 65_536);
    assert_eq!(padme_bucket_len(65_537), 67_584);

    // Overhead above 4 KiB stays strictly <= 12% and buckets are always multiples of 256.
    for size in [
        0usize, 1, 17, 4092, 4093, 8188, 8189, 16_384, 50_000, 123_456,
    ] {
        let payload = vec![0xA5u8; size];
        let padded = pad_padme(&payload).expect("pad_padme");
        assert!(padded.len() >= PADME_MIN_LEN);
        assert_eq!(padded.len() % 256, 0);
        if size + 4 >= PADME_MIN_LEN {
            let overhead = (padded.len() - (size + 4)) as f64 / (size + 4) as f64;
            assert!(
                overhead <= 0.12,
                "PADME overhead {overhead:.4} exceeded 12% for size {size}"
            );
        }
        let unpadded = unpad_padme(&padded).expect("unpad_padme");
        assert_eq!(unpadded, payload.as_slice());
    }

    // Tampered padding tail byte must be rejected.
    let mut bad_tail = pad_padme(b"hello").expect("pad_padme");
    let last = bad_tail.len() - 1;
    bad_tail[last] = 0x01;
    assert!(matches!(
        unpad_padme(&bad_tail),
        Err(CryptoError::InvalidPadding(_))
    ));

    // Non-canonical padded length must be rejected.
    let mut non_canonical = pad_padme(b"hello").expect("pad_padme");
    non_canonical.push(0);
    assert!(matches!(
        unpad_padme(&non_canonical),
        Err(CryptoError::InvalidPadding(_))
    ));
}

#[test]
fn aead_roundtrip_and_aad_swap_tamper_tests() {
    let kr = kat_keyring(None);
    let other_kr = kat_keyring(Some("other-vault"));
    let key = kr.derive_epoch_key(7).expect("epoch key");
    let nonce = generate_nonce().expect("nonce");
    let object_id = [0x42u8; 32];
    let aad = AadContext::v1(kr.vault_id(), ObjectKind::DeltaPack, object_id, 7);
    let plaintext = b"Morning review: take medication at 07:30";

    // Deterministic CBOR AAD encoding.
    assert_eq!(
        aad.to_cbor_bytes().expect("cbor 1"),
        aad.to_cbor_bytes().expect("cbor 2")
    );

    let ct = seal_xchacha20(&key, &nonce, &aad, plaintext).expect("seal_xchacha20");
    let opened = open_xchacha20(&key, &nonce, &aad, &ct).expect("open_xchacha20");
    assert_eq!(opened, plaintext);

    // 1-bit flip in nonce.
    let mut bad_nonce = nonce;
    bad_nonce[0] ^= 0x01;
    assert!(matches!(
        open_xchacha20(&key, &bad_nonce, &aad, &ct),
        Err(CryptoError::AeadDecryption)
    ));

    // 1-bit flip in ciphertext body.
    let mut bad_ct = ct.clone();
    bad_ct[0] ^= 0x80;
    assert!(matches!(
        open_xchacha20(&key, &nonce, &aad, &bad_ct),
        Err(CryptoError::AeadDecryption)
    ));

    // 1-bit flip in Poly1305 tag.
    let mut bad_tag = ct.clone();
    let tag_idx = bad_tag.len() - 1;
    bad_tag[tag_idx] ^= 0x01;
    assert!(matches!(
        open_xchacha20(&key, &nonce, &aad, &bad_tag),
        Err(CryptoError::AeadDecryption)
    ));

    // Swap object_id in AAD.
    let mut swapped_obj = object_id;
    swapped_obj[31] ^= 0x01;
    let aad_swapped_obj = AadContext::v1(kr.vault_id(), ObjectKind::DeltaPack, swapped_obj, 7);
    assert!(matches!(
        open_xchacha20(&key, &nonce, &aad_swapped_obj, &ct),
        Err(CryptoError::AeadDecryption)
    ));

    // Swap ObjectKind in AAD.
    let aad_swapped_kind = AadContext::v1(kr.vault_id(), ObjectKind::Snapshot, object_id, 7);
    assert!(matches!(
        open_xchacha20(&key, &nonce, &aad_swapped_kind, &ct),
        Err(CryptoError::AeadDecryption)
    ));

    // Swap key_epoch in AAD.
    let aad_swapped_epoch = AadContext::v1(kr.vault_id(), ObjectKind::DeltaPack, object_id, 8);
    assert!(matches!(
        open_xchacha20(&key, &nonce, &aad_swapped_epoch, &ct),
        Err(CryptoError::AeadDecryption)
    ));

    // Swap vault_id in AAD.
    let aad_swapped_vault =
        AadContext::v1(other_kr.vault_id(), ObjectKind::DeltaPack, object_id, 7);
    assert!(matches!(
        open_xchacha20(&key, &nonce, &aad_swapped_vault, &ct),
        Err(CryptoError::AeadDecryption)
    ));

    // Framed convenience helpers round-trip and reject wrong key.
    let framed = encrypt_framed(&key, &aad, plaintext).expect("encrypt_framed");
    let unframed = decrypt_framed(&key, &aad, &framed).expect("decrypt_framed");
    assert_eq!(unframed, plaintext);

    let wrong_key = SymmetricKey::random().expect("random key");
    assert!(matches!(
        decrypt_framed(&wrong_key, &aad, &framed),
        Err(CryptoError::AeadDecryption)
    ));
}

#[test]
fn ecsp_envelope_roundtrip_and_tamper_tests() {
    let kr = kat_keyring(None);
    let other_kr = kat_keyring(Some("attacker-vault"));
    let object_id = kr.blind_id("head-desktop-01");
    let payload = b"{\"head_seq\":42,\"merkle_root\":\"deadbeef\"}";

    // Mandatory signed kinds must fail seal_unsigned.
    for mandatory_kind in [
        ObjectKind::Head,
        ObjectKind::ClockFastLane,
        ObjectKind::Tombstone,
    ] {
        assert!(matches!(
            EcspEnvelope::seal_unsigned(&kr, mandatory_kind, object_id, 1, payload),
            Err(CryptoError::SignatureRequired(_))
        ));

        let env =
            EcspEnvelope::seal_signed(&kr, mandatory_kind, object_id, 1, payload).expect("seal");
        assert!(env.signature().is_some());
        let wire = env.encode().expect("encode");
        assert_eq!(&wire[..4], ECSP_MAGIC);

        let decoded = EcspEnvelope::decode(&wire).expect("decode");
        assert_eq!(decoded, env);
        let opened = decoded
            .open_verified_as(&kr, mandatory_kind, object_id)
            .expect("open_verified_as");
        assert_eq!(opened, payload);
    }

    // Optional unsigned and optionally signed DeltaPack both round-trip cleanly.
    let pack_id = kr.blind_id("pack-001");
    let unsigned_pack =
        EcspEnvelope::seal_unsigned(&kr, ObjectKind::DeltaPack, pack_id, 3, payload)
            .expect("seal_unsigned");
    assert!(unsigned_pack.signature().is_none());
    let unsigned_wire = unsigned_pack.encode().expect("encode unsigned");
    let decoded_unsigned = EcspEnvelope::decode(&unsigned_wire).expect("decode unsigned");
    assert!(decoded_unsigned.signature().is_none());
    assert_eq!(
        decoded_unsigned
            .open_verified(&kr, pack_id)
            .expect("open unsigned"),
        payload
    );

    let signed_pack = EcspEnvelope::seal_signed(&kr, ObjectKind::DeltaPack, pack_id, 3, payload)
        .expect("seal_signed pack");
    assert!(signed_pack.signature().is_some());
    let signed_wire = signed_pack.encode().expect("encode signed pack");
    let decoded_signed = EcspEnvelope::decode(&signed_wire).expect("decode signed pack");
    assert!(decoded_signed.signature().is_some());
    assert_eq!(
        decoded_signed
            .open_verified(&kr, pack_id)
            .expect("open signed pack"),
        payload
    );

    // Negative tamper tests on a signed Head envelope.
    let head_env =
        EcspEnvelope::seal_signed(&kr, ObjectKind::Head, object_id, 2, payload).expect("seal head");
    let head_wire = head_env.encode().expect("encode head");

    // 1-bit flip in header (key_epoch byte).
    let mut bad_header = head_wire.clone();
    bad_header[10] ^= 0x01;
    let decoded = EcspEnvelope::decode(&bad_header).expect("decode mutated header");
    assert!(matches!(
        decoded.open_verified(&kr, object_id),
        Err(CryptoError::InvalidSignature)
    ));

    // 1-bit flip in nonce (inside header).
    let mut bad_nonce = head_wire.clone();
    bad_nonce[15] ^= 0x01;
    let decoded = EcspEnvelope::decode(&bad_nonce).expect("decode mutated nonce");
    assert!(matches!(
        decoded.open_verified(&kr, object_id),
        Err(CryptoError::InvalidSignature)
    ));

    // 1-bit flip in ciphertext.
    let mut bad_ct = head_wire.clone();
    bad_ct[ECSP_HEADER_LEN + 10] ^= 0x01;
    let decoded = EcspEnvelope::decode(&bad_ct).expect("decode mutated ct");
    assert!(matches!(
        decoded.open_verified(&kr, object_id),
        Err(CryptoError::InvalidSignature)
    ));

    // 1-bit flip in signature trailer.
    let mut bad_sig = head_wire.clone();
    let last = bad_sig.len() - 1;
    bad_sig[last] ^= 0x01;
    let decoded = EcspEnvelope::decode(&bad_sig).expect("decode mutated sig");
    assert!(matches!(
        decoded.open_verified(&kr, object_id),
        Err(CryptoError::InvalidSignature)
    ));

    // 1-bit flip in unsigned DeltaPack ciphertext & tag fails AEAD.
    let mut bad_pack_ct = unsigned_wire.clone();
    bad_pack_ct[ECSP_HEADER_LEN + 5] ^= 0x01;
    let decoded_bad_pack = EcspEnvelope::decode(&bad_pack_ct).expect("decode mutated pack");
    assert!(matches!(
        decoded_bad_pack.open_verified(&kr, pack_id),
        Err(CryptoError::AeadDecryption)
    ));

    let mut bad_pack_tag = unsigned_wire.clone();
    let tag_pos = bad_pack_tag.len() - 1;
    bad_pack_tag[tag_pos] ^= 0x01;
    let decoded_bad_tag = EcspEnvelope::decode(&bad_pack_tag).expect("decode mutated pack tag");
    assert!(matches!(
        decoded_bad_tag.open_verified(&kr, pack_id),
        Err(CryptoError::AeadDecryption)
    ));

    // Swapping object_id, expected kind, or vault fails.
    let mut wrong_obj = object_id;
    wrong_obj[0] ^= 0xFF;
    assert!(matches!(
        head_env.open_verified(&kr, wrong_obj),
        Err(CryptoError::AeadDecryption)
    ));
    assert!(matches!(
        head_env.open_verified_as(&kr, ObjectKind::Tombstone, object_id),
        Err(CryptoError::InvalidEnvelope(_))
    ));
    assert!(matches!(
        head_env.open_verified(&other_kr, object_id),
        Err(CryptoError::InvalidSignature)
    ));

    // Invalid magic bytes fail decode.
    let mut bad_magic = head_wire.clone();
    bad_magic[0] = b'X';
    assert!(matches!(
        EcspEnvelope::decode(&bad_magic),
        Err(CryptoError::InvalidEnvelope(_))
    ));

    // Truncated signed envelope fails decode.
    assert!(matches!(
        EcspEnvelope::decode(&head_wire[..ECSP_HEADER_LEN + ED25519_SIGNATURE_LEN]),
        Err(CryptoError::InvalidEnvelope(_))
    ));
}

#[test]
fn sealed_capture_inbox_roundtrip_and_tamper_tests() {
    let kr = kat_keyring(None);
    let other_kr = kat_keyring(Some("wrong-recipient"));
    let object_id = [0x7Au8; 32];
    let note = b"Buy groceries tomorrow 18:00 @errands";

    let sealed = seal_to_inbox(&kr.inbox_public_key(), kr.vault_id(), object_id, note)
        .expect("seal_to_inbox");
    let opened = open_from_inbox(&kr, object_id, &sealed).expect("open_from_inbox");
    assert_eq!(opened, note);

    // Ephemeral encryption must be randomized (two seals of same plaintext differ).
    let sealed_again = seal_to_inbox(&kr.inbox_public_key(), kr.vault_id(), object_id, note)
        .expect("seal_to_inbox second");
    assert_ne!(sealed, sealed_again);

    // Wrong recipient keyring must fail.
    assert!(matches!(
        open_from_inbox(&other_kr, object_id, &sealed),
        Err(CryptoError::AeadDecryption)
    ));

    // Swapped object_id must fail AAD check.
    let mut wrong_obj = object_id;
    wrong_obj[0] ^= 0x01;
    assert!(matches!(
        open_from_inbox(&kr, wrong_obj, &sealed),
        Err(CryptoError::AeadDecryption)
    ));

    // 1-bit flip in ephemeral public key fails.
    let mut bad_eph = sealed.clone();
    bad_eph[5] ^= 0x01;
    assert!(matches!(
        open_from_inbox(&kr, object_id, &bad_eph),
        Err(CryptoError::AeadDecryption)
    ));

    // 1-bit flip in ciphertext/tag fails.
    let mut bad_tag = sealed.clone();
    let idx = bad_tag.len() - 1;
    bad_tag[idx] ^= 0x01;
    assert!(matches!(
        open_from_inbox(&kr, object_id, &bad_tag),
        Err(CryptoError::AeadDecryption)
    ));

    // Low-order all-zero X25519 public key must be rejected as non-contributory.
    let zero_pub = ecclesia_crypto::InboxPublicKey::from_bytes([0u8; 32]);
    assert!(matches!(
        seal_to_inbox(&zero_pub, kr.vault_id(), object_id, note),
        Err(CryptoError::InvalidPublicKey)
    ));

    // Truncated sealed payload fails with InvalidEnvelope.
    assert!(matches!(
        open_from_inbox(&kr, object_id, &sealed[..10]),
        Err(CryptoError::InvalidEnvelope(_))
    ));
}

#[test]
fn argon2id_passcode_wrap_and_unwrap_tests() {
    let kr = kat_keyring(None);
    let other_kr = kat_keyring(Some("other-vault"));

    assert_eq!(Argon2Profile::Production.params_tuple(), (65_536, 3, 4));
    assert_eq!(Argon2Profile::InteractiveTest.params_tuple(), (1_024, 1, 1));

    let secret = b"64-byte-seed-or-vault-master-secret";
    let wrapped = wrap_secret_with_passcode(
        b"correct-horse-battery-staple",
        secret,
        kr.vault_id(),
        Argon2Profile::InteractiveTest,
    )
    .expect("wrap_secret_with_passcode");

    // CBOR serialization round-trip (as stored in vault header).
    let cbor = wrapped.to_cbor_bytes().expect("to_cbor_bytes");
    let parsed = ecclesia_crypto::WrappedSecret::from_cbor_bytes(&cbor).expect("from_cbor_bytes");
    assert_eq!(parsed, wrapped);

    // Correct passcode unwraps cleanly.
    let unwrapped =
        unwrap_secret_with_passcode(b"correct-horse-battery-staple", &parsed, kr.vault_id())
            .expect("unwrap_secret_with_passcode");
    assert_eq!(unwrapped.as_bytes(), secret);
    assert!(format!("{unwrapped:?}").contains("<redacted>"));

    // Wrong passcode fails AEAD decryption.
    assert!(matches!(
        unwrap_secret_with_passcode(b"wrong-passcode", &parsed, kr.vault_id()),
        Err(CryptoError::AeadDecryption)
    ));

    // Wrong vault_id fails AAD verification.
    assert!(matches!(
        unwrap_secret_with_passcode(
            b"correct-horse-battery-staple",
            &parsed,
            other_kr.vault_id(),
        ),
        Err(CryptoError::AeadDecryption)
    ));

    // Tampering with serialized salt or Argon2 cost params fails unwrap.
    let mut tampered_json: serde_json::Value =
        serde_json::to_value(&wrapped).expect("serialize wrapped to JSON");
    tampered_json["t_cost"] = serde_json::json!(2);
    let tampered: ecclesia_crypto::WrappedSecret =
        serde_json::from_value(tampered_json).expect("deserialize tampered wrapped");
    assert!(matches!(
        unwrap_secret_with_passcode(b"correct-horse-battery-staple", &tampered, kr.vault_id()),
        Err(CryptoError::AeadDecryption)
    ));
}

#[test]
fn no_link_qr_pairing_codec_roundtrip_and_url_rejection() {
    let entropy16 = [0x11u8; 16];
    let code16 = encode_pairing_qr(&entropy16).expect("encode 16B");
    assert!(code16.starts_with("ECQR1-"));
    assert_eq!(code16.len(), 6 + 32);
    validate_pairing_qr(&code16).expect("validate 16B");
    let decoded16 = decode_pairing_qr(&code16).expect("decode 16B");
    assert_eq!(decoded16.as_bytes(), &entropy16);

    let entropy32 = [0xABu8; 32];
    let code32 = encode_pairing_qr(&entropy32).expect("encode 32B");
    assert!(code32.starts_with("ECQR1-"));
    assert_eq!(code32.len(), 6 + 64);
    let decoded32 = decode_pairing_qr(&code32).expect("decode 32B");
    assert_eq!(decoded32.as_bytes(), &entropy32);

    // Reject too-short / too-long entropy on encode.
    assert!(matches!(
        encode_pairing_qr(&[0u8; 8]),
        Err(CryptoError::InvalidPairingCode(_))
    ));
    assert!(matches!(
        encode_pairing_qr(&[0u8; 65]),
        Err(CryptoError::InvalidPairingCode(_))
    ));

    // Reject URLs, schemes, query params, fragments, and invalid hex.
    let invalid_codes = [
        "https://ecclesia.app/pair?code=ECQR1-11111111111111111111111111111111",
        "http://evil.example/ECQR1-11111111111111111111111111111111",
        "ecclesia://pair/ECQR1-11111111111111111111111111111111",
        "ECQR1-https://evil.example",
        "ECQR1-11111111111111111111111111111111?x=1",
        "ECQR1-11111111111111111111111111111111#frag",
        "ECQR1-11111111111111111111111111111111/path",
        "ECQR1-11111111111111111111111111111111 ",
        "ecqr1-11111111111111111111111111111111",
        "ECQR1-zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
        "ECQR1-1111111111111111",
        "ECQR1-",
        "",
    ];
    for bad in invalid_codes {
        assert!(
            matches!(
                validate_pairing_qr(bad),
                Err(CryptoError::InvalidPairingCode(_))
            ),
            "expected InvalidPairingCode for {bad:?}"
        );
        assert!(
            matches!(
                decode_pairing_qr(bad),
                Err(CryptoError::InvalidPairingCode(_))
            ),
            "expected InvalidPairingCode on decode for {bad:?}"
        );
    }
}
