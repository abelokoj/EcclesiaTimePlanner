//! Precision Rung & Swiss-horology 60-tick rotary focus dial rendered natively on NSH `Canvas`.
//!
//! Renders 60 major/minor radial bezel ticks (with active remaining minutes illuminated in
//! Braun/Rung international vermilion), perimeter step-cue trigger dots (`AFTER START` /
//! `BEFORE END`), and a tactile circular center readout cap.

use std::f32::consts::{FRAC_PI_2, TAU};

use nsh_core::{canvas::LineCap, prelude::*};

use super::theme::ThemeId;
use crate::state::{RungStepAnchor, RungStepCue};

/// Renders the Rung-inspired 60-tick radial focus dial with illuminated active minute ticks,
/// perimeter step-cue trigger markers, and a crisp central tabular-numeral readout.
#[allow(clippy::too_many_arguments)]
pub(crate) fn focus_dial(
    theme: Signal<ThemeId>,
    progress: impl Fn() -> f32 + Copy + 'static,
    remaining_minutes: impl Fn() -> u16 + Copy + 'static,
    target_minutes: impl Fn() -> u16 + Copy + 'static,
    steps: Signal<Vec<RungStepCue>>,
    overtime: impl Fn() -> bool + Copy + 'static,
    readout: impl Fn() -> SharedString + 'static,
    subtitle: impl Fn() -> SharedString + 'static,
) -> impl IntoElement {
    let dial_size = 248.0_f32;
    view()
        .size(px(dial_size))
        .items_center()
        .justify_center()
        .relative()
        .child(
            canvas(move || {
                let p_colors = theme.get().palette();
                let frac = progress().clamp(0.0, 1.0);
                let is_over = overtime();
                let rem_min = remaining_minutes().min(60);
                let target_min = target_minutes().clamp(1, 60);
                let cx = dial_size / 2.0;
                let cy = dial_size / 2.0;
                let outer_r = dial_size / 2.0 - 10.0;
                let track_r = outer_r - 22.0;

                let mut painter = Painter::new().line_cap(LineCap::Round);

                // 60 precision Rung minute tick marks around the bezel.
                // Ticks within `1..=rem_min` glow in Braun/Rung international vermilion.
                for idx in 0..60_u16 {
                    let angle = -FRAC_PI_2 + (f32::from(idx) / 60.0) * TAU;
                    let major = idx % 5 == 0;
                    let active_tick = idx > 0 && idx <= rem_min;
                    let inner = outer_r - if major { 13.0 } else { 7.0 };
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
                        .line_width(if major { 2.4 } else { 1.3 })
                        .begin_path()
                        .move_to(x0, y0)
                        .line_to(x1, y1)
                        .stroke();
                }

                // Perimeter step-cue trigger dots (`AFTER START` / `BEFORE END`).
                let cues = steps.get();
                for cue in &cues {
                    let trigger_min = match cue.anchor {
                        RungStepAnchor::AfterStart => target_min.saturating_sub(cue.minutes).max(1),
                        RungStepAnchor::BeforeEnd => cue.minutes.min(target_min).max(1),
                    };
                    let angle = -FRAC_PI_2 + (f32::from(trigger_min) / 60.0) * TAU;
                    let marker_r = outer_r - 17.5;
                    let mx = cx + marker_r * angle.cos();
                    let my = cy + marker_r * angle.sin();
                    painter = painter
                        .fill_color(p_colors.rung_vermilion)
                        .begin_path()
                        .arc(mx, my, 3.6, 0.0, TAU)
                        .fill();
                }

                // Subtle recessed circular track ring.
                painter = painter
                    .stroke_color(p_colors.well)
                    .line_width(7.0)
                    .begin_path()
                    .arc(cx, cy, track_r, 0.0, TAU)
                    .stroke();

                // Active elapsed sweep arc.
                if frac > 0.001 || is_over {
                    let sweep = if is_over { TAU } else { frac * TAU };
                    let arc_color = if is_over {
                        p_colors.danger
                    } else {
                        p_colors.rung_vermilion
                    };
                    painter = painter
                        .stroke_color(arc_color)
                        .line_width(7.0)
                        .begin_path()
                        .arc(cx, cy, track_r, -FRAC_PI_2, -FRAC_PI_2 + sweep)
                        .stroke();
                }

                // Tactile raised circular center cap (Braun/Rung hardware disc).
                let cap_r = track_r - 12.0;
                painter = painter
                    .fill_color(p_colors.card)
                    .begin_path()
                    .arc(cx, cy, cap_r, 0.0, TAU)
                    .fill()
                    .stroke_color(p_colors.line)
                    .line_width(1.2)
                    .begin_path()
                    .arc(cx, cy, cap_r, 0.0, TAU)
                    .stroke();

                painter
            })
            .size(px(dial_size)),
        )
        .child(
            view()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .gap(px(4.0))
                .pointer_events(PointerEvents::None)
                .child(
                    text(readout)
                        .text_size(px(36.0))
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
                    text(subtitle)
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
}
