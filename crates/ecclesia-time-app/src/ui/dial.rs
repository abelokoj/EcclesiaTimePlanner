//! Precision horological focus dial rendered natively on NSH `Canvas` (`DESIGN.md`).

use std::f32::consts::{FRAC_PI_2, TAU};

use nsh_core::{canvas::LineCap, prelude::*};

use super::theme::ThemeId;

/// Renders a Swiss-horology-inspired 60-tick radial focus dial with live progress sweep
/// and crisp tabular-numeral readout centered inside the ring.
pub(crate) fn focus_dial(
    theme: Signal<ThemeId>,
    progress: impl Fn() -> f32 + Copy + 'static,
    overtime: impl Fn() -> bool + Copy + 'static,
    readout: impl Fn() -> SharedString + 'static,
    subtitle: impl Fn() -> SharedString + 'static,
) -> impl IntoElement {
    let dial_size = 216.0_f32;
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
                let cx = dial_size / 2.0;
                let cy = dial_size / 2.0;
                let outer_r = dial_size / 2.0 - 8.0;
                let track_r = outer_r - 18.0;

                let mut painter = Painter::new().line_cap(LineCap::Round);

                // 60 precision horological minute tick marks around the bezel.
                for idx in 0..60_u32 {
                    let angle = -FRAC_PI_2 + (idx as f32 / 60.0) * TAU;
                    let major = idx % 5 == 0;
                    let inner = outer_r - if major { 9.0 } else { 4.5 };
                    let x0 = cx + inner * angle.cos();
                    let y0 = cy + inner * angle.sin();
                    let x1 = cx + outer_r * angle.cos();
                    let y1 = cy + outer_r * angle.sin();
                    painter = painter
                        .stroke_color(if major {
                            p_colors.ink_55
                        } else {
                            p_colors.line
                        })
                        .line_width(if major { 1.8 } else { 1.0 })
                        .begin_path()
                        .move_to(x0, y0)
                        .line_to(x1, y1)
                        .stroke();
                }

                // Recessed circular track ring.
                painter = painter
                    .stroke_color(p_colors.well)
                    .line_width(9.0)
                    .begin_path()
                    .arc(cx, cy, track_r, 0.0, TAU)
                    .stroke();

                // Active elapsed sweep arc.
                if frac > 0.001 || is_over {
                    let sweep = if is_over { TAU } else { frac * TAU };
                    let arc_color = if is_over {
                        p_colors.danger
                    } else {
                        p_colors.accent
                    };
                    painter = painter
                        .stroke_color(arc_color)
                        .line_width(9.0)
                        .begin_path()
                        .arc(cx, cy, track_r, -FRAC_PI_2, -FRAC_PI_2 + sweep)
                        .stroke();
                }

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
                            if overtime() { p.danger } else { p.ink }
                        }),
                )
                .child(
                    text(subtitle)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
}
