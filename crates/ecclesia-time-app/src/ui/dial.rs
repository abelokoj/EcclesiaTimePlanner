//! Exact v3 Focus Studio circular dial and World Clock analog face rendered on NSH `Canvas`.

use std::f32::consts::{FRAC_PI_2, TAU};

use nsh_base::button;
use nsh_core::{canvas::LineCap, prelude::*};

use super::icons::{IconKind, icon};
use super::theme::{ThemeId, ThemePalette};

/// Renders the v3 Focus Studio circular dial (`330x330` coordinate space):
/// outer hairline ring, 60 radial ticks (major every 5), accent progress sweep arc
/// starting at `-90 deg`, tracking knob with panel ring border, and centered
/// mode heading, clickable countdown readout, and task picker pill.
#[allow(clippy::too_many_arguments)]
pub(crate) fn focus_dial(
    theme: Signal<ThemeId>,
    size_px: f32,
    progress: impl Fn() -> f32 + Copy + 'static,
    mode_label: impl Fn() -> SharedString + 'static,
    countdown: impl Fn() -> SharedString + 'static,
    task_label: impl Fn() -> SharedString + 'static,
    on_press_duration: impl Fn() + 'static,
    on_press_task: impl Fn() + 'static,
) -> impl IntoElement {
    let countdown_font = (size_px * 0.165).clamp(40.0, 68.0);
    view()
        .w(px(size_px))
        .h(px(size_px))
        .relative()
        .items_center()
        .justify_center()
        .child(
            canvas(move || {
                let p = theme.get().palette();
                let s = size_px / 330.0;
                let q = progress().clamp(0.0, 1.0);
                let cx = 165.0_f32;
                let cy = 165.0_f32;
                let start = -FRAC_PI_2;

                let mut painter = Painter::new()
                    .scale(s, s)
                    .line_cap(LineCap::Round)
                    // Base outer ring (r=153, width=6)
                    .stroke_color(p.line)
                    .line_width(6.0)
                    .begin_path()
                    .arc(cx, cy, 153.0, 0.0, TAU)
                    .stroke();

                // 60 radial ticks around the dial (major every 5)
                for idx in 0..60_u16 {
                    let major = idx % 5 == 0;
                    let angle = start + (f32::from(idx) / 60.0) * TAU;
                    let r_out = 149.0_f32;
                    let r_in = r_out - if major { 15.0 } else { 8.0 };
                    let x0 = cx + r_out * angle.cos();
                    let y0 = cy + r_out * angle.sin();
                    let x1 = cx + r_in * angle.cos();
                    let y1 = cy + r_in * angle.sin();
                    painter = painter
                        .stroke_color(p.ink.opacity(if major { 0.80 } else { 0.29 }))
                        .line_width(if major { 3.0 } else { 2.0 })
                        .begin_path()
                        .move_to(x0, y0)
                        .line_to(x1, y1)
                        .stroke();
                }

                // Accent progress sweep arc (r=154, -90 deg clockwise)
                if q > 0.0005 {
                    let end_angle = start + q * TAU;
                    painter = painter
                        .stroke_color(p.accent)
                        .line_width(6.0)
                        .begin_path()
                        .arc(cx, cy, 154.0, start, end_angle)
                        .stroke();
                }

                // Accent tracking knob on r=154 with panel-colored border
                let knob_angle = start + q * TAU;
                let kx = cx + 154.0 * knob_angle.cos();
                let ky = cy + 154.0 * knob_angle.sin();
                painter
                    .fill_color(p.accent)
                    .begin_path()
                    .arc(kx, ky, 9.0, 0.0, TAU)
                    .fill()
                    .stroke_color(p.panel)
                    .line_width(3.0)
                    .begin_path()
                    .arc(kx, ky, 9.0, 0.0, TAU)
                    .stroke()
            })
            .w(px(size_px))
            .h(px(size_px)),
        )
        .child(
            view()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .px(px(28.0))
                .child(
                    text(mode_label)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().muted),
                )
                .child(
                    button()
                        .accessibility_label("Change duration")
                        .cursor(Cursor::Pointer)
                        .on_press(on_press_duration)
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded(px(10.0))
                        .hover(move |s| s.bg(move || theme.get().palette().well))
                        .child(
                            text(countdown)
                                .text_size(px(countdown_font))
                                .font_weight(FontWeight::SEMIBOLD)
                                .tabular_nums()
                                .text_color(move || theme.get().palette().ink),
                        ),
                )
                .child(
                    button()
                        .accessibility_label("Select task")
                        .cursor(Cursor::Pointer)
                        .on_press(on_press_task)
                        .max_w(px(size_px * 0.72))
                        .px(px(10.0))
                        .py(px(5.0))
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .rounded(px(8.0))
                        .hover(move |s| s.bg(move || theme.get().palette().well))
                        .child(
                            text(task_label)
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .text_color(move || theme.get().palette().text),
                        )
                        .child(icon(IconKind::ChevronDown, 14.0, move || {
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
