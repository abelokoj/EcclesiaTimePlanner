//! Pure-Rust compiler that builds Ecclesia Time Planner's compact binary `zstd`
//! world city atlases (`.ecatlas` v1) from unpacked GeoNames data tables:
//!
//! - Part 0 (`81,943` cities & towns) -> `crates/app/assets/world_cities_part0.ecatlas`
//! - Part 1 (`5,091,658` extended places) -> `app/assets/atlas/world_cities_part1.ecatlas`
//!   (and GitHub-safe <= 40 MiB shards if needed, plus SHA-256 verification digest).
//!
//! Usage: `cargo run --release -p ecclesia-time-app --example build_world_atlas -- <raw_dir> [repo_root]`

use std::env;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

const MAGIC: &[u8; 4] = b"ECAT";
const VERSION: u8 = 1;
const PAGE_SIZE: usize = 4096;
const KEYS_BLOCK_SIZE: usize = 65536;
const GITHUB_SHARD_THRESHOLD: u64 = 48 * 1024 * 1024;
const GITHUB_SHARD_SIZE: usize = 35 * 1024 * 1024;

fn zstd_compress(data: &[u8], level: i32) -> Vec<u8> {
    zstd::bulk::compress(data, level).expect("zstd compression failed")
}

fn encode_regions(regions_json_path: &Path) -> (u32, Vec<u8>) {
    let raw = fs::read_to_string(regions_json_path).expect("read regions.json");
    let rows: Vec<Vec<String>> =
        serde_json::from_str(raw.trim_start_matches('\u{feff}')).expect("parse regions.json");
    let count = u32::try_from(rows.len()).expect("region count fits u32");
    let mut buf = Vec::with_capacity(256 * 1024);
    for row in &rows {
        let cc = row.first().map_or("", String::as_str);
        let country = row.get(1).map_or("", String::as_str);
        let state = row.get(2).map_or("", String::as_str);
        let zone = row.get(3).map_or("", String::as_str);
        for s in [cc, country, state, zone] {
            let b = s.as_bytes();
            let len = u16::try_from(b.len()).expect("region field fits u16");
            buf.extend_from_slice(&len.to_le_bytes());
            buf.extend_from_slice(b);
        }
    }
    (count, buf)
}

fn encode_page_tsv(page_path: &Path) -> (u32, Vec<u8>) {
    let text = fs::read_to_string(page_path).expect("read page tsv");
    let lines: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
    let count = u32::try_from(lines.len()).expect("page row count fits u32");
    let mut buf = Vec::with_capacity(lines.len() * 32 + 4);
    buf.extend_from_slice(&count.to_le_bytes());
    for line in lines {
        let mut parts = line.split('\t');
        let id: u32 = parts.next().unwrap_or("0").parse().unwrap_or(0);
        let name = parts.next().unwrap_or("");
        let region_idx: u16 = parts.next().unwrap_or("0").parse().unwrap_or(0);
        let lat_e4: i32 = parts.next().unwrap_or("0").parse().unwrap_or(0);
        let lon_e4: i32 = parts.next().unwrap_or("0").parse().unwrap_or(0);
        let pop: u32 = parts.next().unwrap_or("0").parse().unwrap_or(0);
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len()).expect("city name fits u16");
        buf.extend_from_slice(&id.to_le_bytes());
        buf.extend_from_slice(&region_idx.to_le_bytes());
        buf.extend_from_slice(&lat_e4.to_le_bytes());
        buf.extend_from_slice(&lon_e4.to_le_bytes());
        buf.extend_from_slice(&pop.to_le_bytes());
        buf.extend_from_slice(&name_len.to_le_bytes());
        buf.extend_from_slice(name_bytes);
    }
    (count, buf)
}

struct BuildPartSpec<'a> {
    part_id: u8,
    region_count: u32,
    regions_zstd: &'a [u8],
    areas_bin_path: &'a Path,
    keys_txt_path: &'a Path,
    pages_dir: &'a Path,
    out_path: &'a Path,
    zstd_level: i32,
}

fn build_part(spec: &BuildPartSpec<'_>) -> (u32, u64, String) {
    let BuildPartSpec {
        part_id,
        region_count,
        regions_zstd,
        areas_bin_path,
        keys_txt_path,
        pages_dir,
        out_path,
        zstd_level,
    } = *spec;
    println!("=== Building Part {part_id} -> {} ===", out_path.display());

    // 1. Area keys (raw LE u16 per row)
    let areas_raw = fs::read(areas_bin_path).expect("read areas.bin");
    let row_count = u32::try_from(areas_raw.len() / 2).expect("row count fits u32");
    assert_eq!(
        areas_raw.len(),
        (row_count as usize) * 2,
        "areas.bin length even"
    );
    let areas_zstd = zstd_compress(&areas_raw, zstd_level);
    println!(
        "  rows={row_count}, areas_zstd={:.1} KB",
        areas_zstd.len() as f64 / 1024.0
    );

    // 2. Search keys chunked in KEYS_BLOCK_SIZE-row zstd blocks
    let keys_file = File::open(keys_txt_path).expect("open keys.txt");
    let reader = BufReader::with_capacity(2 * 1024 * 1024, keys_file);
    let mut key_blocks: Vec<Vec<u8>> = Vec::new();
    let mut current_chunk = Vec::with_capacity(4 * 1024 * 1024);
    let mut chunk_rows = 0usize;
    let mut total_key_rows = 0u32;

    for line_res in reader.lines() {
        let line = line_res.expect("read key line");
        current_chunk.extend_from_slice(line.as_bytes());
        current_chunk.push(b'\n');
        chunk_rows += 1;
        total_key_rows += 1;
        if chunk_rows == KEYS_BLOCK_SIZE {
            key_blocks.push(zstd_compress(&current_chunk, zstd_level));
            current_chunk.clear();
            chunk_rows = 0;
        }
    }
    if !current_chunk.is_empty() {
        key_blocks.push(zstd_compress(&current_chunk, zstd_level));
    }
    assert_eq!(
        total_key_rows, row_count,
        "Part {part_id} keys lines ({total_key_rows}) != area_keys rows ({row_count})"
    );
    let total_keys_bytes: usize = key_blocks.iter().map(Vec::len).sum();
    println!(
        "  key_blocks={} ({:.2} MB compressed)",
        key_blocks.len(),
        total_keys_bytes as f64 / (1024.0 * 1024.0)
    );

    // 3. Record pages (4,096 rows per page, each zstd-compressed)
    let mut page_files: Vec<PathBuf> = fs::read_dir(pages_dir)
        .expect("read pages_dir")
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "tsv"))
        .collect();
    page_files.sort();

    let mut compressed_pages: Vec<Vec<u8>> = Vec::with_capacity(page_files.len());
    let mut total_page_rows = 0u32;
    for (idx, pfile) in page_files.iter().enumerate() {
        let (n, bin) = encode_page_tsv(pfile);
        total_page_rows += n;
        compressed_pages.push(zstd_compress(&bin, zstd_level));
        if (idx + 1) % 250 == 0 {
            println!("  compressed page {}/{}", idx + 1, page_files.len());
        }
    }
    assert_eq!(
        total_page_rows, row_count,
        "Part {part_id} page rows ({total_page_rows}) != row_count ({row_count})"
    );
    let total_pages_bytes: usize = compressed_pages.iter().map(Vec::len).sum();
    println!(
        "  pages={} ({:.2} MB compressed)",
        compressed_pages.len(),
        total_pages_bytes as f64 / (1024.0 * 1024.0)
    );

    // 4. Write single .ecatlas binary file + compute SHA-256
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).expect("create output parent dir");
    }
    let out_file = File::create(out_path).expect("create .ecatlas file");
    let mut writer = BufWriter::with_capacity(4 * 1024 * 1024, out_file);
    let mut hasher = Sha256::new();

    let mut write_all = |bytes: &[u8]| {
        writer.write_all(bytes).expect("write .ecatlas");
        hasher.update(bytes);
    };

    // 32-byte header
    write_all(MAGIC);
    write_all(&[VERSION, part_id]);
    write_all(&0u16.to_le_bytes());
    write_all(&row_count.to_le_bytes());
    write_all(&(PAGE_SIZE as u32).to_le_bytes());
    write_all(&region_count.to_le_bytes());
    write_all(&(compressed_pages.len() as u32).to_le_bytes());
    write_all(&(KEYS_BLOCK_SIZE as u32).to_le_bytes());
    write_all(&(key_blocks.len() as u32).to_le_bytes());

    // Section 1: Regions
    write_all(&(regions_zstd.len() as u32).to_le_bytes());
    write_all(regions_zstd);

    // Section 2: Area keys
    write_all(&(areas_zstd.len() as u32).to_le_bytes());
    write_all(&areas_zstd);

    // Section 3: Keys block table + data
    for blk in &key_blocks {
        write_all(&(blk.len() as u32).to_le_bytes());
    }
    for blk in &key_blocks {
        write_all(blk);
    }

    // Section 4: Page offset table + data
    let mut rel_offset = 0u64;
    for page in &compressed_pages {
        write_all(&rel_offset.to_le_bytes());
        write_all(&(page.len() as u32).to_le_bytes());
        rel_offset += page.len() as u64;
    }
    for page in &compressed_pages {
        write_all(page);
    }
    writer.flush().expect("flush .ecatlas");

    let final_size = fs::metadata(out_path).expect("stat .ecatlas").len();
    let digest = hex::encode(hasher.finalize());
    println!(
        "  DONE Part {part_id}: {:.2} MB ({final_size} bytes), sha256={digest}",
        final_size as f64 / (1024.0 * 1024.0)
    );
    (row_count, final_size, digest)
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let Some(raw_arg) = args.get(1) else {
        eprintln!("Usage: build_world_atlas <raw_dir> [repo_root]");
        std::process::exit(2);
    };
    let raw_dir = PathBuf::from(raw_arg);
    let repo_root = args
        .get(2)
        .map(PathBuf::from)
        .unwrap_or_else(|| env::current_dir().expect("current working directory must be readable"));

    let (region_count, regions_raw) = encode_regions(&raw_dir.join("regions.json"));
    let regions_zstd_p0 = zstd_compress(&regions_raw, 19);
    let regions_zstd_p1 = zstd_compress(&regions_raw, 15);
    println!(
        "Regions: {region_count} entries, raw={:.1} KB, zstd={:.1} KB",
        regions_raw.len() as f64 / 1024.0,
        regions_zstd_p0.len() as f64 / 1024.0
    );

    // Part 0 -> embedded directly in app assets (max zstd compression level 19 for tiny EXE/MSI)
    let p0_out = repo_root.join("crates/app/assets/world_cities_part0.ecatlas");
    let (p0_rows, p0_size, p0_sha) = build_part(&BuildPartSpec {
        part_id: 0,
        region_count,
        regions_zstd: &regions_zstd_p0,
        areas_bin_path: &raw_dir.join("part0_areas.bin"),
        keys_txt_path: &raw_dir.join("part0_keys.txt"),
        pages_dir: &raw_dir.join("part0_pages"),
        out_path: &p0_out,
        zstd_level: 19,
    });

    // Part 1 -> stored in repo under app/assets/atlas/ for on-demand download (level 15 = strong ratio, fast build)
    let atlas_dir = repo_root.join("app/assets/atlas");
    let p1_full_path = atlas_dir.join("world_cities_part1.ecatlas");
    let (p1_rows, p1_size, p1_sha) = build_part(&BuildPartSpec {
        part_id: 1,
        region_count,
        regions_zstd: &regions_zstd_p1,
        areas_bin_path: &raw_dir.join("part1_areas.bin"),
        keys_txt_path: &raw_dir.join("part1_keys.txt"),
        pages_dir: &raw_dir.join("part1_pages"),
        out_path: &p1_full_path,
        zstd_level: 15,
    });

    // If Part 1 exceeds GitHub's 50 MB soft warning threshold, split cleanly into <= 35 MiB chunks
    // so `git push` succeeds without Git LFS, and remove the unsplit single file from the repo dir.
    let mut shard_names: Vec<(String, u64, String)> = Vec::new();
    if p1_size > GITHUB_SHARD_THRESHOLD {
        println!(
            "Part 1 ({:.2} MB) > 48 MB GitHub soft cap; sharding into <= 35 MiB chunks...",
            p1_size as f64 / (1024.0 * 1024.0)
        );
        let bytes = fs::read(&p1_full_path).expect("read full part 1 for sharding");
        for (idx, chunk) in bytes.chunks(GITHUB_SHARD_SIZE).enumerate() {
            let name = format!("world_cities_part1.ecatlas.part{idx:02}");
            let shard_path = atlas_dir.join(&name);
            fs::write(&shard_path, chunk).expect("write shard");
            let shard_sha = hex::encode(Sha256::digest(chunk));
            println!(
                "  shard {name}: {:.2} MB ({} bytes), sha256={shard_sha}",
                chunk.len() as f64 / (1024.0 * 1024.0),
                chunk.len()
            );
            shard_names.push((name, chunk.len() as u64, shard_sha));
        }
        fs::remove_file(&p1_full_path).expect("remove unsplit part1 file");
    } else {
        shard_names.push((
            "world_cities_part1.ecatlas".to_owned(),
            p1_size,
            p1_sha.clone(),
        ));
    }

    println!("\n=== SUMMARY ===");
    println!("PART0_ROWS={p0_rows}");
    println!("PART0_BYTES={p0_size}");
    println!("PART0_SHA256={p0_sha}");
    println!("PART1_ROWS={p1_rows}");
    println!("PART1_BYTES={p1_size}");
    println!("PART1_SHA256={p1_sha}");
    println!("PART1_SHARDS={}", shard_names.len());
    for (name, len, sha) in &shard_names {
        println!("  SHARD {name} {len} {sha}");
    }
}
