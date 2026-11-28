# Threat Model (`THREAT_MODEL.md`)

This document defines the trust boundaries, adversary models, defenses, and known residuals for **Ecclesia Time Planner**.

## 1. Trust Boundaries

| Boundary | Trusted? | Notes |
|---|---|---|
| Local CPU, RAM & OS Kernel (while unlocked) | Trusted | Secrets live in Rust `ZeroizeOnDrop` memory only while vault is unlocked |
| Local Disk (`<AppData>/EcclesiaTimePlanner/`) | Untrusted | Encrypted via SQLCipher 4 + XChaCha20-Poly1305 CAS blobs; `vault.header.json` holds public KDF/wrap metadata only |
| Sync Backends (OneDrive, Google Drive, Private/Public GitHub, Private/Public GitLab, WebDAV, S3) | **Hostile / Untrusted** | Assumed capable of reading every byte, tampering with files, swapping ciphertexts, replaying old states, or forging deletes |
| Public Git Observers (for Public GitHub/GitLab sync) | **Hostile Passive Adversary** | Assumed to inspect commit timestamps, commit sizes, paths, and author metadata to infer timezone, sleep hours, or activity cadence |
| OS Notification / Lock-Screen / Widget Surfaces | Semi-Trusted | Controlled via 3-tier Notification Privacy Mode (Full / Redacted When Locked / Always Private) |
| Locked Quick-Add / CLI Capture | Write-Only Untrusted | Holds only the public X25519 Inbox key; can seal new tasks, cannot read vault contents |

## 2. Adversary Scenarios & Defenses

| Threat | Mitigation |
|---|---|
| **Ciphertext Swapping / Splicing Across Objects** | Mandatory versioned CBOR AAD (`[version, vault_id, kind, object_id, key_epoch]`) on every XChaCha20-Poly1305 encryption |
| **Silent Rollback / Stale State Replay by Malicious Remote** | Ed25519-signed, hash-chained `DeviceHead` manifests (`head_seq`, `prev_head_hash`, `merkle_root`); devices persist monotonic peer watermarks and alert on rollback |
| **Forged Deletion Attacks** | Permanent deletes require Ed25519-signed tombstones; unsigned deletes are quarantined and never delete local state |
| **Traffic / Size / Sleep-Schedule Fingerprinting on Public Git** | Blinded HMAC paths (`packs/<2>/<62>.pack`), PADMÉ padding (min 4 KiB + logarithmic buckets), synthetic commit identity (`sync <sync@ecclesia.invalid>`), quantized commit timestamps, optional randomized sync-window jitter, and orphan history squashing |
| **Offline Brute-Force of Local Lock Passcode** | Argon2id (`m = 65536 KiB`, `t = 3`, `p = 4`) + hardware-bound OS keystores (Secure Enclave, StrongBox/TEE, TPM 2.0/WinHello, Secret Service/TPM2) |
| **Stolen Device Forensic Disk Dump** | Full SQLCipher 4 encryption (including FTS5 index, geofence coordinates, reflections, and alarm labels) verified by automated CI disk-canary scans |
| **OAuth Deep-Link / Custom Scheme Hijacking** | Strict PKCE `code_verifier` + cryptographic `state` validation bound to active in-app session; never accept recovery phrases or destructive actions via URL schemes |

## 3. Known Residuals & Transparent Disclosures

1. **Public Git Real-Time Push Observation:** Even with quantized commit timestamps inside Git objects, an active adversary polling a public Git repository every minute can observe *when* a push arrived. Users who require protection against active real-time polling should either enable **Scheduled Batch Jitter** (e.g., syncing public Git only in batched windows) or use a **Private** repository / OneDrive / Google Drive / LAN P2P.
2. **Wayland Screen-Capture Policy (Linux):** Unlike Windows (`WDA_EXCLUDEFROMCAPTURE`), macOS (`NSWindow.sharingType = .none`), and Android (`FLAG_SECURE`), Wayland compositors do not universally enforce app-requested capture exclusion; Linux privacy screen applies an immediate focus-loss curtain overlay instead.
3. **4-Digit Casual PIN:** If a user opts for a short numeric PIN instead of a passphrase or hardware biometric, the UI explicitly discloses that a 4-digit PIN is a casual screen gate, not offline brute-force encryption.
