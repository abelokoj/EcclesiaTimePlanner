# Security Guarantees (`SECURITY.md`)

Ecclesia Time Planner is designed from day one as a **private, local-first, zero-knowledge** planner. Personal schedules, sleep/wake alarms, daily routines, habits, and locations are deeply sensitive behavioral data; they belong exclusively to you.

## What We Guarantee

1. **Zero Mandatory Account & Zero Telemetry:** The application works 100% offline forever. No analytics SDKs, crash-reporting beacons, ad trackers, or background phone-home requests exist in the binary.
2. **Strict Offline Mode:** When no sync backend or calendar subscription is configured, the networking stack is never initialized.
3. **Self-Custody Cryptographic Identity (BIP-39 + HKDF-SHA256):**
   - Keys derive locally from a 12- or 24-word BIP-39 recovery phrase generated using OS CSPRNG (`getrandom`), with optional 25th passphrase for cryptographic plausible deniability.
   - Domain separation (`salt = "ecclesiatimeplanner-v1"`) ensures keys for identity, sync, local SQLCipher DB, local cache seals, sealed quick-capture inbox, blinded remote paths, credentials, LAN P2P, and backups are cryptographically independent.
4. **Full At-Rest Encryption:** All tasks, schedules, alarms, focus reflections, habits, geofences, and FTS5 search indexes run in memory inside bundled SQLite3 (`PRAGMA secure_delete = ON`) and are atomically sealed at rest into `planner.db.ecdb` with **XChaCha20-Poly1305 + versioned CBOR AAD** (`K_db`, Zstd-compressed) plus AEAD-sealed local CAS attachment blobs (`K_local`). Zero plaintext strings, SQLite headers, WAL, or SHM files ever touch disk (verified by automated CI raw-disk forensics canary scans).
5. **End-to-End Encrypted BYOS Sync (ECSP v1):**
   - Every sync payload is compressed, PADMÉ-padded, and encrypted with **XChaCha20-Poly1305** bound to mandatory versioned CBOR Associated Data (AAD) before leaving your device.
   - Device head manifests and deletion tombstones are signed with **Ed25519** and hash-chained to detect server rollback, equivocation, or ciphertext-swapping attacks.
   - **Public GitHub / GitLab Hardening:** Automatically enforces HMAC-blinded paths, PADMÉ size padding, synthetic commit authors, quantized commit timestamps, optional sync-time jitter (to prevent sleep-schedule inference), and periodic orphan history squashing.
6. **Notification Lock-Screen Privacy:** Configurable 3-tier redaction prevents sensitive task or alarm titles from leaking onto OS lock screens or system notification databases when locked.
7. **Deterministic Memory Zeroization:** Written in Pure Rust (no JavaScript VM); secret keys use `secrecy` + `zeroize` and are explicitly wiped on lock.

## Honest Security Limits

- **Compromised Endpoint OS:** No local app can defend against malware or root/admin keyloggers already running on an unlocked device.
- **OS Notification Text When Redaction Is Off:** If you opt into "Full" notifications, the OS notification daemon stores the notification string outside SQLCipher. Enable "Redacted When Locked" or "Always Private" for sensitive schedules.
- **Self-Custody Responsibility:** Because there is no central server or recovery backdoor, losing both your devices and your BIP-39 recovery phrase makes encrypted remote vaults permanently unrecoverable.
