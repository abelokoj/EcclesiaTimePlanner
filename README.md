# Ecclesia Time Planner

**Private, local-first, zero-knowledge cross-platform time, task, schedule, focus, timer, world clock, reminder, and habit planner built in Pure Rust (Edition 2024) + Native Shell (NSH 0.10).**

Ecclesia Time Planner runs 100% offline with zero mandatory accounts, zero telemetry, and no JavaScript VM, targeting **Windows, macOS, Linux, Android, and iOS** from one Pure Rust workspace.

---

## Core Workspaces & Capabilities

- **Today & Schedule:** 7-day strip with project icons, vertical scheduled timeline with free-gap & overlap detection, categorized Focus Scene Card (23 built-in illustrated, landscape, and wildlife scenes with auto-swap loop), Pending Tasks, and Mini Habits.
- **Tasks & Calendar:** Natural-language quick-add, interactive Date Picker and AM/PM Time Picker dialogs, Week & Month 7-column calendar grids, project filters, and Undo-backed workspace clear controls.
- **Focus Studio & Timers:** Horological 60-tick dial, Focus / Short break / Long break modes, full-viewport Immersive view, procedural ambient audio, multi-timer countdown grid, and centisecond Stopwatch with laps.
- **Time Log & Reports:** Concurrent live counters (`Now` or synced to first counter's start), chronological Entries list, 9-column weekly Project x Mon-Sun Timesheet matrix, weekly bar charts, project breakdown, and CSV export.
- **Offline World Clock:** Pure-Rust `.ecatlas` binary offline search over `81,943` bundled cities worldwide (plus optional on-demand `5,091,658`-place extended pack), interactive pan/zoom Natural Earth coastline canvas with live NOAA solar day/night terminator shading, and analog + digital city cards.
- **Reminders & Habits:** 6 reminder types (`Reminder`, `Alarm`, `Event`, `Birthday`, `Task`, `Anniversary`) with multi-notification rules, custom Month/Day/Time alerts, Next Up spotlight, Mini Monthly Calendar, and 7-day habit tracking with live streaks.
- **Crafted Appearance & Customization:** 10 Light/Dark runtime themes (`Paper`, `Snow`, `Dawn`, `Ink`, `Nord`, `Forge`, `Dracula`, `Material`, `Quiet Light`, `Quiet Dark`), 6 vector tickmark styles, and 21 selectable app icons with live OS icon switching.
- **Zero-Knowledge Security & Backup (`ecclesia-crypto`, `ecclesia-storage`, `ecclesia-sync`):** BIP-39 + HKDF-SHA256 key hierarchy, XChaCha20-Poly1305 AEAD + Argon2id encrypted `.ecclesia` backups, sealed in-memory SQLite3 + FTS5, and ECSP v1 encrypted BYOS sync. See [`SECURITY.md`](SECURITY.md), [`THREAT_MODEL.md`](THREAT_MODEL.md), and [`VERIFY.md`](VERIFY.md).

---

## Repository Layout

```text
EcclesiaTimePlanner/
├── .cargo/
│   └── config.toml                 # [alias] xtask = "run --package xtask --"
├── app/                            # App shell manifest, icons, extended atlas shards, NSH tests
│   ├── assets/
│   │   ├── atlas/                  # Optional 5.09M-place Part 1 .ecatlas shards
│   │   └── icons/                  # 1024x1024 master PNGs & brand mark SVG
│   ├── App.test.tsx
│   └── nsh.json                    # "rust": "../crates/app"
├── crates/                         # Flat short-name workspace crates
│   ├── app/                        # Pure Rust NSH UI (`ecclesia-time-planner` binary)
│   ├── audio/                      # Procedural noise, brainwave tones, chimes, WAV mixer
│   ├── calinterop/                 # RFC 5545 .ics, CalDAV client, migration importers, deep links
│   ├── cli/                        # Offline companion CLI (`ecclesia-time` binary)
│   ├── clocks/                     # Focus, multi-timer, routines, stopwatch, alarms, milestones
│   ├── core/                       # GTD TaskGraph, Eisenhower, Kanban, time-blocking, habits, analytics
│   ├── crypto/                     # BIP-39, HKDF-SHA256, XChaCha20-Poly1305, Ed25519, Argon2id
│   ├── platform/                   # 5-OS bridges, 21 app icons, notification privacy, activity guard
│   ├── storage/                    # AEAD-sealed in-memory SQLite3 + FTS5, Loro CRDTs, CAS blobs
│   ├── sync/                       # ECSP v1 multi-backend BYOS sync & public-repo hardening
│   ├── temporal/                   # Typed instants, offline jiff tzdb/DST, RRULE, solar, NLP, time math
│   └── xtask/                      # Zero-dependency Rust verify & packaging CLI
├── platforms/                      # OS packaging, Windows MSI scripts/icons, mobile bridges
│   ├── android/                    # Kotlin alarm & launcher icon switcher bridges
│   ├── ios/                        # Swift AlarmKit & alternate icon bridges
│   └── windows/                    # Self-contained MSI 5.0 builder, test harness, .ico & banner PNG
├── tests/
│   └── fuzz/                       # Isolated cargo-fuzz / libFuzzer harnesses
├── .gitattributes
├── .gitignore
├── .rustfmt.toml
├── Cargo.lock
├── Cargo.toml
├── README.md
├── SECURITY.md
├── THIRD_PARTY_NOTICES.md
├── THREAT_MODEL.md
├── VERIFY.md
├── deny.toml
└── rust-toolchain.toml
```

---

## Quickstart & Workspace Commands

Requires Rust `1.100.1+` (pinned in [`rust-toolchain.toml`](rust-toolchain.toml), Edition 2024). On Linux desktop, install GTK4/fontconfig dev headers (`libfontconfig1-dev libssl-dev libgtk-4-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev`).

### Run & Verify

```bash
# Run the desktop application
cargo run -p ecclesia-time-app

# Verify formatting, clippy (-D warnings), workspace tests, and xtask tests
cargo fmt --all --check
cargo xtask verify
cargo test --workspace
cargo deny check

# Run NSH check and E2E test suite
cd app && nsh check -v && nsh test
```

### Build & Validate Windows Installer (MSI 5.0)

```bash
# Build release desktop & CLI binaries
cargo build --release -p ecclesia-time-app -p ecclesia-time-cli

# Validate MSI schema, 13 dialogs, size budget (<= 25 MB), and msiexec /a payload integrity
cargo xtask test-msi

# Build the next monotonic release MSI in dist/
cargo xtask dist
```

### Companion CLI (`ecclesia-time`)

```bash
cargo run -p ecclesia-time-cli --bin ecclesia-time -- verify-crypto
cargo run -p ecclesia-time-cli -- math "14:00 America/New_York to Asia/Tokyo"
cargo run -p ecclesia-time-cli -- clocks --zones America/New_York,Europe/London,Asia/Tokyo
cargo run -p ecclesia-time-cli -- solar --lat 40.7128 --lon -74.0060 --date 2026-12-19 --tz America/New_York
cargo run -p ecclesia-time-cli -- sleep --wake 06:30
```
