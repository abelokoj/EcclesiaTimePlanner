//! Embeds the default Braun Swiss Chronometer app icon
//! (`packaging/windows/ecclesia-time-planner.ico`) into the Windows executable
//! as `RT_GROUP_ICON` 1 so Windows Explorer, Start Menu / Taskbar shortcuts,
//! and NSH's native window class (`LoadIconW(.., 1)`) display it automatically.
//!
//! Pure-Rust `.res` writer (no external `rc.exe` needed during plain `cargo build`),
//! following EcclesiaPDF's build-script architecture.

use std::path::{Path, PathBuf};
use std::{env, fs};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
/// `MOVEABLE | PURE | DISCARDABLE`, matching `rc.exe` icon resources.
const ICON_FLAGS: u16 = 0x1030;

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let icon = Path::new(&manifest_dir).join("../../packaging/windows/ecclesia-time-planner.ico");
    println!("cargo:rerun-if-changed={}", icon.display());

    let windows_msvc = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if !windows_msvc {
        return;
    }

    let ico = fs::read(&icon).unwrap_or_else(|e| panic!("reading {}: {e}", icon.display()));
    let out_dir = env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    let res = PathBuf::from(out_dir).join("ecclesia-time-planner.res");
    fs::write(&res, resource_file(&ico)).expect("writing Windows icon .res file");
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

/// Builds a Windows `.res` file holding each `.ico` entry as `RT_ICON` (1..=N)
/// and the directory table as `RT_GROUP_ICON` 1.
fn resource_file(ico: &[u8]) -> Vec<u8> {
    let word = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]);
    let dword = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().expect("four bytes"));
    assert!(
        ico.len() >= 6 && word(0) == 0 && word(2) == 1,
        "packaging/windows/ecclesia-time-planner.ico must be a valid Windows .ico file"
    );
    let count = word(4);

    let mut out = Vec::new();
    // Standard empty header record at start of every 32-bit `.res` file.
    record(&mut out, 0, 0, 0, &[]);

    let mut group = Vec::with_capacity(6 + usize::from(count) * 14);
    group.extend_from_slice(&[0, 0, 1, 0]);
    group.extend_from_slice(&count.to_le_bytes());

    for i in 0..count {
        let entry = 6 + 16 * usize::from(i);
        let size = dword(entry + 8) as usize;
        let offset = dword(entry + 12) as usize;
        let id = i + 1;
        record(
            &mut out,
            RT_ICON,
            id,
            ICON_FLAGS,
            &ico[offset..offset + size],
        );
        group.extend_from_slice(&ico[entry..entry + 12]);
        group.extend_from_slice(&id.to_le_bytes());
    }
    record(&mut out, RT_GROUP_ICON, 1, ICON_FLAGS, &group);
    out
}

/// Appends one language-neutral `.res` record padded to a 4-byte boundary.
fn record(out: &mut Vec<u8>, kind: u16, name: u16, flags: u16, data: &[u8]) {
    let ordinal = |v: u16| [0xff, 0xff, v.to_le_bytes()[0], v.to_le_bytes()[1]];
    let size = u32::try_from(data.len()).expect("icon image under 4 GB");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    out.extend_from_slice(&ordinal(kind));
    out.extend_from_slice(&ordinal(name));
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(data);
    out.resize(out.len().next_multiple_of(4), 0);
}
