//! Pure-Rust dynamic date (`Month` + `Day`) app icon compositor.
//!
//! Renders the live current local date onto both the default World Clock icon
//! (`WorldClockNumbered`, stamping `JAN`..`DEC` and `1`..`31` in any of the 3
//! [`WorldClockDateStyle`] aperture styles) and all 4 Day Planner app icons
//! (`DayPlannerNumbered`, `DayPlannerSatinSquircle`, `DayPlannerFloating3d`, and
//! `DayPlannerHorological`, stamping `1`..`31`) at runtime without external
//! image-processing runtimes:
//! - Decodes the bundled 256x256 blank-aperture RGBA template PNG once per icon/style.
//! - Composites anti-aliased bold geometric glyphs from the bundled grayscale alpha
//!   atlases (`digits_atlas.png` and `alnum_atlas.png`).
//! - Produces crisp premultiplied area-averaged 192x192 PNG tiles, 7-frame Windows
//!   `.ico` files (`16..=256` px), and 512x512 macOS PNG icons.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Mutex, OnceLock};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;

use crate::app_icon::{AppIconId, WorldClockDateStyle};

const BASE_DIM: u32 = 256;
const ATLAS_CELL_W: u32 = 64;
const ATLAS_CELL_H: u32 = 96;
const DIGITS_ATLAS_W: u32 = ATLAS_CELL_W * 10;
const ALNUM_CELL_COUNT: u32 = 36;
const ALNUM_ATLAS_W: u32 = ATLAS_CELL_W * ALNUM_CELL_COUNT;
const DIGIT_ADVANCE: f32 = 48.0;
const TWO_DIGIT_TRACK: f32 = -5.0;
const MONTH_TEXT_TRACK: f32 = -1.5;
const WORLD_CLOCK_DAY_TRACK: f32 = -4.5;

/// Per-glyph horizontal advances in atlas pixels for `"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"`.
const ALNUM_ADVANCES: [f32; 36] = [
    48.0, 48.0, 48.0, 48.0, 48.0, 48.0, 48.0, 48.0, 48.0, 48.0, 60.0, 60.0, 60.0, 60.0, 56.0, 52.0,
    65.0, 60.0, 26.0, 48.0, 60.0, 52.0, 69.0, 60.0, 65.0, 56.0, 65.0, 60.0, 56.0, 52.0, 60.0, 56.0,
    78.0, 56.0, 56.0, 52.0,
];

const MONTH_ABBRS: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];

const DIGITS_ATLAS_PNG: &[u8] = include_bytes!("../assets/icons/day_base/digits_atlas.png");
const ALNUM_ATLAS_PNG: &[u8] = include_bytes!("../assets/icons/day_base/alnum_atlas.png");

const BASE_NUMBERED_PNG: &[u8] =
    include_bytes!("../assets/icons/day_base/day-planner-numbered.png");
const BASE_SATIN_SQUIRCLE_PNG: &[u8] =
    include_bytes!("../assets/icons/day_base/day-planner-satin-squircle.png");
const BASE_FLOATING_3D_PNG: &[u8] =
    include_bytes!("../assets/icons/day_base/day-planner-floating-3d.png");
const BASE_HOROLOGICAL_PNG: &[u8] =
    include_bytes!("../assets/icons/day_base/day-planner-horological.png");

const BASE_WC_OPT1_PNG: &[u8] =
    include_bytes!("../assets/icons/day_base/world-clock-opt1-crimson-ivory.png");
const BASE_WC_OPT2_PNG: &[u8] =
    include_bytes!("../assets/icons/day_base/world-clock-opt2-obsidian-gold.png");
const BASE_WC_OPT3_PNG: &[u8] =
    include_bytes!("../assets/icons/day_base/world-clock-opt3-porcelain-ivory.png");

/// Layout & ink specification for a dynamic Day Planner icon in 256x256 space.
#[derive(Debug, Clone, Copy)]
struct DayIconSpec {
    slot: usize,
    base_png: &'static [u8],
    rect: (f32, f32, f32, f32),
    ink_rgb: [u8; 3],
}

/// Layout & ink specification for a dynamic World Clock Month+Day aperture in 256x256 space.
#[derive(Debug, Clone, Copy)]
struct WorldClockSpec {
    slot: usize,
    base_png: &'static [u8],
    month_rect: (f32, f32, f32, f32),
    month_rgb: [u8; 3],
    day_rect: (f32, f32, f32, f32),
    day_rgb: [u8; 3],
}

fn world_clock_spec(style: WorldClockDateStyle) -> WorldClockSpec {
    match style {
        WorldClockDateStyle::CrimsonIvory => WorldClockSpec {
            slot: 0,
            base_png: BASE_WC_OPT1_PNG,
            month_rect: (110.0, 174.0, 151.0, 186.0),
            month_rgb: [255, 255, 255],
            day_rect: (110.0, 196.0, 151.0, 217.0),
            day_rgb: [18, 35, 68],
        },
        WorldClockDateStyle::ObsidianGold => WorldClockSpec {
            slot: 1,
            base_png: BASE_WC_OPT2_PNG,
            month_rect: (113.0, 180.0, 147.0, 192.0),
            month_rgb: [242, 202, 120],
            day_rect: (113.0, 197.0, 147.0, 215.0),
            day_rgb: [252, 252, 252],
        },
        WorldClockDateStyle::PorcelainIvory => WorldClockSpec {
            slot: 2,
            base_png: BASE_WC_OPT3_PNG,
            month_rect: (113.0, 186.0, 148.0, 197.0),
            month_rgb: [196, 54, 34],
            day_rect: (113.0, 201.0, 148.0, 218.0),
            day_rgb: [20, 39, 82],
        },
    }
}

fn spec_for(id: AppIconId) -> Option<DayIconSpec> {
    match id {
        AppIconId::DayPlannerNumbered => Some(DayIconSpec {
            slot: 0,
            base_png: BASE_NUMBERED_PNG,
            rect: (44.0, 83.0, 118.0, 152.0),
            ink_rgb: [9, 40, 54],
        }),
        AppIconId::DayPlannerSatinSquircle => Some(DayIconSpec {
            slot: 1,
            base_png: BASE_SATIN_SQUIRCLE_PNG,
            rect: (36.0, 98.0, 117.0, 172.0),
            ink_rgb: [20, 50, 67],
        }),
        AppIconId::DayPlannerFloating3d => Some(DayIconSpec {
            slot: 2,
            base_png: BASE_FLOATING_3D_PNG,
            rect: (32.0, 106.0, 114.0, 184.0),
            ink_rgb: [10, 44, 61],
        }),
        AppIconId::DayPlannerHorological => Some(DayIconSpec {
            slot: 3,
            base_png: BASE_HOROLOGICAL_PNG,
            rect: (52.0, 108.0, 116.0, 170.0),
            ink_rgb: [23, 50, 71],
        }),
        _ => None,
    }
}

/// Returns the current local `(month, day)` pair (`month` in `1`..=`12`, `day` in `1`..=`31`).
#[must_use]
pub fn current_local_month_day() -> (u8, u8) {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
    let local = ecclesia_temporal::instant_to_local(
        ecclesia_temporal::AbsoluteInstant::from_utc_ms(now_ms),
    );
    (local.month.clamp(1, 12), local.day.clamp(1, 31))
}

/// Returns the current local calendar day of the month (`1`..=`31`).
#[must_use]
pub fn current_local_day_of_month() -> u8 {
    current_local_month_day().1
}

/// Three-letter uppercase month abbreviation for `month` (`1`..=`12`).
#[inline]
fn month_abbr(month: u8) -> &'static str {
    MONTH_ABBRS[usize::from(month.clamp(1, 12) - 1)]
}

/// Decodes a bundled grayscale alpha PNG into `w * h` bytes.
fn decode_gray_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];
    match info.color_type {
        png::ColorType::Grayscale => Some(raw.to_vec()),
        png::ColorType::GrayscaleAlpha => {
            Some(raw.as_chunks::<2>().0.iter().map(|c| c[0]).collect())
        }
        png::ColorType::Rgb => Some(raw.as_chunks::<3>().0.iter().map(|c| c[0]).collect()),
        png::ColorType::Rgba => Some(raw.as_chunks::<4>().0.iter().map(|c| c[0]).collect()),
        png::ColorType::Indexed => None,
    }
}

/// Decodes a bundled RGBA PNG into `256 * 256 * 4` RGBA bytes.
fn decode_rgba_256(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.width != BASE_DIM || info.height != BASE_DIM {
        return None;
    }
    let raw = &buf[..info.buffer_size()];
    match info.color_type {
        png::ColorType::Rgba => Some(raw.to_vec()),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((BASE_DIM * BASE_DIM * 4) as usize);
            for chunk in raw.as_chunks::<3>().0 {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            Some(out)
        }
        _ => None,
    }
}

fn digits_atlas() -> &'static [u8] {
    static ATLAS: OnceLock<Vec<u8>> = OnceLock::new();
    ATLAS
        .get_or_init(|| {
            decode_gray_png(DIGITS_ATLAS_PNG)
                .unwrap_or_else(|| vec![0u8; (DIGITS_ATLAS_W * ATLAS_CELL_H) as usize])
        })
        .as_slice()
}

fn alnum_atlas() -> &'static [u8] {
    static ATLAS: OnceLock<Vec<u8>> = OnceLock::new();
    ATLAS
        .get_or_init(|| {
            decode_gray_png(ALNUM_ATLAS_PNG)
                .unwrap_or_else(|| vec![0u8; (ALNUM_ATLAS_W * ATLAS_CELL_H) as usize])
        })
        .as_slice()
}

fn base_rgba_256(spec: DayIconSpec) -> &'static [u8] {
    static BASES: [OnceLock<Vec<u8>>; 4] = [const { OnceLock::new() }; 4];
    BASES[spec.slot]
        .get_or_init(|| {
            decode_rgba_256(spec.base_png)
                .unwrap_or_else(|| vec![0u8; (BASE_DIM * BASE_DIM * 4) as usize])
        })
        .as_slice()
}

fn world_clock_base_rgba_256(spec: WorldClockSpec) -> &'static [u8] {
    static BASES: [OnceLock<Vec<u8>>; 3] = [const { OnceLock::new() }; 3];
    BASES[spec.slot]
        .get_or_init(|| {
            decode_rgba_256(spec.base_png)
                .unwrap_or_else(|| vec![0u8; (BASE_DIM * BASE_DIM * 4) as usize])
        })
        .as_slice()
}

/// Bilinearly samples a glyph cell inside a horizontal grayscale atlas (`64x96` cells).
#[inline]
fn sample_atlas(atlas: &[u8], atlas_w: u32, cell_idx: u32, gx: f32, gy: f32) -> f32 {
    if gx < 0.0
        || gy < 0.0
        || gx >= (ATLAS_CELL_W as f32) - 1.0
        || gy >= (ATLAS_CELL_H as f32) - 1.0
    {
        return 0.0;
    }
    let x0 = gx.floor() as u32;
    let y0 = gy.floor() as u32;
    let fx = gx - (x0 as f32);
    let fy = gy - (y0 as f32);
    let base_x = cell_idx * ATLAS_CELL_W;

    let at = |x: u32, y: u32| -> f32 {
        let idx = (y * atlas_w + base_x + x) as usize;
        atlas.get(idx).copied().unwrap_or(0) as f32 / 255.0
    };

    let c00 = at(x0, y0);
    let c10 = at(x0 + 1, y0);
    let c01 = at(x0, y0 + 1);
    let c11 = at(x0 + 1, y0 + 1);
    let top = c00 + (c10 - c00) * fx;
    let bot = c01 + (c11 - c01) * fx;
    top + (bot - top) * fy
}

/// Maps an ASCII digit (`0`..`9`) or uppercase letter (`A`..`Z`) to its `alnum_atlas` cell index.
#[inline]
fn alnum_cell(byte: u8) -> Option<u32> {
    match byte {
        b'0'..=b'9' => Some(u32::from(byte - b'0')),
        b'A'..=b'Z' => Some(10 + u32::from(byte - b'A')),
        _ => None,
    }
}

/// Composites a centered uppercase alphanumeric string inside `rect` in 256x256 space.
fn composite_alnum_box(
    rgba: &mut [u8],
    atlas: &[u8],
    label: &str,
    rect: (f32, f32, f32, f32),
    ink_rgb: [u8; 3],
    track: f32,
) {
    let glyphs: Vec<(u32, f32)> = label
        .bytes()
        .filter_map(|b| {
            let idx = alnum_cell(b)?;
            let adv = ALNUM_ADVANCES.get(idx as usize).copied().unwrap_or(56.0);
            Some((idx, adv))
        })
        .collect();
    if glyphs.is_empty() {
        return;
    }

    let (x0, y0, x1, y1) = rect;
    let bw = (x1 - x0).max(1.0);
    let bh = (y1 - y0).max(1.0);
    let eff_track = if glyphs.len() > 1 { track } else { 0.0 };
    let total_w: f32 =
        glyphs.iter().map(|(_, adv)| *adv).sum::<f32>() + eff_track * ((glyphs.len() - 1) as f32);
    let scale = (bh / 56.0).min(bw / total_w.max(1.0));
    let draw_w = total_w * scale;
    let draw_h = (ATLAS_CELL_H as f32) * scale;
    let start_x = x0 + (bw - draw_w) * 0.5;
    let start_y = y0 + (bh - draw_h) * 0.5;

    let ink_r = f32::from(ink_rgb[0]);
    let ink_g = f32::from(ink_rgb[1]);
    let ink_b = f32::from(ink_rgb[2]);

    let mut cur_x = start_x;
    for &(cell_idx, adv) in &glyphs {
        let glyph_left = cur_x + ((adv - (ATLAS_CELL_W as f32)) * 0.5) * scale;
        let glyph_top = start_y;
        let glyph_right = glyph_left + (ATLAS_CELL_W as f32) * scale;
        let glyph_bot = glyph_top + (ATLAS_CELL_H as f32) * scale;

        let px_min_x = (glyph_left.floor() as i32).max(0) as u32;
        let px_max_x = (glyph_right.ceil() as i32).min(BASE_DIM as i32) as u32;
        let px_min_y = (glyph_top.floor() as i32).max(0) as u32;
        let px_max_y = (glyph_bot.ceil() as i32).min(BASE_DIM as i32) as u32;

        for py in px_min_y..px_max_y {
            let gy = ((py as f32 + 0.5) - glyph_top) / scale - 0.5;
            for px in px_min_x..px_max_x {
                let gx = ((px as f32 + 0.5) - glyph_left) / scale - 0.5;
                let a = sample_atlas(atlas, ALNUM_ATLAS_W, cell_idx, gx, gy);
                if a <= 0.002 {
                    continue;
                }
                let idx = ((py * BASE_DIM + px) * 4) as usize;
                let dst_a = f32::from(rgba[idx + 3]) / 255.0;
                if dst_a <= 0.05 {
                    continue;
                }
                let inv = 1.0 - a;
                rgba[idx] = (ink_r * a + f32::from(rgba[idx]) * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                rgba[idx + 1] = (ink_g * a + f32::from(rgba[idx + 1]) * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                rgba[idx + 2] = (ink_b * a + f32::from(rgba[idx + 2]) * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
        cur_x += (adv + eff_track) * scale;
    }
}

/// Renders the 256x256 RGBA buffer for `id` with `(month, day)` stamped onto its live date window.
#[must_use]
fn composite_rgba_256(
    id: AppIconId,
    month: u8,
    day: u8,
    date_style: WorldClockDateStyle,
) -> Option<Vec<u8>> {
    let clamped_month = month.clamp(1, 12);
    let clamped_day = day.clamp(1, 31);

    if id == AppIconId::WorldClockNumbered {
        let spec = world_clock_spec(date_style);
        let mut rgba = world_clock_base_rgba_256(spec).to_vec();
        let atlas = alnum_atlas();
        let mon_text = month_abbr(clamped_month);
        let day_text = clamped_day.to_string();
        composite_alnum_box(
            &mut rgba,
            atlas,
            mon_text,
            spec.month_rect,
            spec.month_rgb,
            MONTH_TEXT_TRACK,
        );
        composite_alnum_box(
            &mut rgba,
            atlas,
            &day_text,
            spec.day_rect,
            spec.day_rgb,
            WORLD_CLOCK_DAY_TRACK,
        );
        return Some(rgba);
    }

    let spec = spec_for(id)?;
    let mut rgba = base_rgba_256(spec).to_vec();
    let atlas = digits_atlas();

    let digits: Vec<u32> = if clamped_day >= 10 {
        vec![u32::from(clamped_day / 10), u32::from(clamped_day % 10)]
    } else {
        vec![u32::from(clamped_day)]
    };

    let (x0, y0, x1, y1) = spec.rect;
    let bw = (x1 - x0).max(1.0);
    let bh = (y1 - y0).max(1.0);
    let track = if digits.len() > 1 {
        TWO_DIGIT_TRACK
    } else {
        0.0
    };
    let total_w = (digits.len() as f32) * DIGIT_ADVANCE + track * ((digits.len() - 1) as f32);
    let scale = (bh / 56.0).min(bw / total_w.max(1.0));
    let draw_w = total_w * scale;
    let draw_h = (ATLAS_CELL_H as f32) * scale;
    let start_x = x0 + (bw - draw_w) * 0.5;
    let start_y = y0 + (bh - draw_h) * 0.5;

    let ink_r = f32::from(spec.ink_rgb[0]);
    let ink_g = f32::from(spec.ink_rgb[1]);
    let ink_b = f32::from(spec.ink_rgb[2]);

    let mut cur_x = start_x;
    for &d in &digits {
        let glyph_left = cur_x + ((DIGIT_ADVANCE - (ATLAS_CELL_W as f32)) * 0.5) * scale;
        let glyph_top = start_y;
        let glyph_right = glyph_left + (ATLAS_CELL_W as f32) * scale;
        let glyph_bot = glyph_top + (ATLAS_CELL_H as f32) * scale;

        let px_min_x = (glyph_left.floor() as i32).max(0) as u32;
        let px_max_x = (glyph_right.ceil() as i32).min(BASE_DIM as i32) as u32;
        let px_min_y = (glyph_top.floor() as i32).max(0) as u32;
        let px_max_y = (glyph_bot.ceil() as i32).min(BASE_DIM as i32) as u32;

        for py in px_min_y..px_max_y {
            let gy = ((py as f32 + 0.5) - glyph_top) / scale - 0.5;
            for px in px_min_x..px_max_x {
                let gx = ((px as f32 + 0.5) - glyph_left) / scale - 0.5;
                let a = sample_atlas(atlas, DIGITS_ATLAS_W, d, gx, gy);
                if a <= 0.002 {
                    continue;
                }
                let idx = ((py * BASE_DIM + px) * 4) as usize;
                let dst_a = f32::from(rgba[idx + 3]) / 255.0;
                if dst_a <= 0.05 {
                    continue;
                }
                let inv = 1.0 - a;
                rgba[idx] = (ink_r * a + f32::from(rgba[idx]) * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                rgba[idx + 1] = (ink_g * a + f32::from(rgba[idx + 1]) * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                rgba[idx + 2] = (ink_b * a + f32::from(rgba[idx + 2]) * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
        cur_x += (DIGIT_ADVANCE + track) * scale;
    }

    Some(rgba)
}

/// Premultiplied area-average downscaler for razor-sharp, halo-free small icons (`16..=256`).
#[must_use]
fn resize_rgba_area(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    if sw == dw && sh == dh {
        return src.to_vec();
    }
    let mut dst = vec![0u8; (dw * dh * 4) as usize];
    let scale_x = (sw as f32) / (dw as f32);
    let scale_y = (sh as f32) / (dh as f32);

    if dw > sw || dh > sh {
        // Bilinear premultiplied upscale (used for 512px macOS canvas)
        for dy in 0..dh {
            let sy = ((dy as f32) + 0.5) * scale_y - 0.5;
            let y0 = (sy.floor() as i32).clamp(0, (sh as i32) - 1) as u32;
            let y1 = (y0 + 1).min(sh - 1);
            let fy = (sy - (y0 as f32)).clamp(0.0, 1.0);
            for dx in 0..dw {
                let sx = ((dx as f32) + 0.5) * scale_x - 0.5;
                let x0 = (sx.floor() as i32).clamp(0, (sw as i32) - 1) as u32;
                let x1 = (x0 + 1).min(sw - 1);
                let fx = (sx - (x0 as f32)).clamp(0.0, 1.0);

                let sample = |x: u32, y: u32| -> [f32; 4] {
                    let i = ((y * sw + x) * 4) as usize;
                    let a = f32::from(src[i + 3]) / 255.0;
                    [
                        f32::from(src[i]) * a,
                        f32::from(src[i + 1]) * a,
                        f32::from(src[i + 2]) * a,
                        a,
                    ]
                };
                let p00 = sample(x0, y0);
                let p10 = sample(x1, y0);
                let p01 = sample(x0, y1);
                let p11 = sample(x1, y1);
                let mut acc = [0.0_f32; 4];
                for c in 0..4 {
                    let t = p00[c] + (p10[c] - p00[c]) * fx;
                    let b = p01[c] + (p11[c] - p01[c]) * fx;
                    acc[c] = t + (b - t) * fy;
                }
                let out_i = ((dy * dw + dx) * 4) as usize;
                let a = acc[3].clamp(0.0, 1.0);
                if a > 0.001 {
                    dst[out_i] = (acc[0] / a).round().clamp(0.0, 255.0) as u8;
                    dst[out_i + 1] = (acc[1] / a).round().clamp(0.0, 255.0) as u8;
                    dst[out_i + 2] = (acc[2] / a).round().clamp(0.0, 255.0) as u8;
                    dst[out_i + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        return dst;
    }

    for dy in 0..dh {
        let sy0 = (dy as f32) * scale_y;
        let sy1 = ((dy + 1) as f32) * scale_y;
        let iy0 = (sy0.floor() as u32).min(sh - 1);
        let iy1 = (sy1.ceil() as u32).min(sh);
        for dx in 0..dw {
            let sx0 = (dx as f32) * scale_x;
            let sx1 = ((dx + 1) as f32) * scale_x;
            let ix0 = (sx0.floor() as u32).min(sw - 1);
            let ix1 = (sx1.ceil() as u32).min(sw);

            let mut sum_r = 0.0_f32;
            let mut sum_g = 0.0_f32;
            let mut sum_b = 0.0_f32;
            let mut sum_a = 0.0_f32;
            let mut sum_w = 0.0_f32;

            for sy in iy0..iy1 {
                let wy = ((sy as f32 + 1.0).min(sy1) - (sy as f32).max(sy0)).max(0.0);
                for sx in ix0..ix1 {
                    let wx = ((sx as f32 + 1.0).min(sx1) - (sx as f32).max(sx0)).max(0.0);
                    let w = wx * wy;
                    let i = ((sy * sw + sx) * 4) as usize;
                    let a = f32::from(src[i + 3]) / 255.0;
                    sum_r += f32::from(src[i]) * a * w;
                    sum_g += f32::from(src[i + 1]) * a * w;
                    sum_b += f32::from(src[i + 2]) * a * w;
                    sum_a += a * w;
                    sum_w += w;
                }
            }

            let out_i = ((dy * dw + dx) * 4) as usize;
            if sum_w > 0.0 && sum_a > 0.0005 {
                let avg_a = (sum_a / sum_w).clamp(0.0, 1.0);
                dst[out_i] = (sum_r / sum_a).round().clamp(0.0, 255.0) as u8;
                dst[out_i + 1] = (sum_g / sum_a).round().clamp(0.0, 255.0) as u8;
                dst[out_i + 2] = (sum_b / sum_a).round().clamp(0.0, 255.0) as u8;
                dst[out_i + 3] = (avg_a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    dst
}

/// Encodes an RGBA pixel buffer as a standard PNG byte vector.
fn encode_rgba_png(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((width * height) as usize);
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    if let Ok(mut writer) = encoder.write_header() {
        let _ = writer.write_image_data(rgba);
    }
    out
}

/// Renders a 192x192 RGBA PNG for a dynamic date icon showing `(month, day)` in `date_style`.
#[must_use]
pub(crate) fn render_tile_png(
    id: AppIconId,
    month: u8,
    day: u8,
    date_style: WorldClockDateStyle,
) -> Option<Vec<u8>> {
    let rgba_256 = composite_rgba_256(id, month, day, date_style)?;
    let rgba_192 = resize_rgba_area(&rgba_256, BASE_DIM, BASE_DIM, 192, 192);
    Some(encode_rgba_png(&rgba_192, 192, 192))
}

/// Cached `data:image/png;base64,...` URI for a dynamic date icon on `(month, day)` in `date_style`.
#[must_use]
pub(crate) fn cached_tile_data_uri(
    id: AppIconId,
    month: u8,
    day: u8,
    date_style: WorldClockDateStyle,
) -> Option<String> {
    if !id.is_dynamic_date_icon() {
        return None;
    }
    let clamped_month = month.clamp(1, 12);
    let clamped_day = day.clamp(1, 31);
    let cache_key = if id.is_dynamic_month_day_icon() {
        (id as u8, clamped_month, clamped_day, date_style as u8)
    } else {
        (id as u8, 0, clamped_day, 0)
    };
    type TileCacheKey = (u8, u8, u8, u8);
    type TileUriCache = Mutex<HashMap<TileCacheKey, String>>;
    static CACHE: OnceLock<TileUriCache> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(existing) = guard.get(&cache_key)
    {
        return Some(existing.clone());
    }
    let png_bytes = render_tile_png(id, clamped_month, clamped_day, date_style)?;
    let uri = format!("data:image/png;base64,{}", BASE64_STD.encode(&png_bytes));
    if let Ok(mut guard) = cache.lock() {
        guard.insert(cache_key, uri.clone());
    }
    Some(uri)
}

/// Renders a 7-frame multi-resolution Windows `.ico` (`16, 24, 32, 48, 64, 128, 256` px)
/// with PNG-compressed RGBA frames for `id` on `(month, day)` in `date_style`.
#[cfg(any(target_os = "windows", test))]
#[must_use]
pub(crate) fn render_win_ico(
    id: AppIconId,
    month: u8,
    day: u8,
    date_style: WorldClockDateStyle,
) -> Option<Vec<u8>> {
    let rgba_256 = composite_rgba_256(id, month, day, date_style)?;
    let sizes: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
    let mut frames: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());
    for &sz in &sizes {
        let buf = if sz == BASE_DIM {
            encode_rgba_png(&rgba_256, sz, sz)
        } else {
            let scaled = resize_rgba_area(&rgba_256, BASE_DIM, BASE_DIM, sz, sz);
            encode_rgba_png(&scaled, sz, sz)
        };
        frames.push((sz, buf));
    }

    let count = frames.len() as u16;
    let header_len = 6 + (frames.len() * 16);
    let payload_len: usize = frames.iter().map(|(_, b)| b.len()).sum();
    let mut ico = Vec::with_capacity(header_len + payload_len);

    // ICONDIR header: reserved=0, type=1 (ICO), count=7
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&count.to_le_bytes());

    let mut offset = header_len as u32;
    for (sz, png_data) in &frames {
        let dim_byte = if *sz >= 256 { 0u8 } else { *sz as u8 };
        ico.push(dim_byte); // width
        ico.push(dim_byte); // height
        ico.push(0); // color palette
        ico.push(0); // reserved
        ico.extend_from_slice(&1u16.to_le_bytes()); // color planes
        ico.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        ico.extend_from_slice(&(png_data.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset = offset.saturating_add(png_data.len() as u32);
    }

    for (_, png_data) in &frames {
        ico.extend_from_slice(png_data);
    }

    Some(ico)
}

/// Renders a 512x512 macOS RGBA PNG on Apple's 824/1024 grid for `id` on `(month, day)` in `date_style`.
#[cfg(any(target_os = "macos", test))]
#[must_use]
pub(crate) fn render_mac_png(
    id: AppIconId,
    month: u8,
    day: u8,
    date_style: WorldClockDateStyle,
) -> Option<Vec<u8>> {
    let rgba_256 = composite_rgba_256(id, month, day, date_style)?;
    let inner = 412u32;
    let scaled = resize_rgba_area(&rgba_256, BASE_DIM, BASE_DIM, inner, inner);
    let mut canvas = vec![0u8; (512 * 512 * 4) as usize];
    let off = (512 - inner) / 2;
    for y in 0..inner {
        let src_row = (y * inner * 4) as usize;
        let dst_row = (((y + off) * 512 + off) * 4) as usize;
        let row_bytes = (inner * 4) as usize;
        canvas[dst_row..dst_row + row_bytes].copy_from_slice(&scaled[src_row..src_row + row_bytes]);
    }
    Some(encode_rgba_png(&canvas, 512, 512))
}
