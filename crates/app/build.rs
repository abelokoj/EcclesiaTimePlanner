//! Embeds the default World Clock (Numbered) app icon
//! (`platforms/windows/ecclesia-time-planner.ico`) into the Windows executable
//! as `RT_GROUP_ICON` 1 so Windows Explorer, Start Menu / Taskbar shortcuts,
//! and NSH's native window class (`LoadIconW(.., 1)`) display it automatically.
//!
//! Pure-Rust `.res` writer (no external `rc.exe` needed during plain `cargo build`),
//! following EcclesiaPDF's build-script architecture.

use std::path::{Path, PathBuf};
use std::{env, fs};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
/// `MOVEABLE | PURE | DISCARDABLE`, matching `rc.exe` icon resources.
const ICON_FLAGS: u16 = 0x1030;
/// `MOVEABLE | PURE`, matching `rc.exe` version resources.
const VERSION_FLAGS: u16 = 0x0030;

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let icon = Path::new(&manifest_dir).join("../../platforms/windows/ecclesia-time-planner.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");

    let windows_msvc = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if !windows_msvc {
        return;
    }

    let ico = fs::read(&icon).unwrap_or_else(|e| panic!("reading {}: {e}", icon.display()));
    let pkg_ver = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_owned());
    let out_dir = env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    let res = PathBuf::from(out_dir).join("ecclesia-time-planner.res");
    fs::write(&res, resource_file(&ico, &pkg_ver)).expect("writing Windows .res file");
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

/// Builds a Windows `.res` file holding each `.ico` entry as `RT_ICON` (1..=N),
/// the directory table as `RT_GROUP_ICON` 1, and `VS_VERSIONINFO` as `RT_VERSION` 1.
fn resource_file(ico: &[u8], pkg_ver: &str) -> Vec<u8> {
    let word = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]);
    let dword = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().expect("four bytes"));
    assert!(
        ico.len() >= 6 && word(0) == 0 && word(2) == 1,
        "platforms/windows/ecclesia-time-planner.ico must be a valid Windows .ico file"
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
    record(
        &mut out,
        RT_VERSION,
        1,
        VERSION_FLAGS,
        &version_info_resource(pkg_ver),
    );
    out
}

/// Builds a Win32 `VS_VERSIONINFO` payload identifying `Ecclesia Software Labs`.
fn version_info_resource(pkg_ver: &str) -> Vec<u8> {
    let mut parts = pkg_ver.split('.').map(|s| s.parse::<u16>().unwrap_or(0));
    let major = parts.next().unwrap_or(0);
    let minor = parts.next().unwrap_or(1);
    let patch = parts.next().unwrap_or(0);
    let ver_str = format!("{major}.{minor}.{patch}.0");

    let mut fixed = Vec::with_capacity(52);
    for w in [
        0xFEEF_04BDu32,
        0x0001_0000,
        (u32::from(major) << 16) | u32::from(minor),
        u32::from(patch) << 16,
        (u32::from(major) << 16) | u32::from(minor),
        u32::from(patch) << 16,
        0x0000_003F,
        0,
        0x0004_0004,
        0x0000_0001,
        0,
        0,
        0,
    ] {
        fixed.extend_from_slice(&w.to_le_bytes());
    }

    let entries = [
        ("CompanyName", "Ecclesia Software Labs"),
        ("FileDescription", "Ecclesia Time Planner"),
        ("FileVersion", ver_str.as_str()),
        ("InternalName", "ecclesia-time-planner"),
        (
            "LegalCopyright",
            "Copyright (c) 2026 Ecclesia Software Labs",
        ),
        ("OriginalFilename", "ecclesia-time-planner.exe"),
        ("ProductName", "Ecclesia Time Planner"),
        ("ProductVersion", ver_str.as_str()),
    ];
    let string_children: Vec<Vec<u8>> = entries
        .iter()
        .map(|(k, v)| {
            let val_utf16 = utf16z(v);
            let words = u16::try_from(val_utf16.len() / 2).expect("string fits u16");
            ver_node(k, 1, words, &val_utf16, &[])
        })
        .collect();
    let string_table = ver_node("040904b0", 1, 0, &[], &string_children);
    let string_file_info = ver_node("StringFileInfo", 1, 0, &[], &[string_table]);

    let translation = ver_node("Translation", 0, 4, &[0x09, 0x04, 0xB0, 0x04], &[]);
    let var_file_info = ver_node("VarFileInfo", 1, 0, &[], &[translation]);

    ver_node(
        "VS_VERSION_INFO",
        0,
        52,
        &fixed,
        &[string_file_info, var_file_info],
    )
}

fn utf16z(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity((s.len() + 1) * 2);
    for u in s.encode_utf16().chain(std::iter::once(0)) {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

fn ver_node(
    key: &str,
    w_type: u16,
    w_value_len: u16,
    value: &[u8],
    children: &[Vec<u8>],
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&w_value_len.to_le_bytes());
    out.extend_from_slice(&w_type.to_le_bytes());
    out.extend_from_slice(&utf16z(key));
    out.resize(out.len().next_multiple_of(4), 0);
    out.extend_from_slice(value);
    for child in children {
        out.resize(out.len().next_multiple_of(4), 0);
        out.extend_from_slice(child);
    }
    let len = u16::try_from(out.len()).expect("VS_VERSIONINFO node fits u16");
    out[0..2].copy_from_slice(&len.to_le_bytes());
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
