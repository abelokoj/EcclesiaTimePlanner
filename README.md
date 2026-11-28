# Ecclesia Time Planner

**Private, local-first, zero-knowledge cross-platform time, task, schedule, focus, timer, clock, alarm, and habit planner — built in Pure Rust (Edition 2024) + Native Shell (NSH v0.7.2).**

Ecclesia Time Planner is designed to be blazingly fast, whisper-lightweight, serene by default, and cryptographically private. It runs 100% offline with zero mandatory accounts, zero telemetry, and no JavaScript VM, targeting **Windows, macOS, Linux, Android, and iOS** from one Pure Rust workspace.

---

## Core Features

- **Unified GTD Task Graph (`ecclesia-time-core`):** Areas, Parallel/Sequential/Single-Actions projects, arbitrary subtask trees, embedded checklists, DAG dependency cycle detection, Eisenhower Matrix, Kanban boards, "My Day" suggestions, GTD Perspective Query DSL, and a Weekly Review Wizard.
- **24-Hour Visual Time-Blocking:** Drag-friendly day timeline with direct and travel/decompression buffer overlap detection, free-gap finder, daily capacity budget, and Morning Planning / Evening Shutdown rituals.
- **Horological Clocks, Focus & Alarms (`ecclesia-clocks`):** Drift-free, sleep-resilient `RunningAnchor` math across Pomodoro/Flowtime + Focus Garden, Multi-Timer Grid, Chained Routines / HIIT / Tabata with live ETA, Precision Stopwatch with lap CSV/JSON exports, Milestones, 90-minute Sleep Cycle Advisor, Due-style Nag Cascade, and Alarms with 6 wake-up dismissal missions.
- **Procedural Focus Audio DSP (`ecclesia-audio`):** Zero-dependency procedural White/Pink/Brown noise, Binaural & Isochronic brainwave tones, synthesized horological chimes, multi-channel soundscape mixer with chime ducking and alarm crescendo, and PCM-to-WAV output.
- **Streakpaper-Grade Habits & Local Analytics:** Boolean, count, and timed habits; weekday bitmasks and N-times-per-week schedules; fixed-period challenges; weekly grace/freeze days; Loop Habit Tracker exponential strength scoring; 365-day contribution heatmaps; estimate accuracy; and local Markdown/CSV/JSON reporting.
- **Offline Temporal & NLP Engine (`ecclesia-temporal`):** Strictly typed `AbsoluteInstant`, `FloatingLocal`, and `ZonedDateTime` backed by bundled IANA tzdb (`jiff`), deterministic DST gap/fold handling, RFC 5545 `RRULE` + after-completion (`every!`) recurrence, offline NOAA solar ephemeris, live-highlighted pure-Rust NLP task parser, and Command Palette time math.
- **Privacy-First Calendar Interop (`ecclesia-calinterop`):** RFC 5545 `.ics` parser/generator, SSRF-hardened ICS subscriptions, pure-Rust two-way CalDAV client with ETag (`412`) conflict protection, Todoist / TickTick / TaskPaper / Streakpaper importers & lossless exporters, and hardened `ecclesia-time://` <-> `ecclesia-notes://` deep links.
- **Crafted UI & 6 Runtime Themes (`ecclesia-time-app`):** Warm paper & Swiss horology craft in Pure Rust NSH v0.7.2 across 6 themes (`Paper`, `Snow`, `Dawn`, `Ink`, `Nord`, `Forge`), `JetBrains Mono` tabular numerals, Command Palette (`Ctrl/Cmd+K`), and full keyboard accessibility. See [`DESIGN.md`](DESIGN.md).

---

## Zero-Knowledge Security & ECSP v1 BYOS Sync

- **Self-Custody Cryptographic Identity (`ecclesia-crypto`):** 12- or 24-word BIP-39 recovery phrase (+ optional 25th passphrase for plausible deniability) -> HKDF-SHA256 (`salt = "ecclesiatimeplanner-v1"`) deriving 9 domain-separated keys; XChaCha20-Poly1305 AEAD with mandatory versioned CBOR AAD; Ed25519 signatures; X25519 write-only capture inbox; Argon2id passcode wrapping; `zeroize`/`secrecy` RAM wiping.
- **Encrypted Local Vault (`ecclesia-storage`):** Bundled SQLite3 + FTS5 running in memory and atomically sealed at rest (`planner.db.ecdb` via XChaCha20-Poly1305 + Zstd) alongside sharded Loro CRDT state, keyed-BLAKE3 encrypted CAS blobs, locked X25519 quick-capture inbox, and `.ectimebak` backups. Zero plaintext bytes, SQLite headers, WAL, or SHM files ever touch disk.
- **ECSP v1 Multi-Backend BYOS Sync (`ecclesia-sync`):** Bring-Your-Own-Storage across **OneDrive**, **Google Drive**, **Private & Public GitHub**, **Private & Public GitLab**, **Local Folder**, simultaneous multi-backend redundancy, **Fast-Lane** `fast/<hmac>.clock` anchor sync, and authenticated **LAN P2P**. Public Git remotes automatically enforce **Public-Repo Hardening** (blinded HMAC paths, `>= 4 KiB` PADMÉ padding, synthetic commit author, quantized timestamps/jitter, and orphan compaction).
- **5-OS Native Bridges & Lock-Screen Privacy (`ecclesia-time-platform`, `native-extensions/`):** 3-tier Notification Privacy Mode (`Full`, `RedactedWhenLocked`, `AlwaysPrivate`), OS exact-alarm payload builders (WinRT Alarm Toasts, macOS `UNNotificationRequest`, Linux D-Bus/`systemd --user`, Android `AlarmManager` + Live Updates, iOS 26 `AlarmKit` + 64-slot horizon planner), ephemeral clipboard guard, and sleep/timezone reconciliation.

Read [`SECURITY.md`](SECURITY.md), [`THREAT_MODEL.md`](THREAT_MODEL.md), and the reproducible auditor guide in [`VERIFY.md`](VERIFY.md).

---

## Quickstart

Requires Rust `1.100.1+` (pinned in [`rust-toolchain.toml`](rust-toolchain.toml), Edition 2024). On Linux desktop, install GTK4/fontconfig dev headers (`libfontconfig1-dev libssl-dev libgtk-4-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev`).

### Run the Desktop Application

```bash
# Run directly with Cargo
cargo run -p ecclesia-time-app

# Or run via the NSH v0.7.2 CLI
cd app && nsh run
```

### Use the Companion CLI (`ecclesia-time`)

```bash
# Run independent 5-check cryptographic KAT & tamper self-audit
cargo run -p ecclesia-time-cli --bin ecclesia-time -- verify-crypto

# Parse natural-language tasks (and optionally seal to a locked vault's X25519 inbox)
cargo run -p ecclesia-time-cli -- add "Pay rent every 1st !p1 #finance @home ~15m"

# Offline time math, world clocks, NOAA solar ephemeris, sleep cycles & demo analytics
cargo run -p ecclesia-time-cli -- math "14:00 America/New_York to Asia/Tokyo"
cargo run -p ecclesia-time-cli -- clocks --zones America/New_York,Europe/London,Asia/Tokyo
cargo run -p ecclesia-time-cli -- solar --lat 40.7128 --lon -74.0060 --date 2026-11-28 --tz America/New_York
cargo run -p ecclesia-time-cli -- sleep --wake 06:30
cargo run -p ecclesia-time-cli -- demo-report --format markdown
```

---

## Workspace Crate Map

| Path | Role |
|---|---|
| `crates/ecclesia-crypto` | BIP-39, HKDF-SHA256 key hierarchy, XChaCha20-Poly1305 + CBOR AAD, PADMÉ + ECSP v1 envelopes, Ed25519, X25519 inbox, Argon2id, `ECQR1-` QR codec |
| `crates/ecclesia-temporal` | `AbsoluteInstant`/`FloatingLocal`/`ZonedDateTime`, offline `jiff` tzdb & DST resolver, RFC 5545 `RRULE` + `every!`, NOAA solar ephemeris, pure-Rust NLP parser, Time Math |
| `crates/ecclesia-clocks` | Drift-free Pomodoro/Flowtime + Focus Garden, Multi-Timer Grid, Chained Routines/HIIT/Tabata, Stopwatch, Milestones, Alarms + 6 Missions, Sleep Advisor, Nag Cascade |
| `crates/ecclesia-audio` | Procedural White/Pink/Brown noise, Binaural & Isochronic tones, horological chimes, multi-channel mixer with ducking/crescendo, PCM16 WAV encoder |
| `crates/ecclesia-time-core` | Unified GTD `TaskGraph`, Eisenhower Matrix, Kanban, Perspective Query DSL, Weekly Review, 24h Time-Blocking, Streakpaper Habits, and local Time Analytics |
| `crates/ecclesia-storage` | AEAD-sealed in-memory SQLite3 + encrypted FTS5 (`planner.db.ecdb`), sharded Loro CRDTs, keyed-BLAKE3 CAS blobs, `SealedInbox`, `.ectimebak` backups |
| `crates/ecclesia-sync` | ECSP v1 protocol, anti-rollback Merkle heads, signed tombstones, Fast-Lane clocks, OneDrive / Google Drive / GitHub / GitLab / LocalFolder backends, Public-Repo Hardening, LAN P2P |
| `crates/ecclesia-calinterop` | RFC 5545 `.ics` parser/generator, SSRF-hardened ICS subscriptions, CalDAV two-way client, Todoist/TickTick/TaskPaper/Streakpaper importers, secure suite deep links |
| `crates/ecclesia-time-platform` | Target-gated 5-OS alarm/live-surface bridges, 3-tier notification redaction, iOS 64-slot horizon planner, keystore disclosure, clipboard guard, sleep/wake reconciler |
| `crates/ecclesia-time-app` | Pure Rust NSH v0.7.2 desktop/mobile UI (`ecclesia-time-planner` binary) with 6-theme design system and headless UI tests |
| `crates/ecclesia-time-cli` | Offline-first companion CLI (`ecclesia-time` binary) |
| `fuzz/` | Standalone non-workspace `cargo-fuzz` / libFuzzer harnesses (`fuzz_ecsp_envelope`, `fuzz_rrule_parser`, `fuzz_nlp_parser`, `fuzz_ics_parser`) |
| `native-extensions/` | Native Swift (`ios-widgets/`) and Kotlin (`android-widgets/`) scaffolding for mobile AlarmKit/ActivityKit/AlarmManager bridges |

---

## Performance & Footprint Budgets

| Metric | Hard Budget |
|---|---|
| Core desktop binary (excluding optional audio packs) | `<= 18 MB` |
| Cold start to interactive window (desktop / mobile) | `<= 150 ms` / `<= 300 ms` |
| Keystroke-to-glass / NLP parse / encrypted FTS5 search | `<= 8 ms` / `<= 0.5 ms` / `<= 10 ms` |
| Resting memory (desktop / mobile) | `<= 50 MB` / `<= 60 MB` |
| UI-thread stall / idle background CPU | never `> 50 ms` / `~0 %` |

---

## Hybrid Local + GitHub Actions CI Workflow

### Local Verification Gate

Run all workspace quality, security, and headless UI checks before committing:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast
cargo deny check
nsh test
```

### Quota-Smart GitHub Actions CI

- **Fast Linux CI ([`.github/workflows/ci.yml`](.github/workflows/ci.yml)):** Runs automatically on every push to `main` and every pull request on `ubuntu-latest` (1x runner multiplier): format check, clippy (`-D warnings`), full workspace & headless UI test suite, and `cargo-deny`.
- **On-Demand 5-OS Cloud Build Factory ([`.github/workflows/build-all.yml`](.github/workflows/build-all.yml)):** Triggered manually via `workflow_dispatch` (with per-OS checkboxes to avoid unnecessary macOS 10x / Windows 2x quota burn) or automatically on `v*` release tags to build and verify **Windows (`x86_64`)**, **Linux (`x86_64`)**, **macOS (`arm64`)**, **Android (`aarch64-linux-android` via `cargo-ndk`)**, and **iOS (`aarch64-apple-ios`)**.
