//! Precision 3D Tactile Rung & Swiss-horology 60-tick rotary dial rendered natively on NSH `Canvas`.
//!
//! Matches the Rung hardware aesthetic 1:1:
//! - Digital counting area above the dial: bold vermilion `MM:SS` paired with configurable
//!   0..=6 digit **microseconds** (20% enlarged tabular typography) and elapsed sub-timer.
//! - Outer `0, 5, 10, …, 55` perimeter numbers around 60 precision radial tick marks.
//! - Subtle inner guide ring with vermilion step-cue trigger dots (`AFTER START` / `BEFORE END`).
//! - Tactile **3D elevated floating circular center Play/Pause button** with multi-layer
//!   directional ambient drop shadow and crisp vermilion Play triangle / Pause bars.
//! - Selectable [`FocusDialVariant::SweepHand`] variant adding a live **Swiss vermilion sweep
//!   second hand** with counterweight tail, plus optional **stylish Braun/Swiss tapered baton
//!   Hour & Minute hands** with luminous tip inlays and soft 3D drop shadows.

use std::f32::consts::{FRAC_PI_2, TAU};

use nsh_base::button;
use nsh_core::{canvas::LineCap, prelude::*};

use super::theme::ThemeId;
use crate::state::{DialTrailStyle, FocusDialVariant, RungStepAnchor, RungStepCue};

/// Draws a stylish tapered Braun/Swiss horological baton hand with a soft 3D drop shadow
/// and a luminous tip inlay stripe.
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

    // Soft 3D cast shadow slightly below the sculpted hand.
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

    // Crisp luminous centerline inlay running toward the tip (Braun BN0032 / Swiss Railway touch).
    let lume_start = (length * 0.42).max(20.0);
    let lume_end = (length - 6.0).max(lume_start + 4.0);
    painter
        .stroke_color(lume_color)
        .line_width((tip_half_w * 0.95).max(1.4))
        .begin_path()
        .move_to(cx + lume_start * cos_a, cy + lume_start * sin_a)
        .line_to(cx + lume_end * cos_a, cy + lume_end * sin_a)
        .stroke()
}

/// Renders the 3D tactile Rung 60-tick rotary dial with configurable microsecond counting readout,
/// outer `0..55` indices, curved-arc progress trail (`0` -> moving red tracker dot -> red endstop),
/// clickable 3D floating Play/Pause center cap, selectable `60-Tick Ring` vs. `Sweep Second Hand`
/// variant, and optional stylish Braun/Swiss Hour & Minute hands.
#[allow(clippy::too_many_arguments)]
pub(crate) fn focus_dial(
    theme: Signal<ThemeId>,
    variant: Signal<FocusDialVariant>,
    trail_style: Signal<DialTrailStyle>,
    show_hour_minute_hands: Signal<bool>,
    hour_hand_fraction: impl Fn() -> f32 + Copy + 'static,
    minute_hand_fraction: impl Fn() -> f32 + Copy + 'static,
    is_running: impl Fn() -> bool + Copy + 'static,
    on_toggle: impl Fn() + Copy + 'static,
    toggle_label: &'static str,
    progress: impl Fn() -> f32 + Copy + 'static,
    remaining_minutes: impl Fn() -> u16 + Copy + 'static,
    target_minutes: impl Fn() -> u16 + Copy + 'static,
    second_hand_fraction: impl Fn() -> f32 + Copy + 'static,
    steps: Signal<Vec<RungStepCue>>,
    overtime: impl Fn() -> bool + Copy + 'static,
    readout: impl Fn() -> SharedString + 'static,
    micros_suffix: impl Fn() -> SharedString + 'static,
    elapsed_readout: impl Fn() -> SharedString + 'static,
    subtitle: impl Fn() -> SharedString + 'static,
) -> impl IntoElement {
    let dial_size = 308.0_f32;
    let cx = dial_size / 2.0;
    let cy = dial_size / 2.0;
    let num_r = 141.0_f32;
    let label_box = 24.0_f32;

    let mut dial_stage = view()
        .size(px(dial_size))
        .items_center()
        .justify_center()
        .relative()
        .child(
            canvas(move || {
                let t_id = theme.get();
                let p_colors = t_id.palette();
                let is_dark = t_id.is_dark();
                let active_variant = variant.get();
                let active_trail = trail_style.get();
                let hands_on = show_hour_minute_hands.get();
                let compact_cap = active_variant == FocusDialVariant::SweepHand || hands_on;
                let frac = progress().clamp(0.0, 1.0);
                let is_over = overtime();
                let _rem_min = remaining_minutes().min(60);
                let target_min = target_minutes().clamp(1, 60);
                let target_f = f32::from(target_min);
                let elapsed_f = if is_over {
                    target_f
                } else {
                    (target_f * frac).clamp(0.0, target_f)
                };
                let start_angle = -FRAC_PI_2;
                let cur_angle = start_angle + (elapsed_f / 60.0) * TAU;
                let end_angle = start_angle + (target_f / 60.0) * TAU;
                let sec_frac = second_hand_fraction().rem_euclid(1.0);
                let outer_r = 124.0_f32;
                let guide_r = 100.0_f32;
                let accent_red = if is_over {
                    p_colors.danger
                } else {
                    p_colors.rung_vermilion
                };

                let mut painter = Painter::new().line_cap(LineCap::Round);

                // Subtle thin full inner guide ring.
                painter = painter
                    .stroke_color(p_colors.line.opacity(0.8))
                    .line_width(1.2)
                    .begin_path()
                    .arc(cx, cy, guide_r, 0.0, TAU)
                    .stroke();

                // 60 precision Rung radial ticks around the bezel:
                // passed ticks (0..=elapsed) glow solid vermilion; remaining target ticks (elapsed..=target) glow soft vermilion.
                for idx in 0..60_u16 {
                    let angle = start_angle + (f32::from(idx) / 60.0) * TAU;
                    let major = idx % 5 == 0;
                    let idx_f = f32::from(idx);
                    let in_goal = idx > 0 && idx <= target_min;
                    let passed = idx > 0 && idx_f <= elapsed_f + 0.05;
                    let inner = outer_r - if major { 15.0 } else { 8.5 };
                    let x0 = cx + inner * angle.cos();
                    let y0 = cy + inner * angle.sin();
                    let x1 = cx + outer_r * angle.cos();
                    let y1 = cy + outer_r * angle.sin();
                    let tick_color = if passed || is_over {
                        accent_red
                    } else if in_goal {
                        accent_red.opacity(if major { 0.58 } else { 0.34 })
                    } else if major {
                        p_colors.ink_55
                    } else {
                        p_colors.line
                    };
                    painter = painter
                        .stroke_color(tick_color)
                        .line_width(if major { 2.5 } else { 1.3 })
                        .begin_path()
                        .move_to(x0, y0)
                        .line_to(x1, y1)
                        .stroke();
                }

                // Curved-arc progress trail connector from 0 -> moving red tracker dot -> target red endstop.
                let start_x = cx + guide_r * start_angle.cos();
                let start_y = cy + guide_r * start_angle.sin();
                let cur_x = cx + guide_r * cur_angle.cos();
                let cur_y = cy + guide_r * cur_angle.sin();
                let end_x = cx + guide_r * end_angle.cos();
                let end_y = cy + guide_r * end_angle.sin();
                let card_bg = if is_dark {
                    p_colors.well
                } else {
                    p_colors.card
                };

                match active_trail {
                    DialTrailStyle::SolidTrail => {
                        // Option 1 (Default): Dashed target runway ahead of moving dot -> ringed red endstop.
                        let rem_span = end_angle - cur_angle;
                        if rem_span > 0.03 {
                            let dash_len = 0.055_f32;
                            let gap_len = 0.060_f32;
                            let mut a = cur_angle + 0.04;
                            while a < end_angle - 0.04 {
                                let a_end = (a + dash_len).min(end_angle - 0.03);
                                if a_end > a {
                                    painter = painter
                                        .stroke_color(accent_red.opacity(0.48))
                                        .line_width(2.6)
                                        .begin_path()
                                        .arc(cx, cy, guide_r, a, a_end)
                                        .stroke();
                                }
                                a += dash_len + gap_len;
                            }
                        }
                        // Solid glowing vermilion trail from 0 -> moving tracker dot.
                        if cur_angle - start_angle > 0.015 {
                            painter = painter
                                .stroke_color(accent_red.opacity(0.22))
                                .line_width(7.2)
                                .begin_path()
                                .arc(cx, cy, guide_r, start_angle, cur_angle)
                                .stroke()
                                .stroke_color(accent_red)
                                .line_width(3.8)
                                .begin_path()
                                .arc(cx, cy, guide_r, start_angle, cur_angle)
                                .stroke();
                        }
                        // Subtle 0 anchor dot.
                        painter = painter
                            .fill_color(accent_red.opacity(0.70))
                            .begin_path()
                            .arc(start_x, start_y, 2.8, 0.0, TAU)
                            .fill();
                        // Stationary red bullseye endstop button at target_min.
                        painter = painter
                            .fill_color(accent_red.opacity(0.20))
                            .begin_path()
                            .arc(end_x, end_y, 9.6, 0.0, TAU)
                            .fill()
                            .fill_color(accent_red)
                            .begin_path()
                            .arc(end_x, end_y, 6.2, 0.0, TAU)
                            .fill()
                            .fill_color(white())
                            .begin_path()
                            .arc(end_x, end_y, 2.2, 0.0, TAU)
                            .fill();
                        // Raised 3D moving red tracker button.
                        painter = painter
                            .fill_color(black().opacity(0.24))
                            .begin_path()
                            .arc(cur_x, cur_y + 2.0, 6.8, 0.0, TAU)
                            .fill()
                            .fill_color(accent_red)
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
                            .stroke_color(accent_red.opacity(0.32))
                            .line_width(1.7)
                            .begin_path()
                            .arc(cx, cy, guide_r, start_angle, end_angle)
                            .stroke();
                        // Tapered comet-fade trail intensifying right up to the moving dot.
                        let span = cur_angle - start_angle;
                        if span > 0.02 {
                            let segs = 16_u16;
                            for s in 0..segs {
                                let t0 = f32::from(s) / f32::from(segs);
                                let t1 = f32::from(s + 1) / f32::from(segs);
                                let a0 = start_angle + span * t0;
                                let a1 = start_angle + span * t1;
                                let sw = 1.6 + t1 * 4.0;
                                let op = 0.14 + t1 * 0.86;
                                painter = painter
                                    .stroke_color(accent_red.opacity(op))
                                    .line_width(sw)
                                    .begin_path()
                                    .arc(cx, cy, guide_r, a0, a1)
                                    .stroke();
                            }
                        }
                        // Pinned red endstop at target_min (radial bar + cap).
                        let pin_in_x = cx + (guide_r - 7.5) * end_angle.cos();
                        let pin_in_y = cy + (guide_r - 7.5) * end_angle.sin();
                        let pin_out_x = cx + (guide_r + 7.5) * end_angle.cos();
                        let pin_out_y = cy + (guide_r + 7.5) * end_angle.sin();
                        painter = painter
                            .stroke_color(accent_red)
                            .line_width(2.6)
                            .begin_path()
                            .move_to(pin_in_x, pin_in_y)
                            .line_to(pin_out_x, pin_out_y)
                            .stroke()
                            .fill_color(accent_red)
                            .begin_path()
                            .arc(end_x, end_y, 6.0, 0.0, TAU)
                            .fill();
                        // Glowing 3D moving red beacon.
                        painter = painter
                            .fill_color(accent_red.opacity(0.24))
                            .begin_path()
                            .arc(cur_x, cur_y, 11.2, 0.0, TAU)
                            .fill()
                            .fill_color(black().opacity(0.24))
                            .begin_path()
                            .arc(cur_x, cur_y + 1.8, 6.6, 0.0, TAU)
                            .fill()
                            .fill_color(accent_red)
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
                            .line_width(10.5)
                            .begin_path()
                            .arc(cx, cy, guide_r, start_angle, end_angle)
                            .stroke()
                            .stroke_color(accent_red.opacity(0.22))
                            .line_width(7.6)
                            .begin_path()
                            .arc(cx, cy, guide_r, start_angle, end_angle)
                            .stroke();
                        // Solid elapsed fill + crisp specular highlight arc.
                        if cur_angle - start_angle > 0.015 {
                            painter = painter
                                .stroke_color(accent_red)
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
                        // Stationary red endstop cap at target_min.
                        painter = painter
                            .fill_color(accent_red)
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
                            .arc(cur_x, cur_y + 2.2, 8.0, 0.0, TAU)
                            .fill()
                            .fill_color(accent_red)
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

                // Perimeter step-cue trigger dots sitting cleanly slightly inside the track.
                let cues = steps.get();
                for cue in &cues {
                    let trigger_min = match cue.anchor {
                        RungStepAnchor::AfterStart => cue.minutes.min(target_min).max(1),
                        RungStepAnchor::BeforeEnd => target_min.saturating_sub(cue.minutes).max(1),
                    };
                    let angle = start_angle + (f32::from(trigger_min) / 60.0) * TAU;
                    let mx = cx + (guide_r - 12.0) * angle.cos();
                    let my = cy + (guide_r - 12.0) * angle.sin();
                    painter = painter
                        .fill_color(accent_red.opacity(0.85))
                        .begin_path()
                        .arc(mx, my, 3.6, 0.0, TAU)
                        .fill();
                }

                // Optional stylish Braun / Swiss tapered baton Hour & Minute hands!
                if hands_on {
                    let h_angle = -FRAC_PI_2 + hour_hand_fraction().rem_euclid(1.0) * TAU;
                    let m_angle = -FRAC_PI_2 + minute_hand_fraction().rem_euclid(1.0) * TAU;
                    let lume = if is_dark {
                        p_colors.paper
                    } else {
                        p_colors.card
                    };
                    // Hour hand (shorter, bolder tapered baton).
                    painter = draw_baton_hand(
                        painter,
                        cx,
                        cy,
                        h_angle,
                        72.0,
                        16.0,
                        4.2,
                        2.6,
                        p_colors.ink,
                        lume,
                    );
                    // Minute hand (longer, sleek tapered baton reaching inner tick tips).
                    painter = draw_baton_hand(
                        painter,
                        cx,
                        cy,
                        m_angle,
                        104.0,
                        20.0,
                        3.2,
                        1.8,
                        p_colors.ink_70,
                        p_colors.accent,
                    );
                }

                // In Sweep Second Hand variant, render the precision Swiss/Braun vermilion
                // second hand sweeping smoothly around the 60-tick dial in real time!
                if active_variant == FocusDialVariant::SweepHand {
                    let hand_angle = -FRAC_PI_2 + sec_frac * TAU;
                    let tip_r = outer_r - 12.0;
                    let tail_r = 26.0;
                    let tip_x = cx + tip_r * hand_angle.cos();
                    let tip_y = cy + tip_r * hand_angle.sin();
                    let tail_x = cx - tail_r * hand_angle.cos();
                    let tail_y = cy - tail_r * hand_angle.sin();

                    // Subtle soft 3D drop shadow cast by the elevated sweep second hand.
                    painter = painter
                        .stroke_color(black().opacity(0.16))
                        .line_width(3.0)
                        .begin_path()
                        .move_to(tail_x, tail_y + 3.0)
                        .line_to(tip_x, tip_y + 3.0)
                        .stroke();

                    // Vermilion precision needle shaft.
                    painter = painter
                        .stroke_color(p_colors.rung_vermilion)
                        .line_width(2.4)
                        .begin_path()
                        .move_to(tail_x, tail_y)
                        .line_to(tip_x, tip_y)
                        .stroke();

                    // Counterweight circular lug at tail.
                    painter = painter
                        .fill_color(p_colors.rung_vermilion)
                        .begin_path()
                        .arc(tail_x, tail_y, 3.8, 0.0, TAU)
                        .fill();
                }

                // Multi-layered soft 3D elevation shadow beneath the tactile circular center cap
                // (tuned for unmistakable 3D depth in both Light and Dark themes).
                let cap_r = if compact_cap { 36.0_f32 } else { 52.0_f32 };
                let shadow_boost = if is_dark { 2.4_f32 } else { 1.0_f32 };
                for (dy, spread, base_alpha) in [
                    (16.0_f32, 16.0_f32, 0.045_f32),
                    (11.0, 11.0, 0.060),
                    (7.0, 6.5, 0.085),
                    (3.5, 2.5, 0.110),
                ] {
                    painter = painter
                        .fill_color(black().opacity((base_alpha * shadow_boost).min(0.42)))
                        .begin_path()
                        .arc(cx, cy + dy, cap_r + spread, 0.0, TAU)
                        .fill();
                }

                // Sculpted 3D hardware cap disc + subtle top specular bevel ring.
                let cap_fill = if is_dark {
                    p_colors.well
                } else {
                    p_colors.card
                };
                let bevel_color = if is_dark {
                    white().opacity(0.14)
                } else {
                    p_colors.line.opacity(0.75)
                };
                painter = painter
                    .fill_color(cap_fill)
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
                        .stroke_color(p_colors.rung_vermilion.opacity(0.45))
                        .line_width(1.6)
                        .begin_path()
                        .arc(cx, cy, cap_r - 3.5, 0.0, TAU)
                        .stroke();
                }

                painter
            })
            .size(px(dial_size)),
        );

    // Outer numeric perimeter markers (`0, 5, 10, ..., 55`) matching the Rung screenshot 1:1.
    for step in 0..12_u16 {
        let minute_val = step * 5;
        let angle = -FRAC_PI_2 + (f32::from(minute_val) / 60.0) * TAU;
        let left = cx + num_r * angle.cos() - label_box / 2.0;
        let top = cy + num_r * angle.sin() - label_box / 2.0;
        dial_stage = dial_stage.child(
            view()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(label_box))
                .h(px(label_box))
                .items_center()
                .justify_center()
                .pointer_events(PointerEvents::None)
                .child(
                    text(format!("{minute_val}"))
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(move || {
                            let p = theme.get().palette();
                            let target_min = target_minutes().clamp(1, 60);
                            if (minute_val > 0 && minute_val <= target_min) || overtime() {
                                p.rung_vermilion
                            } else {
                                p.ink_55
                            }
                        }),
                ),
        );
    }

    // Clickable 3D Floating Center Play / Pause Hardware Cap: strictly centered over the 308x308 dial.
    dial_stage = dial_stage.child(
        view()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .pointer_events(PointerEvents::BoxNone)
            .child(
                button()
                    .accessibility_label(toggle_label)
                    .on_press(on_toggle)
                    .pointer_events(PointerEvents::Auto)
                    .cursor(Cursor::Pointer)
                    .w(move || {
                        if variant.get() == FocusDialVariant::SweepHand
                            || show_hour_minute_hands.get()
                        {
                            px(72.0)
                        } else {
                            px(104.0)
                        }
                    })
                    .h(move || {
                        if variant.get() == FocusDialVariant::SweepHand
                            || show_hour_minute_hands.get()
                        {
                            px(72.0)
                        } else {
                            px(104.0)
                        }
                    })
                    .rounded(px(52.0))
                    .bg(move || {
                        let t = theme.get();
                        let p = t.palette();
                        if t.is_dark() { p.well } else { p.card }
                    })
                    .border_1()
                    .border_color(move || {
                        let t = theme.get();
                        if t.is_dark() {
                            white().opacity(0.14)
                        } else {
                            t.palette().line.opacity(0.75)
                        }
                    })
                    .shadow_xl()
                    .items_center()
                    .justify_center()
                    .active(|s| s.opacity(0.86))
                    .child(
                        canvas(move || {
                            let color = theme.get().palette().rung_vermilion;
                            let running = is_running();
                            let p = Painter::new().fill_color(color);
                            if running {
                                // Crisp vermilion twin Pause bars (exact match to screenshot).
                                p.begin_path()
                                    .move_to(7.0, 5.0)
                                    .line_to(11.2, 5.0)
                                    .line_to(11.2, 23.0)
                                    .line_to(7.0, 23.0)
                                    .close_path()
                                    .move_to(16.8, 5.0)
                                    .line_to(21.0, 5.0)
                                    .line_to(21.0, 23.0)
                                    .line_to(16.8, 23.0)
                                    .close_path()
                                    .fill()
                            } else {
                                // Crisp vermilion Play triangle.
                                p.begin_path()
                                    .move_to(9.0, 5.5)
                                    .line_to(22.5, 14.0)
                                    .line_to(9.0, 22.5)
                                    .close_path()
                                    .fill()
                            }
                        })
                        .size(px(28.0)),
                    ),
            ),
    );

    view()
        .w_full()
        .items_center()
        .gap(px(14.0))
        .child(
            // Digital counting area above the dial: bold vermilion MM:SS + +20% enlarged microseconds
            // + elapsed sub-timer + status subtitle.
            view()
                .items_center()
                .gap(px(4.0))
                .child(
                    view()
                        .flex_row()
                        .items_baseline()
                        .justify_center()
                        .gap(px(2.0))
                        .child(
                            text(readout)
                                .text_size(px(48.0))
                                .font_weight(FontWeight::BOLD)
                                .tabular_nums()
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if overtime() {
                                        p.danger
                                    } else {
                                        p.rung_vermilion
                                    }
                                }),
                        )
                        .child(
                            text(micros_suffix)
                                .text_size(px(48.0))
                                .font_weight(FontWeight::BOLD)
                                .tabular_nums()
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if overtime() {
                                        p.danger.opacity(0.84)
                                    } else {
                                        p.rung_vermilion.opacity(0.82)
                                    }
                                }),
                        ),
                )
                .child(
                    text(elapsed_readout)
                        .text_size(px(15.0))
                        .font_weight(FontWeight::MEDIUM)
                        .tabular_nums()
                        .text_color(move || theme.get().palette().ink_55),
                )
                .child(
                    text(subtitle)
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(dial_stage)
}
