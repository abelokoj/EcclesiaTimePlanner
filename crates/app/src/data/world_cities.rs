//! Pure-Rust offline World Cities Atlas (`.ecatlas` v1, zstd-compressed).
//!
//! - **Part 0 (built-in, embedded)**: `81,943` cities & towns worldwide (`4.39 MiB`
//!   compressed binary) covering all IANA time zones with multilingual aliases,
//!   airport codes, exact coordinates, and population ranking.
//! - **Part 1 (optional on-demand download)**: `5,091,658` smaller towns, villages,
//!   hamlets, and neighborhoods stored in the repository as 3 SHA-256-verified
//!   shards (`app/assets/atlas/world_cities_part1.ecatlas.part00..part02`) and downloaded
//!   into the app's working/data directory only when the user clicks Download.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use ecclesia_time_platform::local_app_data_dir;
use sha2::{Digest, Sha256};

use crate::persistence::is_ephemeral_test_process;

const MAGIC: &[u8; 4] = b"ECAT";
const VERSION: u8 = 1;
const MAX_CACHED_PAGES: usize = 24;

/// Embedded Part 0 binary zstd atlas (`81,943` cities & towns worldwide).
const PART0_BYTES: &[u8] = include_bytes!("../../assets/world_cities_part0.ecatlas");

/// Total number of places in built-in Part 0.
pub(crate) const PART0_PLACE_COUNT: usize = 81_943;

/// Total number of additional places in optional Part 1.
pub(crate) const PART1_PLACE_COUNT: usize = 5_091_658;

/// Expected assembled byte size of Part 1 (`82.67 MiB`).
pub(crate) const PART1_TOTAL_BYTES: u64 = 86_688_384;

/// Expected SHA-256 digest of the assembled Part 1 `.ecatlas` file.
pub(crate) const PART1_SHA256: &str =
    "74bbcdcb65ec924c3f3c3f8c84b6de44f8b0dd8bbebf93e0304b80e765fdf75e";

/// GitHub-safe <= 35 MiB shards stored in `app/assets/atlas/` in the repository.
const PART1_SHARDS: [(&str, u64, &str); 3] = [
    (
        "world_cities_part1.ecatlas.part00",
        36_700_160,
        "df53e918536c399020347815099afffe9f952bcfce70fdbe53992bd087cbf269",
    ),
    (
        "world_cities_part1.ecatlas.part01",
        36_700_160,
        "b8160b7e0ef25e36245e566825eaab613dba8ca4353fc58fac3e0a1db4a6847e",
    ),
    (
        "world_cities_part1.ecatlas.part02",
        13_288_064,
        "8ddc1103d44ada3ed26a2c6dcbeab0394702170a12e30924d03dda04b392f876",
    ),
];

/// Remote raw repository URLs tried in order when downloading Part 1 shards.
const PART1_REMOTE_BASES: [&str; 2] = [
    "https://raw.githubusercontent.com/EccleSoftLabs/EcclesiaTimePlanner/main/app/assets/atlas",
    "https://raw.githubusercontent.com/EccleSoftLabs/EcclesiaTimePlanner/ui_v3_dec_15_2026/app/assets/atlas",
];

/// Metadata for a single offline World Clock city result.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WorldCityRecord {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) region: String,
    pub(crate) zone: String,
    pub(crate) lat: f32,
    pub(crate) lon: f32,
}

/// Paginated search response returned by [`search_world_cities`].
#[derive(Debug, Clone)]
pub(crate) struct AtlasSearchResult {
    pub(crate) items: Vec<WorldCityRecord>,
    pub(crate) total: usize,
    pub(crate) has_more: bool,
}

/// Live status of the optional 5.09M-place Part 1 extended atlas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExtendedAtlasStatus {
    /// Only built-in Part 0 (`81,943` cities) is active; Part 1 can be downloaded on demand.
    NotInstalled,
    /// Download / verification is currently in progress.
    Downloading { percent: u8, detail: String },
    /// Part 1 is installed and active alongside Part 0 (`5,173,601` total places).
    Installed { path: PathBuf, places: usize },
    /// Last download or local import failed with a human-readable message.
    Error(String),
}

#[derive(Debug, Clone)]
struct RegionEntry {
    country: String,
    state: String,
    zone: String,
    folded_tokens: String,
}

impl RegionEntry {
    fn display_region(&self) -> String {
        if self.state.is_empty() || self.state.eq_ignore_ascii_case(&self.country) {
            self.country.clone()
        } else if self.country.is_empty() {
            self.state.clone()
        } else {
            format!("{}, {}", self.state, self.country)
        }
    }
}

#[derive(Debug, Clone)]
struct DecodedRow {
    id: u32,
    region_idx: u16,
    lat_e4: i32,
    lon_e4: i32,
    name: String,
}

enum AtlasBacking {
    Embedded(&'static [u8]),
    File(PathBuf),
}

struct AtlasPart {
    row_count: usize,
    page_size: usize,
    keys_block_size: usize,
    regions: Vec<RegionEntry>,
    area_keys: Vec<u16>,
    /// Pre-decompressed search keys for Part 0 (fast <3ms in-memory search);
    /// `None` for Part 1 so idle RAM stays tiny and key blocks stream on demand.
    eager_keys: Option<Vec<String>>,
    /// `(file_offset, compressed_len)` for each zstd keys block.
    keys_blocks: Vec<(u64, usize)>,
    /// `(file_offset, compressed_len)` for each 4,096-row zstd record page.
    page_entries: Vec<(u64, usize)>,
    backing: AtlasBacking,
    page_cache: Mutex<HashMap<usize, Vec<DecodedRow>>>,
}

impl AtlasPart {
    fn load_embedded(bytes: &'static [u8]) -> Result<Self, String> {
        Self::parse_header(AtlasBacking::Embedded(bytes), true)
    }

    fn load_file(path: PathBuf) -> Result<Self, String> {
        Self::parse_header(AtlasBacking::File(path), false)
    }

    fn read_slice(backing: &AtlasBacking, offset: u64, len: usize) -> Result<Vec<u8>, String> {
        match backing {
            AtlasBacking::Embedded(buf) => {
                let start = usize::try_from(offset).map_err(|_| "offset overflow")?;
                let end = start.checked_add(len).ok_or("length overflow")?;
                buf.get(start..end)
                    .map(<[u8]>::to_vec)
                    .ok_or_else(|| "unexpected EOF in embedded atlas".to_owned())
            }
            AtlasBacking::File(path) => {
                let mut f = File::open(path).map_err(|e| format!("open atlas: {e}"))?;
                f.seek(SeekFrom::Start(offset))
                    .map_err(|e| format!("seek atlas: {e}"))?;
                let mut out = vec![0u8; len];
                f.read_exact(&mut out)
                    .map_err(|e| format!("read atlas: {e}"))?;
                Ok(out)
            }
        }
    }

    fn parse_header(backing: AtlasBacking, eager_load_keys: bool) -> Result<Self, String> {
        let hdr = Self::read_slice(&backing, 0, 32)?;
        if &hdr[0..4] != MAGIC {
            return Err("Invalid atlas magic header".to_owned());
        }
        if hdr[4] != VERSION {
            return Err(format!("Unsupported atlas version {}", hdr[4]));
        }
        let row_count = u32::from_le_bytes(hdr[8..12].try_into().unwrap()) as usize;
        let page_size = u32::from_le_bytes(hdr[12..16].try_into().unwrap()) as usize;
        let region_count = u32::from_le_bytes(hdr[16..20].try_into().unwrap()) as usize;
        let page_count = u32::from_le_bytes(hdr[20..24].try_into().unwrap()) as usize;
        let keys_block_size = u32::from_le_bytes(hdr[24..28].try_into().unwrap()) as usize;
        let keys_block_count = u32::from_le_bytes(hdr[28..32].try_into().unwrap()) as usize;

        if page_size == 0 || keys_block_size == 0 {
            return Err("Invalid atlas block dimensions".to_owned());
        }

        let mut cursor = 32u64;

        // Section 1: Regions
        let reg_len_bytes = Self::read_slice(&backing, cursor, 4)?;
        let reg_zstd_len = u32::from_le_bytes(reg_len_bytes.try_into().unwrap()) as usize;
        cursor += 4;
        let reg_zstd = Self::read_slice(&backing, cursor, reg_zstd_len)?;
        cursor += reg_zstd_len as u64;
        let reg_raw = zstd::stream::decode_all(reg_zstd.as_slice())
            .map_err(|e| format!("decode regions: {e}"))?;
        let regions = decode_regions(&reg_raw, region_count)?;

        // Section 2: Area keys (u16 per row)
        let area_len_bytes = Self::read_slice(&backing, cursor, 4)?;
        let area_zstd_len = u32::from_le_bytes(area_len_bytes.try_into().unwrap()) as usize;
        cursor += 4;
        let area_zstd = Self::read_slice(&backing, cursor, area_zstd_len)?;
        cursor += area_zstd_len as u64;
        let area_raw = zstd::stream::decode_all(area_zstd.as_slice())
            .map_err(|e| format!("decode area keys: {e}"))?;
        if area_raw.len() != row_count * 2 {
            return Err("Area keys table size mismatch".to_owned());
        }
        let mut area_keys = Vec::with_capacity(row_count);
        for &pair in area_raw.as_chunks::<2>().0 {
            area_keys.push(u16::from_le_bytes(pair));
        }

        // Section 3: Keys block table + data offsets
        let kb_table_bytes = Self::read_slice(&backing, cursor, keys_block_count * 4)?;
        cursor += (keys_block_count * 4) as u64;
        let mut keys_blocks = Vec::with_capacity(keys_block_count);
        for &chunk in kb_table_bytes.as_chunks::<4>().0 {
            let blen = u32::from_le_bytes(chunk) as usize;
            keys_blocks.push((cursor, blen));
            cursor += blen as u64;
        }

        // Section 4: Page offset table
        let page_table_bytes = Self::read_slice(&backing, cursor, page_count * 12)?;
        cursor += (page_count * 12) as u64;
        let pages_data_start = cursor;
        let mut page_entries = Vec::with_capacity(page_count);
        for chunk in page_table_bytes.as_chunks::<12>().0 {
            let rel_off = u64::from_le_bytes(chunk[0..8].try_into().unwrap());
            let clen = u32::from_le_bytes(chunk[8..12].try_into().unwrap()) as usize;
            page_entries.push((pages_data_start + rel_off, clen));
        }

        // Eagerly decode search keys for Part 0 (81,943 rows, fast in-memory scan).
        let eager_keys = if eager_load_keys {
            let mut all_keys = Vec::with_capacity(keys_blocks.len());
            for &(off, len) in &keys_blocks {
                let comp = Self::read_slice(&backing, off, len)?;
                let raw = zstd::stream::decode_all(comp.as_slice())
                    .map_err(|e| format!("decode keys block: {e}"))?;
                let txt = String::from_utf8(raw).map_err(|e| format!("utf8 keys: {e}"))?;
                all_keys.push(txt);
            }
            Some(all_keys)
        } else {
            None
        };

        Ok(Self {
            row_count,
            page_size,
            keys_block_size,
            regions,
            area_keys,
            eager_keys,
            keys_blocks,
            page_entries,
            backing,
            page_cache: Mutex::new(HashMap::new()),
        })
    }

    fn region_filter_mask(&self, area_terms: &[String]) -> Option<Vec<bool>> {
        if area_terms.is_empty() {
            return None;
        }
        let mut mask = vec![false; self.regions.len()];
        for (idx, reg) in self.regions.iter().enumerate() {
            if area_terms
                .iter()
                .all(|term| reg.folded_tokens.contains(term.as_str()))
            {
                mask[idx] = true;
            }
        }
        Some(mask)
    }

    fn rank_rows(
        &self,
        needle: &str,
        area_terms: &[String],
        max_per_bucket: usize,
    ) -> ([Vec<usize>; 5], usize) {
        let mut buckets: [Vec<usize>; 5] = Default::default();
        let mut total_hits = 0usize;

        let region_mask = self.region_filter_mask(area_terms);
        if let Some(ref mask) = region_mask
            && !mask.iter().any(|&ok| ok)
        {
            return (buckets, 0);
        }

        let needle_bytes = needle.as_bytes();
        let needle_len = needle_bytes.len();

        let mut scan_block = |block_idx: usize, block_text: &str| {
            let base_row = block_idx * self.keys_block_size;
            for (local_i, line) in block_text.split('\n').enumerate() {
                if line.is_empty() {
                    continue;
                }
                let row_idx = base_row + local_i;
                if row_idx >= self.row_count {
                    break;
                }
                if let Some(ref mask) = region_mask {
                    let r_idx = usize::from(self.area_keys[row_idx]);
                    if !mask.get(r_idx).copied().unwrap_or(false) {
                        continue;
                    }
                }
                // Fast byte substring pre-check before splitting aliases
                let Some(pos) = find_subslice(line.as_bytes(), needle_bytes) else {
                    continue;
                };
                total_hits += 1;

                // Classify match rank:
                // 0: primary name exact
                // 1: primary name prefix
                // 2: alternate name exact
                // 3: alternate name prefix
                // 4: substring anywhere
                let primary_end = line.find('|').unwrap_or(line.len());
                let bucket = if pos == 0 {
                    if primary_end == needle_len { 0 } else { 1 }
                } else {
                    let mut best = 4usize;
                    for alt in line.split('|').skip(1) {
                        if alt == needle {
                            best = 2;
                            break;
                        }
                        if alt.starts_with(needle) && best > 3 {
                            best = 3;
                        }
                    }
                    best
                };

                if buckets[bucket].len() < max_per_bucket {
                    buckets[bucket].push(row_idx);
                }
            }
        };

        if let Some(ref eager) = self.eager_keys {
            for (blk_idx, text) in eager.iter().enumerate() {
                scan_block(blk_idx, text);
            }
        } else {
            // Stream-scan Part 1 blocks directly from disk without retaining all 5.1M keys in RAM
            let Ok(mut f) = (match &self.backing {
                AtlasBacking::File(p) => File::open(p),
                AtlasBacking::Embedded(_) => unreachable!(),
            }) else {
                return (buckets, 0);
            };
            for (blk_idx, &(off, len)) in self.keys_blocks.iter().enumerate() {
                if f.seek(SeekFrom::Start(off)).is_err() {
                    break;
                }
                let mut comp = vec![0u8; len];
                if f.read_exact(&mut comp).is_err() {
                    break;
                }
                let Ok(raw) = zstd::stream::decode_all(comp.as_slice()) else {
                    continue;
                };
                if let Ok(text) = String::from_utf8(raw) {
                    scan_block(blk_idx, &text);
                }
            }
        }

        (buckets, total_hits)
    }

    fn decode_row(&self, row_idx: usize) -> Option<WorldCityRecord> {
        let page_idx = row_idx / self.page_size;
        let offset_in_page = row_idx % self.page_size;

        if let Ok(cache) = self.page_cache.lock()
            && let Some(rows) = cache.get(&page_idx)
        {
            return rows.get(offset_in_page).map(|r| self.materialize_record(r));
        }

        let &(off, len) = self.page_entries.get(page_idx)?;
        let comp = Self::read_slice(&self.backing, off, len).ok()?;
        let raw = zstd::stream::decode_all(comp.as_slice()).ok()?;
        let rows = decode_page_records(&raw).ok()?;
        let rec = rows.get(offset_in_page).map(|r| self.materialize_record(r));

        if let Ok(mut cache) = self.page_cache.lock() {
            if cache.len() >= MAX_CACHED_PAGES
                && let Some(&evict) = cache.keys().next()
            {
                cache.remove(&evict);
            }
            cache.insert(page_idx, rows);
        }
        rec
    }

    fn materialize_record(&self, row: &DecodedRow) -> WorldCityRecord {
        let reg = self.regions.get(usize::from(row.region_idx));
        let (region, zone) = reg.map_or_else(
            || (String::new(), "UTC".to_owned()),
            |r| (r.display_region(), r.zone.clone()),
        );
        WorldCityRecord {
            id: row.id.to_string(),
            name: row.name.clone(),
            region,
            zone,
            lat: (row.lat_e4 as f32) / 10_000.0,
            lon: (row.lon_e4 as f32) / 10_000.0,
        }
    }

    fn top_cities(&self, limit: usize) -> Vec<WorldCityRecord> {
        let count = limit.min(self.row_count);
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            if let Some(rec) = self.decode_row(i) {
                out.push(rec);
            }
        }
        out
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if needle.len() > haystack.len() {
        return None;
    }
    let first = needle[0];
    let mut start = 0;
    let limit = haystack.len() - needle.len();
    while start <= limit {
        let rel = haystack[start..=limit].iter().position(|&b| b == first)?;
        let pos = start + rel;
        if &haystack[pos..pos + needle.len()] == needle {
            return Some(pos);
        }
        start = pos + 1;
    }
    None
}

fn decode_regions(raw: &[u8], count: usize) -> Result<Vec<RegionEntry>, String> {
    let mut cursor = 0usize;
    let mut out = Vec::with_capacity(count);
    let read_str = |buf: &[u8], pos: &mut usize| -> Result<String, String> {
        if *pos + 2 > buf.len() {
            return Err("truncated region string length".to_owned());
        }
        let len = u16::from_le_bytes([buf[*pos], buf[*pos + 1]]) as usize;
        *pos += 2;
        if *pos + len > buf.len() {
            return Err("truncated region string body".to_owned());
        }
        let s = std::str::from_utf8(&buf[*pos..*pos + len])
            .map_err(|e| format!("utf8 region: {e}"))?
            .to_owned();
        *pos += len;
        Ok(s)
    };
    for _ in 0..count {
        let cc = read_str(raw, &mut cursor)?;
        let country = read_str(raw, &mut cursor)?;
        let state = read_str(raw, &mut cursor)?;
        let zone = read_str(raw, &mut cursor)?;
        let folded_tokens = format!(
            "{} {} {} {}",
            fold_key(&cc),
            fold_key(&country),
            fold_key(&state),
            fold_key(&zone)
        );
        out.push(RegionEntry {
            country,
            state,
            zone,
            folded_tokens,
        });
    }
    Ok(out)
}

fn decode_page_records(raw: &[u8]) -> Result<Vec<DecodedRow>, String> {
    if raw.len() < 4 {
        return Err("truncated page header".to_owned());
    }
    let count = u32::from_le_bytes(raw[0..4].try_into().unwrap()) as usize;
    let mut cursor = 4usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if cursor + 20 > raw.len() {
            return Err("truncated page row header".to_owned());
        }
        let id = u32::from_le_bytes(raw[cursor..cursor + 4].try_into().unwrap());
        let region_idx = u16::from_le_bytes(raw[cursor + 4..cursor + 6].try_into().unwrap());
        let lat_e4 = i32::from_le_bytes(raw[cursor + 6..cursor + 10].try_into().unwrap());
        let lon_e4 = i32::from_le_bytes(raw[cursor + 10..cursor + 14].try_into().unwrap());
        let _pop = u32::from_le_bytes(raw[cursor + 14..cursor + 18].try_into().unwrap());
        let name_len =
            u16::from_le_bytes(raw[cursor + 18..cursor + 20].try_into().unwrap()) as usize;
        cursor += 20;
        if cursor + name_len > raw.len() {
            return Err("truncated page row name".to_owned());
        }
        let name = std::str::from_utf8(&raw[cursor..cursor + name_len])
            .map_err(|e| format!("utf8 city name: {e}"))?
            .to_owned();
        cursor += name_len;
        out.push(DecodedRow {
            id,
            region_idx,
            lat_e4,
            lon_e4,
            name,
        });
    }
    Ok(out)
}

/// Folds text to lowercase ASCII alphanumeric for diacritic-insensitive matching.
fn fold_key(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let mapped = match ch {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã'
            | 'Å' | 'Ā' | 'Ă' | 'Ą' => 'a',
            'ç' | 'ć' | 'č' | 'ĉ' | 'ċ' | 'Ç' | 'Ć' | 'Č' | 'Ĉ' | 'Ċ' => 'c',
            'ď' | 'đ' | 'Ď' | 'Đ' => 'd',
            'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'É' | 'È' | 'Ê' | 'Ë' | 'Ē'
            | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => 'e',
            'ğ' | 'ĝ' | 'ġ' | 'ģ' | 'Ğ' | 'Ĝ' | 'Ġ' | 'Ģ' => 'g',
            'í' | 'ì' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' | 'Í' | 'Ì' | 'Î' | 'Ï' | 'Ĩ'
            | 'Ī' | 'Ĭ' | 'Į' | 'İ' => 'i',
            'ł' | 'ĺ' | 'ļ' | 'ľ' | 'Ł' | 'Ĺ' | 'Ļ' | 'Ľ' => 'l',
            'ñ' | 'ń' | 'ņ' | 'ň' | 'Ñ' | 'Ń' | 'Ņ' | 'Ň' => 'n',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ'
            | 'Ø' | 'Ō' | 'Ŏ' | 'Ő' => 'o',
            'ř' | 'ŕ' | 'ŗ' | 'Ř' | 'Ŕ' | 'Ŗ' => 'r',
            'ś' | 'š' | 'ş' | 'ŝ' | 'ș' | 'Ś' | 'Š' | 'Ş' | 'Ŝ' | 'Ș' => 's',
            'ť' | 'ţ' | 'ț' | 'Ť' | 'Ţ' | 'Ț' => 't',
            'ú' | 'ù' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'Ú' | 'Ù' | 'Û' | 'Ü'
            | 'Ũ' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' => 'u',
            'ý' | 'ÿ' | 'ŷ' | 'Ý' | 'Ÿ' | 'Ŷ' => 'y',
            'ź' | 'ż' | 'ž' | 'Ź' | 'Ż' | 'Ž' => 'z',
            other => other,
        };
        for lc in mapped.to_lowercase() {
            if lc.is_alphanumeric() {
                out.push(lc);
            }
        }
    }
    out
}

static PART0: OnceLock<AtlasPart> = OnceLock::new();
static PART1: Mutex<Option<AtlasPart>> = Mutex::new(None);
static PART1_PROBED: Mutex<bool> = Mutex::new(false);

fn part0() -> &'static AtlasPart {
    PART0.get_or_init(|| {
        AtlasPart::load_embedded(PART0_BYTES)
            .expect("embedded world_cities_part0.ecatlas must decode cleanly")
    })
}

/// Candidate locations for an installed Part 1 `.ecatlas` file in priority order:
/// 1. App working / executable directory (`<exe_dir>/world_cities_part1.ecatlas` or `atlas/...`)
/// 2. Per-user local app data directory (`%LOCALAPPDATA%/EcclesiaTimePlanner/atlas/world_cities_part1.ecatlas`)
fn candidate_part1_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if !is_ephemeral_test_process() {
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            paths.push(dir.join("atlas").join("world_cities_part1.ecatlas"));
            paths.push(dir.join("world_cities_part1.ecatlas"));
        }
        if let Some(data_dir) = local_app_data_dir() {
            paths.push(data_dir.join("atlas").join("world_cities_part1.ecatlas"));
        }
    }
    paths
}

/// Resolves the target path where Part 1 should be saved when downloaded.
///
/// Prefers `<exe_dir>/atlas/world_cities_part1.ecatlas` when the app's working directory
/// is writable (portable / user-scope install), and falls back cleanly to
/// `%LOCALAPPDATA%/EcclesiaTimePlanner/atlas/world_cities_part1.ecatlas` (e.g. Program Files).
pub(crate) fn part1_target_path() -> Result<PathBuf, String> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let atlas_dir = dir.join("atlas");
        if fs::create_dir_all(&atlas_dir).is_ok() {
            let probe = atlas_dir.join(".write-probe");
            if fs::write(&probe, b"ok").is_ok() {
                let _ = fs::remove_file(&probe);
                return Ok(atlas_dir.join("world_cities_part1.ecatlas"));
            }
        }
    }
    let data_dir = local_app_data_dir()
        .ok_or_else(|| "Could not locate a writable application directory.".to_owned())?;
    let atlas_dir = data_dir.join("atlas");
    fs::create_dir_all(&atlas_dir).map_err(|e| format!("create atlas directory: {e}"))?;
    Ok(atlas_dir.join("world_cities_part1.ecatlas"))
}

/// Checks for local repository / bundled shards next to the workspace or executable
/// so offline or developer runs can assemble Part 1 directly from disk without network.
fn find_local_part1_shards_dir() -> Option<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push(dir.join("app").join("assets").join("atlas"));
        dirs.push(dir.join("assets").join("atlas"));
        dirs.push(dir.join("atlas"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("app").join("assets").join("atlas"));
        dirs.push(cwd.join("assets").join("atlas"));
        if let Some(parent) = cwd.parent() {
            dirs.push(parent.join("app").join("assets").join("atlas"));
            dirs.push(parent.join("assets").join("atlas"));
        }
    }
    dirs.into_iter().find(|dir| {
        PART1_SHARDS
            .iter()
            .all(|(name, len, _)| fs::metadata(dir.join(name)).is_ok_and(|m| m.len() == *len))
    })
}

/// Lazily probes disk once and loads Part 1 if already downloaded in the app directory.
pub(crate) fn ensure_part1_probed() {
    let Ok(mut probed) = PART1_PROBED.lock() else {
        return;
    };
    if *probed {
        return;
    }
    *probed = true;
    for path in candidate_part1_paths() {
        if path.is_file()
            && let Ok(part) = AtlasPart::load_file(path)
            && let Ok(mut guard) = PART1.lock()
        {
            *guard = Some(part);
            break;
        }
    }
}

/// Returns whether the optional 5.09M-place Part 1 atlas is currently loaded.
#[must_use]
pub(crate) fn is_part1_loaded() -> bool {
    ensure_part1_probed();
    PART1.lock().is_ok_and(|g| g.is_some())
}

/// Returns the installed path of Part 1 if loaded.
#[must_use]
pub(crate) fn part1_installed_path() -> Option<PathBuf> {
    ensure_part1_probed();
    let guard = PART1.lock().ok()?;
    match guard.as_ref().map(|p| &p.backing) {
        Some(AtlasBacking::File(path)) => Some(path.clone()),
        _ => None,
    }
}

/// Returns total offline places currently searchable (`81,943` or `5,173,601`).
#[must_use]
pub(crate) fn available_place_count() -> usize {
    ensure_part1_probed();
    let p0 = part0().row_count;
    let p1 = PART1
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|p| p.row_count))
        .unwrap_or(0);
    p0 + p1
}

/// Formats an integer place count with thousands separators (e.g. `81943` -> `"81,943"`).
#[must_use]
pub(crate) fn format_place_count(n: usize) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Searches built-in Part 0 (`81,943` cities) and, when installed, Part 1 (`5,091,658` places).
///
/// Supports comma-separated region narrowing (`"paris, tx"`, `"lagos, nigeria"`),
/// diacritic-insensitive matching, alternate names, and IATA airport codes.
#[must_use]
pub(crate) fn search_world_cities(query: &str, limit: usize) -> AtlasSearchResult {
    if limit == 0 {
        return AtlasSearchResult {
            items: Vec::new(),
            total: 0,
            has_more: false,
        };
    }

    let p0 = part0();
    let trimmed = query.trim();
    if trimmed.is_empty() {
        let items = p0.top_cities(limit);
        let total = available_place_count();
        return AtlasSearchResult {
            has_more: total > items.len(),
            total,
            items,
        };
    }

    // Parse optional comma-separated region filters ("Paris, Texas" -> needle="paris", areas=["texas"])
    let mut parts = trimmed.split(',');
    let main_raw = parts.next().unwrap_or("").trim();
    let needle = fold_key(main_raw);
    let area_terms: Vec<String> = parts
        .flat_map(|seg| seg.split_whitespace())
        .map(fold_key)
        .filter(|s| !s.is_empty())
        .collect();

    if needle.is_empty() {
        let items = p0.top_cities(limit);
        return AtlasSearchResult {
            has_more: p0.row_count > items.len(),
            total: p0.row_count,
            items,
        };
    }

    let mut items = Vec::with_capacity(limit);
    let mut seen_ids: HashSet<String> = HashSet::new();

    // 1. Search built-in Part 0 (81,943 cities & towns, <3ms)
    let (p0_buckets, p0_hits) = p0.rank_rows(&needle, &area_terms, limit.saturating_add(16));
    let mut total_hits = p0_hits;

    for bucket in &p0_buckets {
        for &row_idx in bucket {
            if items.len() >= limit {
                break;
            }
            if let Some(rec) = p0.decode_row(row_idx)
                && seen_ids.insert(rec.id.clone())
            {
                items.push(rec);
            }
        }
        if items.len() >= limit {
            break;
        }
    }

    // 2. If Part 1 is installed and query has >= 2 chars, also search the 5.09M extended places
    //    when Part 0 did not already saturate `limit` (or user asked for more via "Show more").
    ensure_part1_probed();
    if needle.len() >= 2
        && items.len() < limit
        && let Ok(guard) = PART1.lock()
        && let Some(p1) = guard.as_ref()
    {
        let remaining_cap = limit - items.len();
        let (p1_buckets, p1_hits) = p1.rank_rows(&needle, &area_terms, remaining_cap + 16);
        total_hits += p1_hits;
        for bucket in &p1_buckets {
            for &row_idx in bucket {
                if items.len() >= limit {
                    break;
                }
                if let Some(rec) = p1.decode_row(row_idx)
                    && seen_ids.insert(rec.id.clone())
                {
                    items.push(rec);
                }
            }
            if items.len() >= limit {
                break;
            }
        }
    }

    let has_more = total_hits > items.len();
    AtlasSearchResult {
        items,
        total: total_hits,
        has_more,
    }
}

/// Downloads (or assembles from local repo shards if present) the 5.09M-place Part 1
/// `.ecatlas` file into the app's working directory with full SHA-256 verification.
pub(crate) fn download_part1_atlas<F>(mut on_progress: F) -> Result<PathBuf, String>
where
    F: FnMut(u8, String),
{
    let dest = part1_target_path()?;
    let tmp = dest.with_extension("ecatlas.tmp");
    let local_shards = find_local_part1_shards_dir();

    let mut out_file =
        File::create(&tmp).map_err(|e| format!("Could not create temp atlas file: {e}"))?;
    let mut full_hasher = Sha256::new();
    let mut total_written = 0u64;

    let result: Result<(), String> = (|| {
        for (idx, &(shard_name, expected_len, expected_sha)) in PART1_SHARDS.iter().enumerate() {
            let shard_num = idx + 1;
            let shard_total = PART1_SHARDS.len();
            let mut shard_hasher = Sha256::new();
            let mut shard_written = 0u64;

            if let Some(ref dir) = local_shards {
                on_progress(
                    ((total_written * 100) / PART1_TOTAL_BYTES).min(99) as u8,
                    format!("Installing local shard {shard_num}/{shard_total}..."),
                );
                let mut f = File::open(dir.join(shard_name))
                    .map_err(|e| format!("Read local shard {shard_name}: {e}"))?;
                let mut buf = vec![0u8; 256 * 1024];
                loop {
                    let n = f
                        .read(&mut buf)
                        .map_err(|e| format!("Read error on {shard_name}: {e}"))?;
                    if n == 0 {
                        break;
                    }
                    out_file
                        .write_all(&buf[..n])
                        .map_err(|e| format!("Write error: {e}"))?;
                    shard_hasher.update(&buf[..n]);
                    full_hasher.update(&buf[..n]);
                    shard_written += n as u64;
                    total_written += n as u64;
                }
            } else {
                on_progress(
                    ((total_written * 100) / PART1_TOTAL_BYTES).min(99) as u8,
                    format!("Downloading shard {shard_num}/{shard_total}..."),
                );
                let mut response = None;
                let mut last_err = String::new();
                for base in PART1_REMOTE_BASES {
                    let url = format!("{base}/{shard_name}");
                    match ureq::get(&url).call() {
                        Ok(resp) => {
                            response = Some(resp);
                            break;
                        }
                        Err(e) => {
                            last_err = format!("{e}");
                        }
                    }
                }
                let resp = response.ok_or_else(|| {
                    format!(
                        "Could not download {shard_name} (check your internet connection): {last_err}"
                    )
                })?;
                let mut reader = resp.into_body().into_reader();
                let mut buf = vec![0u8; 128 * 1024];
                let mut last_pct = ((total_written * 100) / PART1_TOTAL_BYTES).min(99) as u8;
                loop {
                    let n = reader
                        .read(&mut buf)
                        .map_err(|e| format!("Network read error on {shard_name}: {e}"))?;
                    if n == 0 {
                        break;
                    }
                    out_file
                        .write_all(&buf[..n])
                        .map_err(|e| format!("Disk write error: {e}"))?;
                    shard_hasher.update(&buf[..n]);
                    full_hasher.update(&buf[..n]);
                    shard_written += n as u64;
                    total_written += n as u64;
                    let pct = ((total_written * 100) / PART1_TOTAL_BYTES).min(99) as u8;
                    if pct != last_pct {
                        last_pct = pct;
                        on_progress(
                            pct,
                            format!(
                                "Downloading shard {shard_num}/{shard_total} ({pct}% | {:.1} / {:.1} MB)",
                                total_written as f64 / (1024.0 * 1024.0),
                                PART1_TOTAL_BYTES as f64 / (1024.0 * 1024.0)
                            ),
                        );
                    }
                }
            }

            if shard_written != expected_len {
                return Err(format!(
                    "Size mismatch on {shard_name}: got {shard_written}, expected {expected_len}"
                ));
            }
            let actual_shard_sha = hex::encode(shard_hasher.finalize());
            if actual_shard_sha != expected_sha {
                return Err(format!("Checksum mismatch on {shard_name}"));
            }
        }

        out_file
            .flush()
            .map_err(|e| format!("Flush atlas file: {e}"))?;
        drop(out_file);

        on_progress(99, "Verifying SHA-256 checksum...".to_owned());
        let actual_full_sha = hex::encode(full_hasher.finalize());
        if actual_full_sha != PART1_SHA256 {
            return Err("Assembled extended atlas failed SHA-256 verification.".to_owned());
        }

        if dest.exists() {
            let _ = fs::remove_file(&dest);
        }
        fs::rename(&tmp, &dest).map_err(|e| format!("Finalize atlas file: {e}"))?;

        let loaded = AtlasPart::load_file(dest.clone())?;
        if let Ok(mut guard) = PART1.lock() {
            *guard = Some(loaded);
        }
        if let Ok(mut probed) = PART1_PROBED.lock() {
            *probed = true;
        }
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map(|()| dest)
}

/// Verifies and installs a user-selected local `.ecatlas` file into the app directory.
pub(crate) fn install_part1_from_file(src: &Path) -> Result<PathBuf, String> {
    let mut f = File::open(src).map_err(|e| format!("Open file: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("Read file: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    if size != PART1_TOTAL_BYTES || hex::encode(hasher.finalize()) != PART1_SHA256 {
        return Err(
            "Selected file is not a valid verified Ecclesia Part 1 extended atlas.".to_owned(),
        );
    }
    let dest = part1_target_path()?;
    if src != dest {
        fs::copy(src, &dest).map_err(|e| format!("Copy atlas into app directory: {e}"))?;
    }
    let loaded = AtlasPart::load_file(dest.clone())?;
    if let Ok(mut guard) = PART1.lock() {
        *guard = Some(loaded);
    }
    if let Ok(mut probed) = PART1_PROBED.lock() {
        *probed = true;
    }
    Ok(dest)
}

/// Removes an installed Part 1 extended atlas from disk and unloads it from memory.
pub(crate) fn remove_part1_atlas() -> Result<(), String> {
    let path = part1_installed_path();
    if let Ok(mut guard) = PART1.lock() {
        *guard = None;
    }
    if let Some(p) = path
        && p.exists()
    {
        fs::remove_file(&p).map_err(|e| format!("Remove extended atlas: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{PART0_PLACE_COUNT, available_place_count, search_world_cities};

    #[test]
    fn embedded_part0_loads_all_81943_cities_with_valid_coords() {
        assert_eq!(available_place_count(), PART0_PLACE_COUNT);
        let top = search_world_cities("", 20);
        assert_eq!(top.items.len(), 20);
        assert_eq!(top.total, PART0_PLACE_COUNT);
        assert!(top.has_more);
        for city in &top.items {
            assert!(!city.id.is_empty());
            assert!(!city.name.is_empty());
            assert!(!city.zone.is_empty());
            assert!((-90.0..=90.0).contains(&city.lat));
            assert!((-180.0..=180.0).contains(&city.lon));
        }
    }

    #[test]
    fn search_handles_diacritics_aliases_and_comma_region_narrowing() {
        let tokyo = search_world_cities("tokyo", 5);
        assert_eq!(tokyo.items.first().map(|c| c.name.as_str()), Some("Tokyo"));

        let sao = search_world_cities("sao paulo", 5);
        assert!(sao.items.iter().any(|c| c.zone == "America/Sao_Paulo"));

        let paris_tx = search_world_cities("paris, texas", 5);
        assert!(
            paris_tx
                .items
                .iter()
                .any(|c| c.name == "Paris" && c.region.contains("Texas"))
        );

        let lagos = search_world_cities("lagos, nigeria", 5);
        assert!(lagos.items.iter().any(|c| c.zone == "Africa/Lagos"));

        let empty_lim = search_world_cities("london", 0);
        assert!(empty_lim.items.is_empty());
    }
}
