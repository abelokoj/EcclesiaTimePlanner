# Verify It Yourself (`VERIFY.md`)

Independent verification guide for **Ecclesia Time Planner**. Every security claim in [`SECURITY.md`](SECURITY.md) and [`THREAT_MODEL.md`](THREAT_MODEL.md), every temporal determinism claim, every dependency policy, and the core desktop binary size budget (`<= 18 MB`) can be reproduced locally from source with zero network access after crates are fetched.

## Prerequisites

- Rust toolchain pinned in [`rust-toolchain.toml`](rust-toolchain.toml) (`1.100.1+`, Edition 2024, `rustfmt`, `clippy`).
- Optional: [`cargo-deny`](https://embarkstudios.github.io/cargo-deny/) for supply-chain & license auditing, and [`cargo-fuzz`](https://rust-fuzz.github.io/book/cargo-fuzz.html) (nightly + Linux/macOS) for libFuzzer harnesses.
- All verification tests below run **100% offline** with deterministic fixtures (no cloud credentials or remote servers required).

---

## 1. Zero-Knowledge Cryptography Known-Answer Tests (KATs)

Verify BIP-39 12/24-word derivation, optional 25th-passphrase domain separation (`salt = "ecclesiatimeplanner-v1"`), XChaCha20-Poly1305 with mandatory versioned CBOR Associated Data (AAD), Ed25519 signing/verification, PADMÉ logarithmic bucket rounding (`>= 4 KiB`), Argon2id passcode wrapping, `ECQR1-` pairing QR validation, and X25519 write-only sealed inbox decryption.

### Live CLI Cryptographic Self-Audit

```bash
cargo run -p ecclesia-time-cli --bin ecclesia-time -- verify-crypto
```

Expected: all 5 independent checks report `PASS` and the process exits with status `0`:
1. `BIP-39 KAT & HKDF derivation`
2. `XChaCha20-Poly1305 + CBOR AAD tamper`
3. `Ed25519 signature & ECSP envelope`
4. `PADME logarithmic padding buckets`
5. `X25519 sealed inbox round-trip`

### Full Cryptographic KAT & Negative Tamper Suite

```bash
cargo test -p ecclesia-crypto
```

What this proves:
- Deterministic KAT vectors reproduce identical keys and reject cross-app salt reuse.
- Flipping any ciphertext bit, nonce byte, object ID, object kind, vault ID, or key epoch fails AEAD authentication.
- `Debug` formatting on all secret types (`RecoveryMnemonic`, `VaultKeyring`, `SymmetricKey`, `IdentityKeypair`, `InboxKeypair`) prints `<redacted>` and never exposes raw key bytes.

---

## 2. Raw-Disk Zero-Plaintext Forensics

Verify that zero plaintext task titles, notes, geofence coordinates, reflections, SQLite3 file headers (`SQLite format 3`), or `.wal`/`.shm` sidecar files ever touch disk.

```bash
cargo test -p ecclesia-storage --test forensics_and_storage
```

What this proves:
- Writes explicit forensic canaries (`CANARY_MED_9941`, `CANARY_GPS_40.7128`, `CANARY_PRIVATE_SERMON_772`, `CANARY_PASSCODE_SECRET_551`) into SQLite + FTS5 (`planner.db.ecdb`), sharded Loro CRDT files, encrypted CAS attachment blobs, X25519 sealed inbox files, `vault.header.json`, and an `.ectimebak` backup archive.
- Closes the vault and recursively inspects **every byte of every file** under the vault directory and backup archive.
- Fails if any canary byte sequence, unencrypted SQLite magic header, or unencrypted WAL/SHM file exists on disk.
- Reopens the vault from disk and asserts encrypted FTS5 search latency remains fast (`< 10 ms`).

---

## 3. 5-Device Adversarial Sync & Public GitHub Metadata Hardening

Verify multi-device ECSP v1 convergence and active-adversary resistance without trusting any remote storage provider.

```bash
cargo test -p ecclesia-sync --test sync_sim
```

What this proves:
- **Multi-backend convergence:** 5 simulated devices editing concurrently offline/online across simultaneous `OneDrive` and `GitHubPublic` backends converge to identical state.
- **Fast-Lane & LAN P2P:** Live Pomodoro `RunningAnchor` transitions and `OccurrenceAck` alarm dismissals converge over `fast/<hmac>.clock` and encrypted UDP loopback (`< 100 ms`).
- **Ciphertext splicing/swapping:** Swapping ciphertexts between paths or objects is rejected by mandatory versioned CBOR AAD.
- **Rollback & equivocation defense:** Replaying stale heads or serving conflicting heads for the same `head_seq` is detected by `PeerWatermarkStore` over Ed25519-signed, hash-chained `DeviceHead` manifests.
- **Forged deletion defense:** Unsigned or invalid deletion tombstones are quarantined and never delete local user state.
- **Public GitHub / GitLab Hardening audit:** Asserts zero plaintext bytes on remote storage, strictly blinded paths (`packs/<2>/<62>.pack`, `heads/<64>.head`, `fast/<64>.clock`), `>= 4 KiB` PADMÉ-padded payloads, synthetic commit metadata (`sync <sync@ecclesia.invalid>`), quantized commit timestamps, and zero plaintext in the Network & Crypto Inspector log.

---

## 4. DST, Leap-Year, Solar & Recurrence Determinism

Verify strict separation of `AbsoluteInstant`, `FloatingLocal`, and `ZonedDateTime`, offline IANA timezone transitions, RFC 5545 recurrence expansion, NOAA solar calculations, and natural-language parser safety.

```bash
cargo test -p ecclesia-temporal
```

What this proves:
- **DST transitions:** Spring-forward gaps (`GapShifted` to exact transition instant) and fall-back folds (`FoldFirst` deterministic disambiguation) across bundled offline IANA zones (`America/New_York`, `Europe/London`, etc.).
- **Leap years & civil dates:** Proleptic Gregorian leap-year validation (`2024-02-29` valid, `2026-02-29` rejected) and end-of-month clamping.
- **Recurrence rules:** RFC 5545 `RRULE` parsing/round-tripping, `every!` after-completion shifts, weekly/monthly quotas, and sparse virtual occurrence expansion.
- **Offline solar ephemeris:** NOAA sunrise, sunset, solar noon, civil dawn, and civil dusk accuracy with zero network calls.
- **NLP & property tests (`proptest`):** Arbitrary UTF-8 inputs never panic and always return sorted, non-overlapping highlight spans on valid UTF-8 character boundaries.

---

## 5. Performance Budget Regression Tests

Verify deterministic hot-path latency budgets in `ecclesia-time-core` (1,000-task GTD availability + Eisenhower Matrix, 500-block 24-hour conflict detection + free-gap search, and 365-day Loop habit strength + 500-entry analytics rollup):

```bash
cargo test -p ecclesia-time-core --test perf_budgets -- --nocapture
```

To measure release-optimized hot-path latency (`opt-level = 3` on `ecclesia-time-core`):

```bash
cargo test --release -p ecclesia-time-core --test perf_budgets -- --nocapture
```

---

## 6. Fuzzing Harnesses (Untrusted Input Parsers)

Standalone `cargo-fuzz` (libFuzzer) harnesses live under [`fuzz/`](fuzz/) outside the root Cargo workspace so stock workspace `cargo test` remains fast and stable on stable Rust.

On Linux or macOS with `nightly` and `cargo-fuzz` installed:

```bash
cd fuzz
cargo +nightly fuzz run fuzz_ecsp_envelope -- -max_total_time=60
cargo +nightly fuzz run fuzz_rrule_parser -- -max_total_time=60
cargo +nightly fuzz run fuzz_nlp_parser -- -max_total_time=60
cargo +nightly fuzz run fuzz_ics_parser -- -max_total_time=60
```

Harnesses verify that untrusted wire bytes, recurrence strings, natural-language task strings, time-math expressions, `.ics` feeds, and `ecclesia-time://` deep links never panic or trigger unbounded allocations.

---

## 7. Supply-Chain, License & Code Quality Audit

Run the exact workspace quality and dependency policy gates enforced by CI ([`.github/workflows/ci.yml`](.github/workflows/ci.yml) and [`deny.toml`](deny.toml)):

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast
cargo deny check
```

`cargo deny check` verifies:
- Zero known vulnerable advisories and zero yanked crates (`yanked = "deny"`).
- All third-party dependencies conform to the permissive license allowlist in [`deny.toml`](deny.toml).
- Zero wildcard version constraints (`wildcards = "deny"`).
- Crates are sourced strictly from `crates.io` (`unknown-registry = "deny"`, `unknown-git = "deny"`).

---

## 8. Reproducible Release Build & Binary Size Budget (`<= 18 MB`)

Build both shipping binaries using the locked dependency graph and the compact release profile in [`Cargo.toml`](Cargo.toml) (`opt-level = "z"`, `lto = "fat"`, `codegen-units = 1`, `strip = true`, with hot crypto/temporal/clock/core crates pinned at `opt-level = 3`):

```bash
cargo build --release --locked -p ecclesia-time-app -p ecclesia-time-cli
```

### Verify Binary Size Budget (`<= 18 MB` / `18,874,368` bytes) & Checksums

**Windows (PowerShell):**

```powershell
$app = Get-Item target\release\ecclesia-time-planner.exe
$cli = Get-Item target\release\ecclesia-time.exe
$limitBytes = 18 * 1024 * 1024

"{0}: {1:N2} MB ({2} bytes)" -f $app.Name, ($app.Length / 1MB), $app.Length
"{0}: {1:N2} MB ({2} bytes)" -f $cli.Name, ($cli.Length / 1MB), $cli.Length
if ($app.Length -gt $limitBytes) { throw "Core desktop binary exceeded 18 MB budget!" }

Get-FileHash $app.FullName, $cli.FullName -Algorithm SHA256 | Format-Table -AutoSize
```

**Linux / macOS (Bash):**

```bash
APP="target/release/ecclesia-time-planner"
CLI="target/release/ecclesia-time"
LIMIT=$((18 * 1024 * 1024))

ls -lh "$APP" "$CLI"
SIZE=$(wc -c < "$APP")
echo "Core binary bytes: $SIZE (limit: $LIMIT)"
test "$SIZE" -le "$LIMIT"

sha256sum "$APP" "$CLI" 2>/dev/null || shasum -a 256 "$APP" "$CLI"
```

### Verify Strict Offline Execution

Disconnect from the network (or run inside a network-isolated namespace such as `unshare -n` on Linux) and confirm the release CLI completes cleanly with zero outbound traffic:

```bash
./target/release/ecclesia-time verify-crypto
./target/release/ecclesia-time math "14:00 America/New_York to Asia/Tokyo"
./target/release/ecclesia-time solar --lat 40.7128 --lon -74.0060 --date 2026-11-28 --tz America/New_York
```
