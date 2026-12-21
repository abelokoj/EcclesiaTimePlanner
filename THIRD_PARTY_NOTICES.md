# Third-Party Notices

Ecclesia Time Planner incorporates open-source Rust crates and openly licensed geographic and photography datasets. Each upstream project retains its respective copyright and license.

## Geographic & Visual Data

- **GeoNames World Cities Data** (`crates/app/assets/world_cities_part0.ecatlas`, `app/assets/atlas/world_cities_part1.ecatlas.part00..part02`):
  - Source: [GeoNames](https://www.geonames.org/)
  - License: Creative Commons Attribution 4.0 International (CC BY 4.0)
- **Natural Earth Coastline Polygons** (`crates/app/src/data/world_map.rs`):
  - Source: [Natural Earth](https://www.naturalearthdata.com/)
  - License: Public Domain
- **Curated Landscape & Wildlife Photography** (`crates/app/assets/scenes/`):
  - Source: Wikimedia Commons Featured Pictures (attributions listed per scene in `crates/app/src/data/scenes.rs`)
  - License: Creative Commons Attribution-ShareAlike 4.0 International (CC BY-SA 4.0)

## Key Rust Dependencies

Full license verification across the entire dependency graph is enforced via [`deny.toml`](deny.toml) (`cargo deny check`):

- **Native Shell (NSH)** (`nsh-core`, `nsh-base`, `nsh-platform-*`, `nsh-engine`, `nsh-testing`)
- **jiff** (IANA tzdb & calendar arithmetic)
- **Loro** (CRDT state synchronization)
- **rusqlite** (bundled SQLite3 + FTS5)
- **argon2**, **bip39**, **blake3**, **chacha20poly1305**, **ed25519-dalek**, **hkdf**, **hmac**, **sha2**, **x25519-dalek**, **zeroize**, **secrecy**
- **zstd**, **ciborium**, **serde**, **serde_json**, **clap**, **ureq**, **thiserror**
