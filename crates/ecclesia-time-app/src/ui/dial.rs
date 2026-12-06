//! Precision 3D Tactile Rung & Swiss-horology 60-tick rotary dial rendered natively on NSH `Canvas`.
//!
//! Matches the Rung hardware aesthetic 1:1:
//! - Digital counting area above the dial: bold vermilion `MM:SS` paired with live 6-digit
//!   **microseconds** (`.000000`) and elapsed sub-timer (`00:00.000000`).
//! - Outer `0, 5, 10, …, 55` perimeter numbers around 60 precision radial tick marks.
//! - Subtle inner guide ring with vermilion step-cue trigger dots (`AFTER START` / `BEFORE END`).
//! - Tactile **3D elevated floating circular center Play/Pause button** with multi-layer
//!   directional ambient drop shadow and crisp vermilion Play triangle / Pause bars.
//! - Selectable [`FocusDialVariant::SweepHand`] variant adding a live **Swiss vermilion sweep
//!   second hand** with counterweight tail and center pivot jewel sweeping continuously in time.

use std::f32::consts::{FRAC_PI_2, TAU};

use nsh_base::button;
use nsh_core::{canvas::LineCap, prelude::*};

use super::theme::ThemeId;
use crate::state::{FocusDialVariant, RungStepAnchor, RungStepCue};

/// Renders the 3D tactile Rung 60-tick rotary dial with microsecond counting readout,
/// outer `0..55` indices, clickable 3D floating Play/Pause center cap, and selectable
/// `60-Tick Ring` vs. `Sweep Second Hand` variant.
#[allow(clippy::too_many_arguments)]
pub(crate) fn focus_dial(
    theme: Signal<ThemeId>,
    variant: Signal<FocusDialVariant>,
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
                let p_colors = theme.get().palette();
                let active_variant = variant.get();
                let frac = progress().clamp(0.0, 1.0);
                let is_over = overtime();
                let rem_min = remaining_minutes().min(60);
                let target_min = target_minutes().clamp(1, 60);
                let sec_frac = second_hand_fraction().rem_euclid(1.0);
                let outer_r = 124.0_f32;
                let guide_r = 100.0_f32;

                let mut painter = Painter::new().line_cap(LineCap::Round);

                // Subtle thin inner guide ring (matching Rung prototype).
                painter = painter
                    .stroke_color(p_colors.line)
                    .line_width(1.2)
                    .begin_path()
                    .arc(cx, cy, guide_r, 0.0, TAU)
                    .stroke();

                // Active subtle progress highlight along the guide ring.
                if frac > 0.001 || is_over {
                    let sweep = if is_over { TAU } else { frac * TAU };
                    painter = painter
                        .stroke_color(if is_over {
                            p_colors.danger.opacity(0.45)
                        } else {
                            p_colors.rung_vermilion.opacity(0.32)
                        })
                        .line_width(2.2)
                        .begin_path()
                        .arc(cx, cy, guide_r, -FRAC_PI_2, -FRAC_PI_2 + sweep)
                        .stroke();
                }

                // 60 precision Rung radial ticks around the bezel.
                for idx in 0..60_u16 {
                    let angle = -FRAC_PI_2 + (f32::from(idx) / 60.0) * TAU;
                    let major = idx % 5 == 0;
                    let active_tick = idx > 0 && idx <= rem_min;
                    let inner = outer_r - if major { 15.0 } else { 8.5 };
                    let x0 = cx + inner * angle.cos();
                    let y0 = cy + inner * angle.sin();
                    let x1 = cx + outer_r * angle.cos();
                    let y1 = cy + outer_r * angle.sin();
                    let tick_color = if active_tick || is_over {
                        p_colors.rung_vermilion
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

                // Perimeter step-cue trigger dots sitting cleanly on the inner guide ring.
                let cues = steps.get();
                for cue in &cues {
                    let trigger_min = match cue.anchor {
                        RungStepAnchor::AfterStart => target_min.saturating_sub(cue.minutes).max(1),
                        RungStepAnchor::BeforeEnd => cue.minutes.min(target_min).max(1),
                    };
                    let angle = -FRAC_PI_2 + (f32::from(trigger_min) / 60.0) * TAU;
                    let mx = cx + guide_r * angle.cos();
                    let my = cy + guide_r * angle.sin();
                    painter = painter
                        .fill_color(p_colors.rung_vermilion)
                        .begin_path()
                        .arc(mx, my, 4.4, 0.0, TAU)
                        .fill();
                }

                // Multi-layered soft 3D elevation shadow beneath the tactile circular center cap
                // (creates the authentic soft-sculpted Rung 3D floating hardware button feel).
                let cap_r = if active_variant == FocusDialVariant::SweepHand {
                    38.0_f32
                } else {
                    54.0_f32
                };
                for (dy, spread, alpha) in [
                    (16.0_f32, 16.0_f32, 0.035_f32),
                    (12.0, 11.0, 0.045),
                    (8.0, 7.0, 0.060),
                    (4.0, 3.5, 0.075),
                ] {
                    painter = painter
                        .fill_color(black().opacity(alpha))
                        .begin_path()
                        .arc(cx, cy + dy, cap_r + spread, 0.0, TAU)
                        .fill();
                }

                // Soft upper-left ambient rim highlight for sculpted 3D depth.
                painter = painter
                    .fill_color(p_colors.card)
                    .begin_path()
                    .arc(cx, cy, cap_r, 0.0, TAU)
                    .fill()
                    .stroke_color(p_colors.line.opacity(0.65))
                    .line_width(1.1)
                    .begin_path()
                    .arc(cx, cy, cap_r, 0.0, TAU)
                    .stroke();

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
                        .stroke_color(black().opacity(0.14))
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

                    // Center pivot jewel ring around the 3D tactile center button.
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
                            let rem_min = remaining_minutes().min(60);
                            if (minute_val > 0 && minute_val <= rem_min) || overtime() {
                                p.rung_vermilion
                            } else {
                                p.ink_55
                            }
                        }),
                ),
        );
    }

    // Clickable 3D Floating Center Play / Pause Hardware Cap.
    dial_stage = dial_stage.child(
        button()
            .accessibility_label(toggle_label)
            .on_press(on_toggle)
            .cursor(Cursor::Pointer)
            .w(move || {
                if variant.get() == FocusDialVariant::SweepHand {
                    px(72.0)
                } else {
                    px(104.0)
                }
            })
            .h(move || {
                if variant.get() == FocusDialVariant::SweepHand {
                    px(72.0)
                } else {
                    px(104.0)
                }
            })
            .rounded(px(52.0))
            .bg(move || theme.get().palette().card)
            .border_1()
            .border_color(move || theme.get().palette().line.opacity(0.65))
            .shadow_xl()
            .items_center()
            .justify_center()
            .active(|s| s.opacity(0.88))
            .child(
                canvas(move || {
                    let color = theme.get().palette().rung_vermilion;
                    let running = is_running();
                    let p = Painter::new().fill_color(color);
                    if running {
                        // Crisp vermilion twin rounded Pause bars (exact match to screenshot).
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
    );

    view()
        .w_full()
        .items_center()
        .gap(px(14.0))
        .child(
            // Digital counting area above the dial: bold vermilion MM:SS + live .xxxxxx microseconds
            // + elapsed time with microseconds + status subtitle.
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
                                .text_size(px(19.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .tabular_nums()
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if overtime() {
                                        p.danger.opacity(0.80)
                                    } else {
                                        p.rung_vermilion.opacity(0.78)
                                    }
                                }),
                        ),
                )
                .child(
                    text(elapsed_readout)
                        .text_size(px(14.5))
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
