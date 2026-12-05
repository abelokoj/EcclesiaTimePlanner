//! Bespoke horological Canvas clock faces & visualizations (`DESIGN.md`).
//!
//! Renders the Swiss Railway Analog Clock, tactile Split-Flap Flip Clock,
//! Radial 24-Hour Day Dial, and 24-Hour Peak Productivity Bar Histogram natively
//! on NSH `Canvas` with zero external image assets.

use std::f32::consts::{FRAC_PI_2, TAU};

use ecclesia_time_core::TimeBlock;
use nsh_core::{canvas::LineCap, prelude::*};

use super::theme::{ThemeId, radius};

/// Renders a Swiss Railway Analog Clock face (`hour`, `minute`, `second`) on `Canvas`.
pub(crate) fn swiss_analog_clock(
    theme: Signal<ThemeId>,
    time_hms: impl Fn() -> (u8, u8, u8) + Copy + 'static,
    size_px: f32,
) -> CanvasView {
    canvas(move || {
        let p = theme.get().palette();
        let (h, m, s) = time_hms();
        let cx = size_px / 2.0;
        let cy = size_px / 2.0;
        let r = size_px / 2.0 - 8.0;

        let mut painter = Painter::new()
            .line_cap(LineCap::Round)
            .fill_color(p.card)
            .begin_path()
            .arc(cx, cy, r, 0.0, TAU)
            .fill()
            .stroke_color(p.line)
            .line_width(1.5)
            .begin_path()
            .arc(cx, cy, r, 0.0, TAU)
            .stroke();

        // 60 precision minute & hour baton ticks.
        for idx in 0..60_u32 {
            let angle = -FRAC_PI_2 + (idx as f32 / 60.0) * TAU;
            let major = idx % 5 == 0;
            let inner = r - if major { 13.0 } else { 5.5 };
            let outer = r - 3.0;
            painter = painter
                .stroke_color(if major { p.ink } else { p.ink_40 })
                .line_width(if major { 2.6 } else { 1.0 })
                .begin_path()
                .move_to(cx + inner * angle.cos(), cy + inner * angle.sin())
                .line_to(cx + outer * angle.cos(), cy + outer * angle.sin())
                .stroke();
        }

        // Hour hand.
        let hour_angle = -FRAC_PI_2 + (((h % 12) as f32 + m as f32 / 60.0) / 12.0) * TAU;
        painter = painter
            .stroke_color(p.ink)
            .line_width(4.2)
            .begin_path()
            .move_to(cx - 10.0 * hour_angle.cos(), cy - 10.0 * hour_angle.sin())
            .line_to(
                cx + (r * 0.54) * hour_angle.cos(),
                cy + (r * 0.54) * hour_angle.sin(),
            )
            .stroke();

        // Minute hand.
        let min_angle = -FRAC_PI_2 + ((m as f32 + s as f32 / 60.0) / 60.0) * TAU;
        painter = painter
            .stroke_color(p.ink)
            .line_width(3.0)
            .begin_path()
            .move_to(cx - 12.0 * min_angle.cos(), cy - 12.0 * min_angle.sin())
            .line_to(
                cx + (r * 0.78) * min_angle.cos(),
                cy + (r * 0.78) * min_angle.sin(),
            )
            .stroke();

        // Iconic Swiss red/danger lollipop second hand.
        let sec_angle = -FRAC_PI_2 + (s as f32 / 60.0) * TAU;
        let tip_r = r * 0.72;
        painter = painter
            .stroke_color(p.danger)
            .line_width(1.6)
            .begin_path()
            .move_to(cx - 16.0 * sec_angle.cos(), cy - 16.0 * sec_angle.sin())
            .line_to(cx + tip_r * sec_angle.cos(), cy + tip_r * sec_angle.sin())
            .stroke()
            .fill_color(p.danger)
            .begin_path()
            .arc(
                cx + tip_r * sec_angle.cos(),
                cy + tip_r * sec_angle.sin(),
                4.2,
                0.0,
                TAU,
            )
            .fill()
            .begin_path()
            .arc(cx, cy, 3.6, 0.0, TAU)
            .fill();

        painter
    })
    .size(px(size_px))
}

/// Renders a tactile Split-Flap Desk Flip Clock readout (`HH : MM : SS`, plus `AM`/`PM` in 12-hour mode).
pub(crate) fn flip_clock_display(
    theme: Signal<ThemeId>,
    time_hms: impl Fn() -> (u8, u8, u8) + Copy + 'static,
    use_24h: Signal<bool>,
) -> impl IntoElement {
    let flap = move |digits: Box<dyn Fn() -> SharedString>| {
        view()
            .w(px(88.0))
            .h(px(96.0))
            .rounded(px(radius::WELL))
            .bg(move || theme.get().palette().well)
            .border_1()
            .border_color(move || theme.get().palette().line)
            .items_center()
            .justify_center()
            .relative()
            .child(
                text(digits)
                    .text_size(px(46.0))
                    .font_weight(FontWeight::BOLD)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink),
            )
            .child(
                view()
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(px(1.5))
                    .bg(move || theme.get().palette().paper),
            )
    };
    let sep = move || {
        text(":")
            .text_size(px(36.0))
            .font_weight(FontWeight::BOLD)
            .text_color(move || theme.get().palette().ink_40)
    };

    view()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(flap(Box::new(move || {
            let h = time_hms().0 % 24;
            let display_h = if use_24h.get() {
                h
            } else {
                match h % 12 {
                    0 => 12,
                    v => v,
                }
            };
            format!("{display_h:02}").into()
        })))
        .child(sep())
        .child(flap(Box::new(move || {
            format!("{:02}", time_hms().1).into()
        })))
        .child(sep())
        .child(flap(Box::new(move || {
            format!("{:02}", time_hms().2).into()
        })))
        .child(when(
            move || !use_24h.get(),
            move || {
                view()
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(radius::WELL))
                    .bg(move || theme.get().palette().accent_soft)
                    .border_1()
                    .border_color(move || theme.get().palette().accent)
                    .child(
                        text(move || if (time_hms().0 % 24) < 12 { "AM" } else { "PM" })
                            .text_size(px(18.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().accent),
                    )
            },
        ))
}

/// Renders a Structured-inspired Radial 24-Hour Day Dial showing scheduled time blocks
/// as luminous arcs around a 24-hour clock bezel.
pub(crate) fn radial_day_dial(
    theme: Signal<ThemeId>,
    blocks: Signal<Vec<TimeBlock>>,
    now_minute: impl Fn() -> u16 + Copy + 'static,
    size_px: f32,
) -> CanvasView {
    canvas(move || {
        let p = theme.get().palette();
        let cx = size_px / 2.0;
        let cy = size_px / 2.0;
        let r = size_px / 2.0 - 12.0;

        let mut painter = Painter::new()
            .line_cap(LineCap::Round)
            .stroke_color(p.well)
            .line_width(14.0)
            .begin_path()
            .arc(cx, cy, r - 8.0, 0.0, TAU)
            .stroke();

        // 24 hourly bezel notches.
        for hr in 0..24_u32 {
            let angle = -FRAC_PI_2 + (hr as f32 / 24.0) * TAU;
            let major = hr % 6 == 0;
            let inner = r + 2.0;
            let outer = r + if major { 8.0 } else { 5.0 };
            painter = painter
                .stroke_color(if major { p.ink_55 } else { p.line })
                .line_width(if major { 1.8 } else { 1.0 })
                .begin_path()
                .move_to(cx + inner * angle.cos(), cy + inner * angle.sin())
                .line_to(cx + outer * angle.cos(), cy + outer * angle.sin())
                .stroke();
        }

        // Scheduled time-block arcs.
        let list = blocks.get();
        for (idx, block) in list.iter().enumerate() {
            let a0 = -FRAC_PI_2 + (block.start_minute as f32 / 1440.0) * TAU;
            let a1 = -FRAC_PI_2 + (block.end_minute as f32 / 1440.0) * TAU;
            let arc_color = match idx % 3 {
                0 => p.accent,
                1 => p.success,
                _ => p.danger,
            };
            painter = painter
                .stroke_color(arc_color)
                .line_width(12.0)
                .begin_path()
                .arc(cx, cy, r - 8.0, a0, a1.max(a0 + 0.04))
                .stroke();
        }

        // Live "Now" indicator dot on the dial.
        let now_angle = -FRAC_PI_2 + (now_minute() as f32 / 1440.0) * TAU;
        painter = painter
            .fill_color(p.ink)
            .begin_path()
            .arc(
                cx + (r - 8.0) * now_angle.cos(),
                cy + (r - 8.0) * now_angle.sin(),
                4.0,
                0.0,
                TAU,
            )
            .fill();

        painter
    })
    .size(px(size_px))
}
