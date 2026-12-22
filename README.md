<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/media/banner-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset=".github/media/banner-light.svg">
  <img alt="Ecclesia Time Planner" src=".github/media/banner-dark.svg" width="1000">
</picture>

### Calm. Offline. Yours.

A local-first, zero-knowledge desktop planner for schedules, tasks, deep focus, time logging,
habits, reminders, and world time, written from scratch in Pure Rust and Native Shell with zero telemetry.

<a href="#install"><img src="https://img.shields.io/badge/Platforms-Windows%20%7C%20macOS%20%7C%20Linux-0078D4?style=flat-square" alt="Windows, macOS, Linux"></a>
<a href="https://github.com/abelokoj/EcclesiaTimePlanner/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/abelokoj/EcclesiaTimePlanner/ci.yml?branch=main&style=flat-square&label=Desktop%20CI&logo=githubactions&logoColor=white" alt="Desktop CI"></a>
<a href="#build-it-yourself"><img src="https://img.shields.io/badge/Rust-Edition%202024-E05D44?style=flat-square&logo=rust&logoColor=white" alt="Rust Edition 2024"></a>
<a href="#offline-world-clock"><img src="https://img.shields.io/badge/Offline%20Atlas-81%2C943%20Cities-0F766E?style=flat-square&logo=openstreetmap&logoColor=white" alt="81,943 Offline Cities"></a>
<a href="#privacy-and-security"><img src="https://img.shields.io/badge/Encryption-XChaCha20--Poly1305-6C5CE7?style=flat-square&logo=letsencrypt&logoColor=white" alt="Zero-Knowledge Encryption"></a>
<a href="#habits-projects-and-customization"><img src="https://img.shields.io/badge/Themes-10%20Built--in-D97706?style=flat-square" alt="10 Built-in Themes"></a>
<a href="#habits-projects-and-customization"><img src="https://img.shields.io/badge/App%20Icons-21%20Live%20Editions-2563EB?style=flat-square" alt="21 Live App Icons"></a>

<a href="#install">Install</a> | <a href="#a-few-screenshots">Screenshots</a> | <a href="#the-tour">Tour</a> | <a href="#privacy-and-security">Privacy</a> | <a href="#faq">FAQ</a> | <a href="#companion-cli">CLI</a> | <a href="#build-it-yourself"><b>Build it yourself</b></a>

<br>

https://github.com/user-attachments/assets/6f72780b-2081-4984-abe7-c953d01818db

</div>

<a id="why-it-exists"></a>
## 💡 Why it exists

Your calendar, tasks, habits, focus sessions, and reminders are a daily record of how you spend your life. Somewhere along the way, most productivity apps decided that keeping track of your own time required a mandatory cloud account, a subscription, background analytics, and a full web browser eating memory in the background.

Ecclesia Time Planner takes the opposite path. Every view runs locally in a single native Rust binary with no JavaScript VM, no cloud dependency, and no telemetry. Your day's schedule, multi-hour focus dial, offline 81,943-city world atlas, habit streaks, time logs, and encrypted backups live together in one fast, calm workspace that behaves identically in airplane mode.

<a id="a-few-screenshots"></a>
## 🖼️ A few screenshots

<table>
  <tr>
    <td><a href="docs/screenshots/01-today-light.png"><img src="docs/screenshots/01-today-light.png" width="210" alt="Today view in Paper Light with Medallion Rail roadmap and Focus scene card"></a></td>
    <td><a href="docs/screenshots/02-today-dark.png"><img src="docs/screenshots/02-today-dark.png" width="210" alt="Today view in Ink Dark with schedule roadmap and Focus timer"></a></td>
    <td><a href="docs/screenshots/08-focus-immersive.png"><img src="docs/screenshots/08-focus-immersive.png" width="210" alt="Full-screen immersive Focus Studio over an illustrated mountain valley"></a></td>
    <td><a href="docs/screenshots/10-focus-2h-dial.png"><img src="docs/screenshots/10-focus-2h-dial.png" width="210" alt="Auto-scaled 2-hour Focus dial with microsecond readout"></a></td>
  </tr>
  <tr>
    <td><a href="docs/screenshots/14-world-clock.png"><img src="docs/screenshots/14-world-clock.png" width="210" alt="Offline World Clock with Natural Earth map and live solar day/night curve"></a></td>
    <td><a href="docs/screenshots/15-reminders.png"><img src="docs/screenshots/15-reminders.png" width="210" alt="Reminders view with live countdown spotlight and mini calendar"></a></td>
    <td><a href="docs/screenshots/19-project-48-icon-picker.png"><img src="docs/screenshots/19-project-48-icon-picker.png" width="210" alt="Searchable 48-icon project picker dropdown"></a></td>
    <td><a href="docs/screenshots/20-custom-color-popup.png"><img src="docs/screenshots/20-custom-color-popup.png" width="210" alt="Floating 2D saturation/brightness custom color picker"></a></td>
  </tr>
</table>

<details>
<summary><b>See all 20 HiDPI screenshots</b></summary>

<br>

<table>
  <tr>
    <td><a href="docs/screenshots/03-tasks-dark.png"><img src="docs/screenshots/03-tasks-dark.png" width="210" alt="Tasks view"></a><br><sub>Tasks</sub></td>
    <td><a href="docs/screenshots/04-calendar-week.png"><img src="docs/screenshots/04-calendar-week.png" width="210" alt="Calendar week view"></a><br><sub>Calendar (Week)</sub></td>
    <td><a href="docs/screenshots/05-calendar-month.png"><img src="docs/screenshots/05-calendar-month.png" width="210" alt="Calendar month view"></a><br><sub>Calendar (Month)</sub></td>
    <td><a href="docs/screenshots/06-habits-dark.png"><img src="docs/screenshots/06-habits-dark.png" width="210" alt="Habits tracker"></a><br><sub>Habits</sub></td>
  </tr>
  <tr>
    <td><a href="docs/screenshots/07-focus-studio-dark.png"><img src="docs/screenshots/07-focus-studio-dark.png" width="210" alt="Focus Studio dark"></a><br><sub>Focus Studio</sub></td>
    <td><a href="docs/screenshots/09-focus-duration-hms.png"><img src="docs/screenshots/09-focus-duration-hms.png" width="210" alt="Focus duration H/M/S modal"></a><br><sub>Duration (H / M / S)</sub></td>
    <td><a href="docs/screenshots/11-time-log.png"><img src="docs/screenshots/11-time-log.png" width="210" alt="Time log"></a><br><sub>Time Log</sub></td>
    <td><a href="docs/screenshots/12-track-time-dialog.png"><img src="docs/screenshots/12-track-time-dialog.png" width="210" alt="Track time activity dropdown"></a><br><sub>Track Time Dropdown</sub></td>
  </tr>
  <tr>
    <td><a href="docs/screenshots/13-timers.png"><img src="docs/screenshots/13-timers.png" width="210" alt="Multi-timer and stopwatch"></a><br><sub>Timers & Stopwatch</sub></td>
    <td><a href="docs/screenshots/16-reports.png"><img src="docs/screenshots/16-reports.png" width="210" alt="Reports analytics"></a><br><sub>Reports</sub></td>
    <td><a href="docs/screenshots/17-settings-appearance.png"><img src="docs/screenshots/17-settings-appearance.png" width="210" alt="Settings appearance and tickmarks"></a><br><sub>Settings (Appearance)</sub></td>
    <td><a href="docs/screenshots/18-settings-roadmap-icons.png"><img src="docs/screenshots/18-settings-roadmap-icons.png" width="210" alt="Settings schedule roadmap styles and live app icons"></a><br><sub>Roadmap Styles & Icons</sub></td>
  </tr>
</table>

</details>

<a id="one-workspace"></a>
## ✨ One workspace, every time tool

Everything below runs on your machine with zero network requests and zero lag.

| What you need | What you get offline |
|---|---|
| **Plan your day** | 7-day strip with project icons, 4 selectable schedule roadmap styles (`Medallion Rail` default), free-gap detection, and interactive Date & AM/PM Time pickers |
| **Deep focus** | Precision horological dial from 1 second to 24 hours, auto-scaled perimeter, microsecond display, 23 categorized ambient scenes, and automatic logging to Time log |
| **Track every hour** | Concurrent live trackers (`Now` or synced to first counter), compact activity dropdown, 9-column weekly Project x Mon-Sun timesheet, weekly charts, and CSV export |
| **Build habits** | Checkmark and counter-based habits, individual per-habit custom colors, start/end date & time windows, square or rounded tiles, and live 7-day streaks |
| **Global time** | Pure-Rust `.ecatlas` offline search over 81,943 bundled cities (plus optional 5.09M-place pack), Natural Earth vector coastlines, and live NOAA solar day/night shading |
| **Never miss a date** | 6 reminder types (`Reminder`, `Alarm`, `Event`, `Birthday`, `Task`, `Anniversary`) with custom Month/Day/Time alerts, Next Up countdown spotlight, and Mini Calendar |

<a id="the-tour"></a>
## 🧭 The tour

### 📅 Today, Schedule and Calendar

- **Visual schedule roadmaps.** Choose between four distinct connector rails in Settings (`Medallion Rail` default, `Metro Spine`, `Progress Ribbon`, and `Minimal Rail`), aligned cleanly across scheduled blocks and `+ free` gap rows.
- **Tasks with real deadlines.** Create tasks with project icons, interactive Date Picker and AM/PM Time Picker dialogs, quick-add capture, project filters, and Undo-backed workspace cleanup.
- **Week and Month calendars.** Switch seamlessly between 7-day time-blocked weeks and full monthly grids, color-coded by project.
- **Live Focus Scene Card.** Sits on Today alongside your schedule with 23 built-in illustrated, nature, and wildlife scenes and an optional automatic slideshow loop.

### ⏱️ Focus Studio and Timers

- **Multi-hour precision dial.** Set any duration from 1 second up to 24 hours (`Hours`, `Minutes`, `Seconds`, plus `5m` to `2h` presets). Perimeter ticks and readout typography auto-scale cleanly for long sessions (`0..55` up to 1h, `0..110` for 2h, up to 24h) alongside configurable microsecond digits (`0..6`, default `2`).
- **Automatic Focus session logging.** Finishing a countdown naturally (`00:00`), stopping early, switching tasks mid-session, or moving to a break records your exact elapsed focus time into **Time log** and **Reports** under the linked task and project.
- **Immersive view and ambient sound.** Expand into a full-viewport scene with optional built-in procedural audio (`Brown noise`, `White noise`) and selectable dial styles.
- **Multi-timer grid and Stopwatch.** Run parallel countdown timers alongside a centisecond stopwatch with lap history.

<a id="habits-projects-and-customization"></a>
### 🎨 Habits, Projects and Customization

- **Per-habit colors and counters.** Track either single-tap checkmark habits or numeric counter habits with custom targets, units, and optional start/end date and time schedules.
- **Floating 48-icon and 2D color pickers.** Pick project icons from a searchable, categorized 48-icon dropdown with hover previews, and choose any custom shade anywhere in the app via a floating 2D saturation/brightness area, hue slider, swatches, `#RRGGBB` hex, and RGB inputs.
- **Ten built-in Light and Dark themes.** `Paper`, `Snow`, `Dawn`, `Ink`, `Nord`, `Forge`, `Dracula`, `Material`, `Quiet Light`, and `Quiet Dark` switch instantly at runtime.
- **Every visual detail tunable.** Choose among 6 vector tickmark styles, custom tickmark sizes (`18px..29px` or custom input), 3 habit box styles (`Clean Outline`, `Theme Fill`, `Soft Color`), square or rounded boxes, and 21 live-switching app icons including the default **World Clock** icon with a live Month + Day display (`3` date styles).

<a id="offline-world-clock"></a>
### 🌍 Offline World Clock

- **81,943 cities bundled offline.** Search cities, regions, and time zones instantly in pure Rust from a compact embedded `.ecatlas` index with zero internet connection.
- **Optional 5,091,658-place extended pack.** Download smaller towns on demand into your local app data folder whenever you need finer geographic coverage.
- **Live solar terminator atlas.** Interactive pan and zoom Natural Earth vector coastline map with real-time NOAA day/night shading and second-by-second analog and digital city cards.

### 🔔 Time Log, Reminders and Reports

- **Concurrent time tracking.** Run one or multiple live counters at once, pick existing tasks from a compact dropdown or start a new activity, and review a 9-column weekly Timesheet matrix.
- **Structured reminders.** Track birthdays, anniversaries, alarms, events, tasks, and general reminders with dropdown month selectors, custom Month/Day/Time notification rules, and a live ticking **Next Up** spotlight.
- **Reports and plain CSV export.** Inspect weekly totals, daily bar charts, and per-project breakdowns, or export your time log directly to CSV.

<a id="privacy-and-security"></a>
### 🔒 Privacy and Security

The planner has no background network calls, no analytics SDK, no crash telemetry, and no mandatory account.

- **Local-first by default.** Your workspace lives on your device and works identically with Wi-Fi turned off.
- **Optional Vault Lock.** Vault lock is disabled by default for instant startup and can be enabled anytime in Settings.
- **Zero-knowledge cryptography (`ecclesia-crypto`, `ecclesia-storage`, `ecclesia-sync`).** Built on BIP-39 + HKDF-SHA256 key derivation, Argon2id + XChaCha20-Poly1305 AEAD encrypted `.ecclesia` backups, sealed in-memory SQLite3 + FTS5, and ECSP v1 encrypted bring-your-own-storage sync.
- **Auditable threat model.** Read [`SECURITY.md`](SECURITY.md), [`THREAT_MODEL.md`](THREAT_MODEL.md), and [`VERIFY.md`](VERIFY.md) for the exact cryptographic and operational guarantees.

<details>
<summary><b>The workspace crates, if you want numbers</b></summary>

<br>

Eleven focused Pure Rust crates (Edition 2024) form one clean, auditable workspace:

| Crate | Responsibility |
|---|---|
| `crates/app` | Pure Rust Native Shell (NSH 0.10) desktop UI (`ecclesia-time-planner` binary) |
| `crates/cli` | Offline companion CLI (`ecclesia-time` binary) for crypto checks, time math, clocks, solar, sleep |
| `crates/core` | Tasks, projects, schedules, time-blocking, habits, reminders, time logs, analytics |
| `crates/clocks` | Focus Studio, multi-timer engine, routines, stopwatch, alarms, milestones |
| `crates/temporal` | Typed instants, offline `jiff` tzdb/DST rules, RRULE recurrence, NOAA solar math, NLP |
| `crates/audio` | Procedural brown/white noise, chimes, and WAV mixer |
| `crates/crypto` | BIP-39, HKDF-SHA256, XChaCha20-Poly1305 AEAD, Ed25519, Argon2id |
| `crates/storage` | AEAD-sealed in-memory SQLite3 + FTS5, CRDT state, content-addressed blobs |
| `crates/sync` | ECSP v1 multi-backend encrypted BYOS sync |
| `crates/calinterop` | RFC 5545 `.ics` import/export, CalDAV client, deep links |
| `crates/platform` | OS bridges (Windows, macOS, Linux, Android, iOS), 21 live app icons, dynamic day/month icon renderer |
| `crates/xtask` | Zero-dependency Rust verification, clippy, MSI validation, and release packaging CLI |

</details>

<a id="install"></a>
## 📥 Install

Automated GitHub Actions desktop builds ([`desktop-release.yml`](.github/workflows/desktop-release.yml)) produce native packages for **Windows**, **macOS**, and **Linux** (every release includes both the desktop app `ecclesia-time-planner`, the companion CLI `ecclesia-time`, and `SHA256SUMS.txt`):

| Platform | Package Formats | Notes |
|---|---|---|
| **Windows (x64)** | `.msi` (MSI 5.0 installer) & portable `.zip` | Dual per-user / per-machine installer, zero external runtimes |
| **macOS (Apple Silicon & Intel)** | `.dmg` (`Ecclesia Time Planner.app`) & `.tar.gz` | Native `arm64` and `x86_64` bundles with generated `.icns` icon |
| **Linux (x64)** | `.deb` (Debian / Ubuntu) & portable `.tar.gz` | Native GTK4 + GStreamer binary with `.desktop` entry and 256px icon |

Download the latest packages from [GitHub Releases](https://github.com/abelokoj/EcclesiaTimePlanner/releases) or trigger **Desktop Build & Release** directly from the **Actions** tab.

<a id="faq"></a>
## ❓ FAQ

<details>
<summary><b>Is anything sent to the cloud?</b></summary>
<br>
No. Scheduling, tasks, focus sessions, habits, reminders, reports, and the 81,943-city world clock run 100% locally with zero analytics, zero crash reporting, and no account required. The only optional network actions are explicitly user-initiated (such as downloading the optional 5.09M extended city pack or configuring your own encrypted sync backend).
</details>

<details>
<summary><b>Are Focus sessions automatically logged?</b></summary>
<br>
Yes. When a Focus countdown reaches <code>00:00</code>, when you stop a session early and confirm saving, or when you switch tasks or modes mid-session, Ecclesia Time Planner automatically logs the exact elapsed focus duration, start/end timestamps, linked task, and project into <b>Time log</b> and <b>Reports</b>. Breaks do not pollute work logs, and clicking Reset discards without logging.
</details>

<details>
<summary><b>How does the offline World Clock handle 81,943+ cities?</b></summary>
<br>
The app embeds a compact Pure-Rust binary <code>.ecatlas</code> index (Part 0) covering 81,943 cities with coordinates and IANA time zones, paired with offline Natural Earth vector coastlines and NOAA solar terminator calculations. If you need smaller towns, a single click inside World Clock downloads the optional 5,091,658-place Part 1 pack into your local app data folder.
</details>

<details>
<summary><b>Can I back up my workspace and settings?</b></summary>
<br>
Yes. From Settings you can export and restore complete encrypted <code>.ecclesia</code> workspace backups (tasks, reminders, habits, time logs, projects, and appearance settings) protected with Argon2id and XChaCha20-Poly1305 AEAD, or export your time log as plain CSV.
</details>

<details>
<summary><b>How do I clear the preinstalled sample tasks and reminders?</b></summary>
<br>
Open <b>Settings</b> and use the workspace clear controls to remove the preinstalled sample items in one click (with Undo protection).
</details>

<details>
<summary><b>What platforms are supported?</b></summary>
<br>
Ecclesia Time Planner builds natively for <b>Windows (x64)</b>, <b>macOS (Apple Silicon &amp; Intel)</b>, and <b>Linux (x64)</b> via automated GitHub Actions workflows, with mobile platform bridges under <code>platforms/android/</code> and <code>platforms/ios/</code> reserved for future releases.
</details>

<a id="companion-cli"></a>
## 💻 Companion CLI

The workspace includes `ecclesia-time` for quick offline time calculations and cryptographic verification from your terminal:

```bash
cargo run -p ecclesia-time-cli --bin ecclesia-time -- verify-crypto
cargo run -p ecclesia-time-cli -- math "14:00 America/New_York to Asia/Tokyo"
cargo run -p ecclesia-time-cli -- clocks --zones America/New_York,Europe/London,Asia/Tokyo
cargo run -p ecclesia-time-cli -- solar --lat 40.7128 --lon -74.0060 --date 2026-12-21 --tz America/New_York
cargo run -p ecclesia-time-cli -- sleep --wake 06:30
```

<a id="build-it-yourself"></a>
## ⚙️ Build it yourself

Requires Rust `1.100.1+` (pinned in [`rust-toolchain.toml`](rust-toolchain.toml), Edition 2024). On Linux desktop, install GTK4 and fontconfig dev headers (`libfontconfig1-dev libssl-dev libgtk-4-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev`).

```bash
# Run the desktop application
cargo run -p ecclesia-time-app
```

```bash
# Full verification: formatting, clippy (-D warnings), workspace tests, and xtask tests
cargo fmt --all --check
cargo xtask verify
cargo test --workspace
cargo deny check
```

```bash
# Build and package the next monotonic Windows MSI 5.0 release in dist/
cargo xtask dist

# Validate MSI schema, 13 dialogs, size budget (<= 25 MB), and payload integrity
cargo xtask test-msi
```

<details>
<summary><b>Project layout</b></summary>

<br>

```text
EcclesiaTimePlanner/
├── .cargo/
│   └── config.toml                 # [alias] xtask = "run --package xtask --"
├── .github/
│   └── media/                      # Adaptive dark/light SVG homepage banners
├── app/                            # App shell manifest, master icons, extended atlas shards, NSH tests
│   ├── assets/
│   │   ├── atlas/                  # Optional 5.09M-place Part 1 .ecatlas shards
│   │   └── icons/                  # 1024x1024 master PNGs & brand mark SVG
│   ├── App.test.tsx
│   └── nsh.json                    # "rust": "../crates/app"
├── crates/                         # Flat short-name Pure Rust workspace crates
│   ├── app/                        # Pure Rust NSH UI (`ecclesia-time-planner` binary)
│   ├── audio/                      # Procedural noise, chimes, WAV mixer
│   ├── calinterop/                 # RFC 5545 .ics, CalDAV client, migration importers, deep links
│   ├── cli/                        # Offline companion CLI (`ecclesia-time` binary)
│   ├── clocks/                     # Focus, multi-timer, routines, stopwatch, alarms, milestones
│   ├── core/                       # TaskGraph, time-blocking, habits, reminders, analytics
│   ├── crypto/                     # BIP-39, HKDF-SHA256, XChaCha20-Poly1305, Ed25519, Argon2id
│   ├── platform/                   # 5-OS bridges, 21 live app icons, dynamic day/month icon renderer
│   ├── storage/                    # AEAD-sealed in-memory SQLite3 + FTS5, CRDTs, CAS blobs
│   ├── sync/                       # ECSP v1 multi-backend BYOS sync
│   ├── temporal/                   # Typed instants, offline jiff tzdb/DST, RRULE, solar, NLP
│   └── xtask/                      # Zero-dependency Rust verify & packaging CLI
├── docs/                           # Release showcase video & 20 HiDPI screenshots
├── platforms/                      # OS packaging, Windows MSI scripts/icons, mobile bridges
│   ├── android/                    # Kotlin alarm & launcher icon switcher bridges
│   ├── ios/                        # Swift AlarmKit & alternate icon bridges
│   └── windows/                    # Self-contained MSI 5.0 builder, test harness, .ico & banner PNG
├── tests/
│   └── fuzz/                       # Isolated cargo-fuzz / libFuzzer harnesses
├── SECURITY.md
├── THIRD_PARTY_NOTICES.md
├── THREAT_MODEL.md
└── VERIFY.md
```

</details>

<a id="credits"></a>
## 📜 Credits

Ecclesia Time Planner builds on great open data and open-source Rust libraries. Full attribution and license notices live in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).

- [GeoNames](https://www.geonames.org/) (CC BY 4.0) for the world places dataset adapted into the offline `.ecatlas` index.
- [Natural Earth](https://www.naturalearthdata.com/) for the public-domain vector coastline data powering the World Clock map.
- [jiff](https://github.com/BurntSushi/jiff) for offline IANA time zone database and DST arithmetic.
- [Native Shell (NSH)](https://github.com/nsh-rs) for the native Pure Rust UI layer.
- Dracula, Nord, and Material palettes for inspiring three of the ten built-in runtime themes.
