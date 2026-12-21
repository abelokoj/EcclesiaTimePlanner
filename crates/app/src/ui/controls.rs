//! Clean v3 UI primitives shared across all feature views and modals.
//!
//! Every visual token comes exclusively from [`super::theme`], with zero
//! centered dots or em dashes anywhere.

use nsh_base::{button, input};
use nsh_core::prelude::*;

use super::icons::{
    IconKind, TickmarkStyle, icon, icon_with_tick, play_icon_filled, tickmark_glyph,
};
use super::theme::{ProjectTone, ThemeId, radius};

/// Elevated v3 rounded panel container (`1px solid line`, `18px` radius, `panel` surface).
pub(crate) fn panel_card(theme: Signal<ThemeId>) -> View {
    view()
        .rounded(px(radius::PANEL))
        .bg(move || theme.get().palette().panel)
        .border_1()
        .border_color(move || theme.get().palette().line)
}

/// Top-of-view v3 page header with bold title, optional subtitle element, and right-aligned actions.
pub(crate) fn page_header(
    theme: Signal<ThemeId>,
    title: impl IntoReactive<SharedString>,
    subtitle: Option<AnyElement>,
    actions: impl IntoElement,
) -> impl IntoElement {
    view()
        .w_full()
        .min_h(px(60.0))
        .mb(px(24.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(14.0))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .gap(px(4.0))
                .child(
                    text(title)
                        .text_size(px(34.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(subtitle),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .flex_shrink(0.0)
                .child(actions),
        )
}

/// Primary terracotta / theme-accent button (`min_h 40px`, `10px` radius).
pub(crate) fn primary_button(
    theme: Signal<ThemeId>,
    icon_kind: Option<IconKind>,
    label: impl IntoReactive<SharedString>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .min_h(px(40.0))
        .px(px(16.0))
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .rounded(px(radius::CONTROL))
        .bg(move || theme.get().palette().accent)
        .transition_colors()
        .hover(move |s| s.bg(move || theme.get().palette().accent_hover))
        .active(|s| s.opacity(0.88))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(icon_kind.map(|k| icon(k, 16.0, move || theme.get().palette().on)))
        .child(
            text(label)
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().on),
        )
}

/// Subtle bordered panel button (`min_h 40px`, or `32px` when `small == true`).
pub(crate) fn subtle_button(
    theme: Signal<ThemeId>,
    icon_kind: Option<IconKind>,
    label: impl IntoReactive<SharedString>,
    small: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .min_h(px(if small { 32.0 } else { 40.0 }))
        .px(px(if small { 11.0 } else { 16.0 }))
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(7.0))
        .rounded(px(radius::CONTROL))
        .bg(move || theme.get().palette().panel)
        .border_1()
        .border_color(move || theme.get().palette().line)
        .transition_colors()
        .hover(move |s| s.bg(move || theme.get().palette().well))
        .active(|s| s.opacity(0.86))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(icon_kind.map(|k| {
            icon(k, if small { 14.0 } else { 16.0 }, move || {
                theme.get().palette().text
            })
        }))
        .child(
            text(label)
                .text_size(px(if small { 12.0 } else { 13.5 }))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme.get().palette().text),
        )
}

/// Deep botanical green pill CTA button used inside the Focus Scene Card (`#192d24`).
pub(crate) fn dark_pill_button(
    theme: Signal<ThemeId>,
    icon_kind: Option<IconKind>,
    filled_play: bool,
    label: impl IntoReactive<SharedString>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .min_h(px(41.0))
        .px(px(22.0))
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .rounded(px(25.0))
        .bg(move || theme.get().palette().dark_btn_bg)
        .transition_colors()
        .hover(move |s| s.bg(move || theme.get().palette().dark_btn_hover))
        .active(|s| s.opacity(0.88))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(icon_kind.map(|k| {
            if filled_play && k == IconKind::Play {
                play_icon_filled(15.0, move || theme.get().palette().dark_btn_on)
            } else {
                icon(k, 15.0, move || theme.get().palette().dark_btn_on)
            }
        }))
        .child(
            text(label)
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().dark_btn_on),
        )
}

/// Compact square icon button (`32x32px`, `8px` radius, optional subtle border/fill).
pub(crate) fn icon_button(
    theme: Signal<ThemeId>,
    icon_kind: IconKind,
    icon_px: f32,
    label: impl Into<SharedString>,
    bordered: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let label: SharedString = label.into();
    let mut btn = button()
        .accessibility_label(label)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .w(px(32.0))
        .h(px(32.0))
        .flex_shrink(0.0)
        .items_center()
        .justify_center()
        .rounded(px(radius::CHIP))
        .transition_colors()
        .hover(move |s| s.bg(move || theme.get().palette().well))
        .active(|s| s.opacity(0.82))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        });
    if bordered {
        btn = btn
            .bg(move || theme.get().palette().panel)
            .border_1()
            .border_color(move || theme.get().palette().line);
    }
    btn.child(icon(icon_kind, icon_px, move || {
        theme.get().palette().muted
    }))
}

/// Segmented control pill bar.
pub(crate) fn segmented_control<T>(
    theme: Signal<ThemeId>,
    options: Vec<(T, &'static str)>,
    current: impl Fn() -> T + Copy + 'static,
    on_select: impl Fn(T) + Copy + 'static,
) -> impl IntoElement
where
    T: Copy + PartialEq + 'static,
{
    let mut row = view()
        .flex_row()
        .items_center()
        .p(px(4.0))
        .gap(px(2.0))
        .rounded(px(radius::WELL))
        .bg(move || theme.get().palette().well);

    for (val, label) in options {
        let is_sel = move || current() == val;
        row = row.child(
            button()
                .accessibility_label(label)
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || on_select(val))
                .px(px(14.0))
                .py(px(7.0))
                .rounded(px(radius::CHIP))
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() {
                        p.panel
                    } else {
                        p.well.opacity(0.0)
                    }
                })
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(
                    text(label)
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.ink } else { p.muted }
                        }),
                ),
        );
    }
    row
}

/// Two-line-spanning circular completion checkbox (`36x36px`) rendering the active [`TickmarkStyle`].
pub(crate) fn checkbox_circle(
    theme: Signal<ThemeId>,
    tick_style: Signal<TickmarkStyle>,
    tone: Option<ProjectTone>,
    checked: impl Fn() -> bool + Copy + 'static,
    label: impl Into<SharedString>,
    on_toggle: impl Fn() + 'static,
) -> impl IntoElement {
    let label: SharedString = label.into();
    button()
        .accessibility_label(label)
        .selected(checked)
        .cursor(Cursor::Pointer)
        .on_press(on_toggle)
        .w(px(36.0))
        .h(px(36.0))
        .flex_shrink(0.0)
        .items_center()
        .justify_center()
        .rounded(px(radius::PILL))
        .border(px(1.5))
        .border_color(move || {
            let p = theme.get().palette();
            if checked() {
                tone.map_or(p.green_fill, ProjectTone::tone)
            } else {
                p.muted.opacity(0.55)
            }
        })
        .bg(move || {
            let p = theme.get().palette();
            if checked() {
                tone.map_or(p.green_fill, ProjectTone::tone)
            } else {
                p.panel.opacity(0.0)
            }
        })
        .hover(move |s| {
            s.border_color(move || {
                let p = theme.get().palette();
                tone.map_or(p.accent, ProjectTone::tone)
            })
        })
        .child(when(checked, move || {
            tickmark_glyph(
                move || tick_style.get(),
                21.0,
                move || theme.get().palette().on_green,
            )
        }))
}

/// Centered empty state box with CalendarCheck icon, title, and muted guidance subtitle.
pub(crate) fn empty_state(
    theme: Signal<ThemeId>,
    tick_style: Signal<TickmarkStyle>,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
) -> impl IntoElement {
    let title: SharedString = title.into();
    let subtitle: SharedString = subtitle.into();
    view()
        .w_full()
        .py(px(36.0))
        .px(px(16.0))
        .items_center()
        .justify_center()
        .gap(px(7.0))
        .child(icon_with_tick(
            IconKind::CalendarCheck,
            28.0,
            move || theme.get().palette().muted,
            move || tick_style.get(),
        ))
        .child(
            text(title)
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().text),
        )
        .child(when(
            {
                let has_sub = !subtitle.is_empty();
                move || has_sub
            },
            move || {
                text(subtitle.clone())
                    .text_size(px(13.0))
                    .text_color(move || theme.get().palette().muted)
            },
        ))
}

/// Panel section header row (`h2` title, optional badge/meta, spacer, optional right controls).
pub(crate) fn section_head(
    theme: Signal<ThemeId>,
    title: impl IntoReactive<SharedString>,
    badge: Option<AnyElement>,
    right: Option<AnyElement>,
) -> impl IntoElement {
    view()
        .w_full()
        .min_h(px(32.0))
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(
            text(title)
                .text_size(px(18.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(badge)
        .child(view().flex_1())
        .child(right)
}

/// Compact recessed counter badge (`well` background, tabular digits).
pub(crate) fn count_pill(
    theme: Signal<ThemeId>,
    label: impl IntoReactive<SharedString>,
) -> impl IntoElement {
    view()
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(radius::CHIP))
        .bg(move || theme.get().palette().well)
        .child(
            text(label)
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .tabular_nums()
                .text_color(move || theme.get().palette().muted),
        )
}

/// Styled controlled v3 text input (`base` fill, `line` border, `accent` focus ring).
pub(crate) fn text_input(
    theme: Signal<ThemeId>,
    placeholder: &'static str,
    value: Signal<String>,
    on_submit: impl Fn(&str) + 'static,
) -> impl IntoElement {
    input()
        .value(move || value.get())
        .on_change(move |raw: &str| value.set(raw.to_owned()))
        .on_submit(on_submit)
        .placeholder(placeholder)
        .placeholder_color(move || theme.get().palette().muted)
        .caret_color(move || theme.get().palette().accent)
        .min_h(px(40.0))
        .px(px(13.0))
        .py(px(9.0))
        .text_size(px(14.0))
        .text_color(move || theme.get().palette().ink)
        .bg(move || theme.get().palette().base)
        .rounded(px(radius::CONTROL))
        .border_1()
        .border_color(move || theme.get().palette().line)
        .focus(move |s| s.border_color(move || theme.get().palette().accent))
}

/// Styled controlled numeric input that auto-selects existing text on focus (`nsh 0.9`).
pub(crate) fn numeric_input(
    theme: Signal<ThemeId>,
    placeholder: &'static str,
    value: Signal<String>,
    on_submit: impl Fn(&str) + 'static,
) -> impl IntoElement {
    input()
        .value(move || value.get())
        .on_change(move |raw: &str| value.set(raw.to_owned()))
        .on_submit(on_submit)
        .select_text_on_focus(true)
        .placeholder(placeholder)
        .placeholder_color(move || theme.get().palette().muted)
        .caret_color(move || theme.get().palette().accent)
        .min_h(px(40.0))
        .px(px(13.0))
        .py(px(9.0))
        .text_size(px(14.0))
        .text_color(move || theme.get().palette().ink)
        .bg(move || theme.get().palette().base)
        .rounded(px(radius::CONTROL))
        .border_1()
        .border_color(move || theme.get().palette().line)
        .focus(move |s| s.border_color(move || theme.get().palette().accent))
}

/// Compact inline custom numeric entry box with trailing unit badge (`px`, `s`, `min`, `hr`, etc.)
/// sized to align cleanly alongside quick-pick preset chips.
#[allow(clippy::too_many_arguments)]
pub(crate) fn inline_unit_input(
    theme: Signal<ThemeId>,
    a11y_label: &'static str,
    unit_suffix: &'static str,
    input_width_px: f32,
    value: Signal<String>,
    is_custom_active: impl Fn() -> bool + Copy + 'static,
    on_change: impl Fn(&str) + 'static,
    on_submit: impl Fn(&str) + 'static,
) -> impl IntoElement {
    view()
        .h(px(29.0))
        .px(px(8.0))
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .rounded(px(radius::CHIP))
        .border_1()
        .border_color(move || {
            let p = theme.get().palette();
            if is_custom_active() { p.accent } else { p.line }
        })
        .bg(move || {
            let p = theme.get().palette();
            if is_custom_active() { p.tint } else { p.base }
        })
        .child(
            input()
                .label(a11y_label)
                .value(move || value.get())
                .on_change(on_change)
                .on_submit(on_submit)
                .select_text_on_focus(true)
                .placeholder("Custom")
                .placeholder_color(move || theme.get().palette().muted)
                .caret_color(move || theme.get().palette().accent)
                .w(px(input_width_px))
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .tabular_nums()
                .text_color(move || {
                    let p = theme.get().palette();
                    if is_custom_active() { p.accent } else { p.ink }
                }),
        )
        .child(
            text(unit_suffix)
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme.get().palette().muted),
        )
}
