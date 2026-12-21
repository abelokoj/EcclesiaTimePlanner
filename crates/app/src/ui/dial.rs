//! Horological Focus Studio 3D circular dial (with 3 curved-arc progress trail
//! connectors, Sweep Second Hand, and optional tapered baton Hour & Minute hands)
//! and World Clock analog face rendered natively on NSH `Canvas`.

use std::f32::consts::{FRAC_PI_2, TAU};

use nsh_base::button;
use nsh_core::{canvas::LineCap, prelude::*};

use super::icons::{IconKind, icon};
use super::theme::{ThemeId, ThemePalette};
use crate::state::{DialTrailStyle, FocusDialVariant};

/// Draws a tapered horological baton hand with a soft 3D cast shadow and
/// luminous centerline tip inlay.
#[allow(clippy::too_many_arguments)]
fn draw_baton_hand(
    mut painter: Painter,
    cx: f32,
    cy: f32,
    angle: f32,
    length: f32,
    tail: f32,
    base_half_w: f32,
    tip_half_w: f32,
    body_color: Hsla,
    lume_color: Hsla,
) -> Painter {
    let cos_a = angle.cos();
    let sin_a = angle.sin();
    let perp_x = -sin_a;
    let perp_y = cos_a;

    let tip_x = cx + length * cos_a;
    let tip_y = cy + length * sin_a;
    let tail_x = cx - tail * cos_a;
    let tail_y = cy - tail * sin_a;

    let p0x = tail_x + base_half_w * perp_x;
    let p0y = tail_y + base_half_w * perp_y;
    let p1x = tip_x + tip_half_w * perp_x;
    let p1y = tip_y + tip_half_w * perp_y;
    let p2x = tip_x - tip_half_w * perp_x;
    let p2y = tip_y - tip_half_w * perp_y;
    let p3x = tail_x - base_half_w * perp_x;
    let p3y = tail_y - base_half_w * perp_y;

    // Soft 3D cast shadow beneath the sculpted hand.
    let sdy = 3.0_f32;
    painter = painter
        .fill_color(black().opacity(0.18))
        .begin_path()
        .move_to(p0x, p0y + sdy)
        .line_to(p1x, p1y + sdy)
        .line_to(p2x, p2y + sdy)
        .line_to(p3x, p3y + sdy)
        .close_path()
        .fill();

    // Main tapered baton hand body.
    painter = painter
        .fill_color(body_color)
        .begin_path()
        .move_to(p0x, p0y)
        .line_to(p1x, p1y)
        .line_to(p2x, p2y)
        .line_to(p3x, p3y)
        .close_path()
        .fill();

    // Crisp luminous centerline inlay toward the tip.
    let lume_start = (length * 0.56).max(24.0);
    let lume_end = (length - 6.0).max(lume_start + 4.0);
    painter
        .stroke_color(lume_color)
        .line_width((tip_half_w * 0.95).max(1.4))
        .begin_path()
        .move_to(cx + lume_start * cos_a, cy + lume_start * sin_a)
        .line_to(cx + lume_end * cos_a, cy + lume_end * sin_a)
        .stroke()
}

/// Picks the cleanest full-lap horological span (in seconds) and 12 perimeter index labels
/// for any Focus duration from 1 second up to 24 hours so durations over 60 minutes never wrap.
fn dial_scale(target_secs: u64) -> (u64, [&'static str; 12]) {
    if target_secs <= 3_600 {
        (
            3_600,
            [
                "0", "5", "10", "15", "20", "25", "30", "35", "40", "45", "50", "55",
            ],
        )
    } else if target_secs <= 7_200 {
        (
            7_200,
            [
                "0", "10", "20", "30", "40", "50", "60", "70", "80", "90", "100", "110",
            ],
        )
    } else if target_secs <= 10_800 {
        (
            10_800,
            [
                "0", "15", "30", "45", "60", "75", "90", "105", "120", "135", "150", "165",
            ],
        )
    } else if target_secs <= 14_400 {
        (
            14_400,
            [
                "0", "20", "40", "60", "80", "100", "120", "140", "160", "180", "200", "220",
            ],
        )
    } else if target_secs <= 21_600 {
        (
            21_600,
            [
                "0", "30", "60", "90", "120", "150", "180", "210", "240", "270", "300", "330",
            ],
        )
    } else if target_secs <= 43_200 {
        (
            43_200,
            [
                "0", "1h", "2h", "3h", "4h", "5h", "6h", "7h", "8h", "9h", "10h", "11h",
            ],
        )
    } else {
        (
            86_400,
            [
                "0", "2h", "4h", "6h", "8h", "10h", "12h", "14h", "16h", "18h", "20h", "22h",
            ],
        )
    }
}

/// Computes an auto-fit font size for the central Focus countdown readout so both `MM:SS`
/// and multi-hour `HH:MM:SS` (with 0..=6 microsecond digits) always sit comfortably inside
/// the circular floating center disc without ever clipping past the inner bezel.
fn dial_readout_font_px(
    size_px: f32,
    micros_digits: u8,
    has_hours: bool,
    compact_cap: bool,
) -> f32 {
    let base = if has_hours {
        match micros_digits {
            0 => 0.086,
            1..=2 => 0.068,
            3..=4 => 0.056,
            _ => 0.048,
        }
    } else {
        match micros_digits {
            0 => 0.135,
            1..=2 => 0.102,
            3..=4 => 0.082,
            _ => 0.068,
        }
    };
    let cap_factor = if compact_cap { 0.88 } else { 1.0 };
    (size_px * base * cap_factor).clamp(14.0, 56.0)
}

/// Renders the Focus Studio 3D horological circular dial (`360x360` coordinate space):
/// - Auto-scaling perimeter indices (`0..55` up to 60m, `0..110` for 2h, up to `0..22h` for 24h)
///   around 60 precision radial tick marks
/// - Selectable curved-arc progress trail connector (`SolidTrail`, `CometGlow`, `SculptedChannel`)
///   connecting `0` -> raised moving tracker dot -> stationary target endstop
/// - Optional tapered baton Hour & Minute hands and live Sweep Second Hand
/// - Tactile 3D elevated floating center disc framing the mode heading, auto-sized clickable
///   countdown (`MM:SS` or `HH:MM:SS`) with configurable microsecond digits, and clickable task pill
#[allow(clippy::too_many_arguments)]
pub(crate) fn focus_dial(
    theme: Signal<ThemeId>,
    size_px: f32,
    dial_variant: impl Fn() -> FocusDialVariant + Copy + 'static,
    trail_style: impl Fn() -> DialTrailStyle + Copy + 'static,
    show_hands: impl Fn() -> bool + Copy + 'static,
    micros_digits: impl Fn() -> u8 + Copy + 'static,
    progress: impl Fn() -> f32 + Copy + 'static,
    target_secs: impl Fn() -> u64 + Copy + 'static,
    has_hours: impl Fn() -> bool + Copy + 'static,
    hand_fractions: impl Fn() -> (f32, f32, f32) + Copy + 'static,
    mode_label: impl Fn() -> SharedString + 'static,
    countdown: impl Fn() -> SharedString + 'static,
    micros_suffix: impl Fn() -> SharedString + 'static,
    task_label: impl Fn() -> SharedString + 'static,
    on_press_duration: impl Fn() + 'static,
    on_press_task: impl Fn() + 'static,
) -> impl IntoElement {
    let scale = size_px / 360.0;
    let cx = 180.0_f32;
    let cy = 180.0_f32;
    let num_r = 165.0_f32;
    let label_box = 30.0_f32;

    let mut stage = view()
        .w(px(size_px))
        .h(px(size_px))
        .relative()
        .items_center()
        .justify_center()
        .child(
            canvas(move || {
                let t_id = theme.get();
                let p = t_id.palette();
                let is_dark = t_id.is_dark();
                let active_variant = dial_variant();
                let active_trail = trail_style();
                let hands_on = show_hands();
                let q = progress().clamp(0.0, 1.0);
                let total_secs = target_secs().clamp(1, 86_400);
                let (span_secs, _) = dial_scale(total_secs);
                let goal_ticks = ((total_secs as f32 / span_secs as f32) * 60.0).clamp(0.5, 60.0);
                let elapsed_ticks = (goal_ticks * q).clamp(0.0, goal_ticks);

                let start_angle = -FRAC_PI_2;
                let cur_angle = start_angle + (elapsed_ticks / 60.0) * TAU;
                let end_angle = start_angle + (goal_ticks / 60.0) * TAU;
                let outer_r = 148.0_f32;
                let guide_r = 122.0_f32;
                let accent = p.accent;
                let card_bg = if is_dark { p.well } else { p.panel };

                let mut painter = Painter::new().scale(scale, scale).line_cap(LineCap::Round);

                // Subtle thin full inner guide ring.
                painter = painter
                    .stroke_color(p.line.opacity(0.82))
                    .line_width(1.3)
                    .begin_path()
                    .arc(cx, cy, guide_r, 0.0, TAU)
                    .stroke();

                // 60 precision radial tick marks around the bezel.
                for idx in 0..60_u16 {
                    let angle = start_angle + (f32::from(idx) / 60.0) * TAU;
                    let major = idx % 5 == 0;
                    let idx_f = f32::from(idx);
                    let in_goal = idx > 0 && idx_f <= goal_ticks + 0.01;
                    let passed = idx > 0 && idx_f <= elapsed_ticks + 0.05;
                    let inner = outer_r - if major { 15.0 } else { 8.5 };
                    let x0 = cx + inner * angle.cos();
                    let y0 = cy + inner * angle.sin();
                    let x1 = cx + outer_r * angle.cos();
                    let y1 = cy + outer_r * angle.sin();
                    let tick_color = if passed {
                        accent
                    } else if in_goal {
                        accent.opacity(if major { 0.58 } else { 0.34 })
                    } else if major {
                        p.ink.opacity(0.60)
                    } else {
                        p.line
                    };
                    painter = painter
                        .stroke_color(tick_color)
                        .line_width(if major { 2.6 } else { 1.4 })
                        .begin_path()
                        .move_to(x0, y0)
                        .line_to(x1, y1)
                        .stroke();
                }

                // Curved-arc progress trail connector: 0 -> moving tracker dot -> target endstop.
                let start_x = cx + guide_r * start_angle.cos();
                let start_y = cy + guide_r * start_angle.sin();
                let cur_x = cx + guide_r * cur_angle.cos();
                let cur_y = cy + guide_r * cur_angle.sin();
                let end_x = cx + guide_r * end_angle.cos();
                let end_y = cy + guide_r * end_angle.sin();

                match active_trail {
                    DialTrailStyle::SolidTrail => {
                        // Option 1 (Default): Dashed target runway ahead of moving dot -> ringed bullseye endstop.
                        let rem_span = end_angle - cur_angle;
                        if rem_span > 0.03 {
                            let dash_len = 0.052_f32;
                            let gap_len = 0.056_f32;
                            let mut a = cur_angle + 0.04;
                            while a < end_angle - 0.04 {
                                let a_end = (a + dash_len).min(end_angle - 0.03);
                                if a_end > a {
                                    painter = painter
                                        .stroke_color(accent.opacity(0.48))
                                        .line_width(2.6)
                                        .begin_path()
                                        .arc(cx, cy, guide_r, a, a_end)
                                        .stroke();
                                }
                                a += dash_len + gap_len;
                            }
                        }
                        // Solid glowing accent trail from 0 -> moving tracker dot.
                        if cur_angle - start_angle > 0.015 {
                            painter = painter
                                .stroke_color(accent.opacity(0.22))
                                .line_width(7.4)
                                .begin_path()
                                .arc(cx, cy, guide_r, start_angle, cur_angle)
                                .stroke()
                                .stroke_color(accent)
                                .line_width(3.8)
                                .begin_path()
                                .arc(cx, cy, guide_r, start_angle, cur_angle)
                                .stroke();
                        }
                        // Subtle 0 anchor dot.
                        painter = painter
                            .fill_color(accent.opacity(0.72))
                            .begin_path()
                            .arc(start_x, start_y, 2.8, 0.0, TAU)
                            .fill();
                        // Stationary bullseye endstop button at target_min.
                        painter = painter
                            .fill_color(accent.opacity(0.20))
                            .begin_path()
                            .arc(end_x, end_y, 9.8, 0.0, TAU)
                            .fill()
                            .fill_color(accent)
                            .begin_path()
                            .arc(end_x, end_y, 6.4, 0.0, TAU)
                            .fill()
                            .fill_color(white())
                            .begin_path()
                            .arc(end_x, end_y, 2.2, 0.0, TAU)
                            .fill();
                        // Raised 3D moving tracker button.
                        painter = painter
                            .fill_color(black().opacity(0.24))
                            .begin_path()
                            .arc(cur_x, cur_y + 2.0, 6.8, 0.0, TAU)
                            .fill()
                            .fill_color(accent)
                            .begin_path()
                            .arc(cur_x, cur_y, 6.4, 0.0, TAU)
                            .fill()
                            .stroke_color(white())
                            .line_width(1.7)
                            .begin_path()
                            .arc(cur_x, cur_y, 6.4, 0.0, TAU)
                            .stroke();
                    }
                    DialTrailStyle::CometGlow => {
                        // Option 2: Subtle hairline guide across 0 -> target.
                        painter = painter
                            .stroke_color(accent.opacity(0.32))
                            .line_width(1.7)
                            .begin_path()
                            .arc(cx, cy, guide_r, start_angle, end_angle)
                            .stroke();
                        // Tapered 16-segment comet-fade trail intensifying right up to the moving dot.
                        let span = cur_angle - start_angle;
                        if span > 0.02 {
                            let segs = 16_u16;
                            for s in 0..segs {
                                let t0 = f32::from(s) / f32::from(segs);
                                let t1 = f32::from(s + 1) / f32::from(segs);
                                let a0 = start_angle + span * t0;
                                let a1 = start_angle + span * t1;
                                let sw = 1.6 + t1 * 4.2;
                                let op = 0.14 + t1 * 0.86;
                                painter = painter
                                    .stroke_color(accent.opacity(op))
                                    .line_width(sw)
                                    .begin_path()
                                    .arc(cx, cy, guide_r, a0, a1)
                                    .stroke();
                            }
                        }
                        // Pinned radial endstop at target_min.
                        let pin_in_x = cx + (guide_r - 7.5) * end_angle.cos();
                        let pin_in_y = cy + (guide_r - 7.5) * end_angle.sin();
                        let pin_out_x = cx + (guide_r + 7.5) * end_angle.cos();
                        let pin_out_y = cy + (guide_r + 7.5) * end_angle.sin();
                        painter = painter
                            .stroke_color(accent)
                            .line_width(2.6)
                            .begin_path()
                            .move_to(pin_in_x, pin_in_y)
                            .line_to(pin_out_x, pin_out_y)
                            .stroke()
                            .fill_color(accent)
                            .begin_path()
                            .arc(end_x, end_y, 6.0, 0.0, TAU)
                            .fill();
                        // Glowing 3D moving beacon.
                        painter = painter
                            .fill_color(accent.opacity(0.24))
                            .begin_path()
                            .arc(cur_x, cur_y, 11.4, 0.0, TAU)
                            .fill()
                            .fill_color(black().opacity(0.24))
                            .begin_path()
                            .arc(cur_x, cur_y + 1.8, 6.6, 0.0, TAU)
                            .fill()
                            .fill_color(accent)
                            .begin_path()
                            .arc(cur_x, cur_y, 6.2, 0.0, TAU)
                            .fill()
                            .fill_color(white().opacity(0.78))
                            .begin_path()
                            .arc(cur_x - 1.6, cur_y - 1.6, 1.6, 0.0, TAU)
                            .fill();
                    }
                    DialTrailStyle::SculptedChannel => {
                        // Option 3: Recessed 3D track groove from 0 -> target.
                        painter = painter
                            .stroke_color(black().opacity(if is_dark { 0.42 } else { 0.16 }))
                            .line_width(10.8)
                            .begin_path()
                            .arc(cx, cy, guide_r, start_angle, end_angle)
                            .stroke()
                            .stroke_color(accent.opacity(0.22))
                            .line_width(7.8)
                            .begin_path()
                            .arc(cx, cy, guide_r, start_angle, end_angle)
                            .stroke();
                        // Solid elapsed fill + crisp specular highlight arc.
                        if cur_angle - start_angle > 0.015 {
                            painter = painter
                                .stroke_color(accent)
                                .line_width(6.8)
                                .begin_path()
                                .arc(cx, cy, guide_r, start_angle, cur_angle)
                                .stroke()
                                .stroke_color(white().opacity(0.34))
                                .line_width(1.4)
                                .begin_path()
                                .arc(cx, cy, guide_r, start_angle, cur_angle)
                                .stroke();
                        }
                        // Stationary endstop cap at target_min.
                        painter = painter
                            .fill_color(accent)
                            .begin_path()
                            .arc(end_x, end_y, 7.0, 0.0, TAU)
                            .fill()
                            .stroke_color(card_bg)
                            .line_width(1.8)
                            .begin_path()
                            .arc(end_x, end_y, 7.0, 0.0, TAU)
                            .stroke()
                            .fill_color(white())
                            .begin_path()
                            .arc(end_x, end_y, 2.1, 0.0, TAU)
                            .fill();
                        // Sculpted raised 3D tracker knob.
                        painter = painter
                            .fill_color(black().opacity(0.28))
                            .begin_path()
                            .arc(cur_x, cur_y + 2.2, 8.2, 0.0, TAU)
                            .fill()
                            .fill_color(accent)
                            .begin_path()
                            .arc(cur_x, cur_y, 7.4, 0.0, TAU)
                            .fill()
                            .stroke_color(white())
                            .line_width(2.0)
                            .begin_path()
                            .arc(cur_x, cur_y, 7.4, 0.0, TAU)
                            .stroke();
                    }
                }

                let (h_frac, m_frac, s_frac) = hand_fractions();

                // Optional tapered horological baton Hour & Minute hands radiating from behind
                // the floating 3D center disc.
                if hands_on {
                    let h_angle = -FRAC_PI_2 + h_frac.rem_euclid(1.0) * TAU;
                    let m_angle = -FRAC_PI_2 + m_frac.rem_euclid(1.0) * TAU;
                    let lume = if is_dark { p.base } else { p.panel };
                    painter = draw_baton_hand(
                        painter, cx, cy, h_angle, 108.0, 18.0, 4.4, 2.8, p.ink, lume,
                    );
                    painter = draw_baton_hand(
                        painter, cx, cy, m_angle, 136.0, 22.0, 3.4, 1.9, p.text, accent,
                    );
                }

                // Optional precision Sweep Second Hand sweeping around the 60-tick dial.
                if active_variant == FocusDialVariant::SweepHand {
                    let hand_angle = -FRAC_PI_2 + s_frac.rem_euclid(1.0) * TAU;
                    let tip_r = outer_r - 10.0;
                    let tail_r = 28.0;
                    let tip_x = cx + tip_r * hand_angle.cos();
                    let tip_y = cy + tip_r * hand_angle.sin();
                    let tail_x = cx - tail_r * hand_angle.cos();
                    let tail_y = cy - tail_r * hand_angle.sin();

                    // Soft 3D cast shadow.
                    painter = painter
                        .stroke_color(black().opacity(0.16))
                        .line_width(3.0)
                        .begin_path()
                        .move_to(tail_x, tail_y + 3.0)
                        .line_to(tip_x, tip_y + 3.0)
                        .stroke();

                    // Precision accent needle shaft + counterweight circular lug.
                    painter = painter
                        .stroke_color(accent)
                        .line_width(2.4)
                        .begin_path()
                        .move_to(tail_x, tail_y)
                        .line_to(tip_x, tip_y)
                        .stroke()
                        .fill_color(accent)
                        .begin_path()
                        .arc(tail_x, tail_y, 3.8, 0.0, TAU)
                        .fill();
                }

                // Multi-layered soft 3D elevation shadow beneath the tactile floating center disc.
                let compact_cap = active_variant == FocusDialVariant::SweepHand || hands_on;
                let cap_r = if compact_cap { 82.0_f32 } else { 92.0_f32 };
                let shadow_boost = if is_dark { 2.4_f32 } else { 1.0_f32 };
                for (dy, spread, base_alpha) in [
                    (14.0_f32, 14.0_f32, 0.042_f32),
                    (9.0, 9.0, 0.056),
                    (5.5, 5.0, 0.080),
                    (2.5, 2.0, 0.105),
                ] {
                    painter = painter
                        .fill_color(black().opacity((base_alpha * shadow_boost).min(0.40)))
                        .begin_path()
                        .arc(cx, cy + dy, cap_r + spread, 0.0, TAU)
                        .fill();
                }

                // Sculpted 3D hardware center disc + subtle bevel ring.
                let bevel_color = if is_dark {
                    white().opacity(0.14)
                } else {
                    p.line.opacity(0.85)
                };
                painter = painter
                    .fill_color(card_bg)
                    .begin_path()
                    .arc(cx, cy, cap_r, 0.0, TAU)
                    .fill()
                    .stroke_color(bevel_color)
                    .line_width(1.3)
                    .begin_path()
                    .arc(cx, cy, cap_r, 0.0, TAU)
                    .stroke();

                if compact_cap {
                    painter = painter
                        .stroke_color(accent.opacity(0.38))
                        .line_width(1.4)
                        .begin_path()
                        .arc(cx, cy, cap_r - 3.5, 0.0, TAU)
                        .stroke();
                }

                painter
            })
            .w(px(size_px))
            .h(px(size_px)),
        );

    // Outer perimeter 12 major numerals positioned around the 60-tick bezel (auto-scaled for >60m).
    for step in 0..12_usize {
        let angle = -FRAC_PI_2 + (step as f32 / 12.0) * TAU;
        let lx = (cx + num_r * angle.cos() - label_box / 2.0) * scale;
        let ly = (cy + num_r * angle.sin() - label_box / 2.0) * scale;
        stage = stage.child(
            view()
                .absolute()
                .left(px(lx))
                .top(px(ly))
                .w(px(label_box * scale))
                .h(px(label_box * scale))
                .items_center()
                .justify_center()
                .child(
                    text(move || {
                        let (_, labels) = dial_scale(target_secs().clamp(1, 86_400));
                        SharedString::from(labels[step])
                    })
                    .text_size(px((11.0 * scale).clamp(9.5, 13.5)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .tabular_nums()
                    .text_color(move || {
                        let p = theme.get().palette();
                        let total_secs = target_secs().clamp(1, 86_400);
                        let (span_secs, _) = dial_scale(total_secs);
                        let step_secs = (span_secs * (step as u64)) / 12;
                        if step > 0 && step_secs <= total_secs {
                            p.accent
                        } else {
                            p.muted
                        }
                    }),
                ),
        );
    }

    // Centered floating 3D face controls: mode heading, clickable auto-sized countdown +
    // configurable microsecond digits, and clickable task picker pill.
    let readout_row = view()
        .flex_row()
        .items_baseline()
        .justify_center()
        .child(
            text(countdown)
                .text_size(move || {
                    let compact_cap = dial_variant() == FocusDialVariant::SweepHand || show_hands();
                    px(dial_readout_font_px(
                        size_px,
                        micros_digits(),
                        has_hours(),
                        compact_cap,
                    ))
                })
                .font_weight(FontWeight::BOLD)
                .tabular_nums()
                .text_color(move || theme.get().palette().ink),
        )
        .child(
            text(micros_suffix)
                .text_size(move || {
                    let compact_cap = dial_variant() == FocusDialVariant::SweepHand || show_hands();
                    px(dial_readout_font_px(
                        size_px,
                        micros_digits(),
                        has_hours(),
                        compact_cap,
                    ))
                })
                .font_weight(FontWeight::BOLD)
                .tabular_nums()
                .text_color(move || theme.get().palette().accent.opacity(0.86)),
        );

    stage.child(
        view()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .gap(px(7.0))
            .px(px(36.0))
            .child(
                text(mode_label)
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || theme.get().palette().muted),
            )
            .child(
                button()
                    .accessibility_label("Change duration")
                    .cursor(Cursor::Pointer)
                    .on_press(on_press_duration)
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(10.0))
                    .hover(move |s| s.bg(move || theme.get().palette().well))
                    .child(readout_row),
            )
            .child(
                button()
                    .accessibility_label("Select task")
                    .cursor(Cursor::Pointer)
                    .on_press(on_press_task)
                    .max_w(px(size_px * 0.44))
                    .px(px(8.0))
                    .py(px(4.0))
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .rounded(px(8.0))
                    .hover(move |s| s.bg(move || theme.get().palette().well))
                    .child(
                        text(task_label)
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .text_color(move || theme.get().palette().text),
                    )
                    .child(icon(IconKind::ChevronDown, 13.0, move || {
                        theme.get().palette().muted
                    })),
            ),
    )
}

/// Reactive World Clock analog dial that repaints smoothly as `(hour, minute, second)` or `theme` changes.
pub(crate) fn live_analog_clock_face(
    theme: Signal<ThemeId>,
    size_px: f32,
    hms: impl Fn() -> (u8, u8, u8) + 'static,
) -> CanvasView {
    canvas(move || {
        let palette = theme.get().palette();
        let (h, m, s) = hms();
        draw_analog_clock(h, m, s, size_px, palette)
    })
    .w(px(size_px))
    .h(px(size_px))
    .flex_shrink(0.0)
}

fn draw_analog_clock(
    hour: u8,
    minute: u8,
    second: u8,
    size_px: f32,
    palette: ThemePalette,
) -> Painter {
    let s = size_px / 90.0;
    let cx = 45.0_f32;
    let cy = 45.0_f32;
    let hr = f32::from(hour % 12);
    let min = f32::from(minute % 60);
    let sec = f32::from(second % 60);

    let mut painter = Painter::new()
        .scale(s, s)
        .line_cap(LineCap::Round)
        .fill_color(palette.well)
        .begin_path()
        .arc(cx, cy, 44.0, 0.0, TAU)
        .fill()
        .stroke_color(palette.line)
        .line_width(1.0)
        .begin_path()
        .arc(cx, cy, 44.0, 0.0, TAU)
        .stroke();

    // 12 hour markers
    for idx in 0..12_u8 {
        let angle = -FRAC_PI_2 + (f32::from(idx) / 12.0) * TAU;
        let x0 = cx + 38.0 * angle.cos();
        let y0 = cy + 38.0 * angle.sin();
        let x1 = cx + 33.0 * angle.cos();
        let y1 = cy + 33.0 * angle.sin();
        painter = painter
            .stroke_color(palette.muted)
            .line_width(1.5)
            .begin_path()
            .move_to(x0, y0)
            .line_to(x1, y1)
            .stroke();
    }

    let draw_hand = |p: Painter, deg: f32, len: f32, width: f32, color: Hsla| -> Painter {
        let rad = -FRAC_PI_2 + deg.to_radians();
        p.stroke_color(color)
            .line_width(width)
            .begin_path()
            .move_to(cx, cy)
            .line_to(cx + len * rad.cos(), cy + len * rad.sin())
            .stroke()
    };

    painter = draw_hand(painter, hr * 30.0 + min * 0.5, 21.0, 3.5, palette.ink);
    painter = draw_hand(painter, min * 6.0, 29.0, 2.5, palette.ink);
    painter = draw_hand(painter, sec * 6.0, 32.0, 1.5, palette.accent);

    painter
        .fill_color(palette.accent)
        .begin_path()
        .arc(cx, cy, 3.0, 0.0, TAU)
        .fill()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dial_scale_and_readout_font_handle_multi_hour_sessions_cleanly() {
        let (s60, l60) = dial_scale(25 * 60);
        assert_eq!(s60, 3_600);
        assert_eq!(l60[11], "55");

        let (s120, l120) = dial_scale(120 * 60);
        assert_eq!(s120, 7_200);
        assert_eq!(l120[6], "60");
        assert_eq!(l120[11], "110");

        let (s12h, l12h) = dial_scale(8 * 3_600);
        assert_eq!(s12h, 43_200);
        assert_eq!(l12h[6], "6h");

        let (s24h, l24h) = dial_scale(24 * 3_600);
        assert_eq!(s24h, 86_400);
        assert_eq!(l24h[11], "22h");

        // Multi-hour HH:MM:SS.xx readout scales down strictly below MM:SS.xx so it stays inside the disc.
        let mmss_2 = dial_readout_font_px(372.0, 2, false, false);
        let hhmmss_2 = dial_readout_font_px(372.0, 2, true, false);
        let hhmmss_6_compact = dial_readout_font_px(372.0, 6, true, true);
        assert!(hhmmss_2 < mmss_2);
        assert!(hhmmss_6_compact >= 14.0 && hhmmss_6_compact < hhmmss_2);
    }
}
