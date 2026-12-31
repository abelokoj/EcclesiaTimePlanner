//! Clean v3 UI primitives built on `nsh-ui` tokens, spacing, radius, motion,
//! and components (`Button`, `Badge`, `Kbd`, `Progress`, `Separator`, `Spinner`)
//! bridged to all 10 Ecclesia themes via `nsh_ui::provide_theme_scope_with`.

use nsh_base::{button, input};
use nsh_core::prelude::*;
use nsh_ui::{
    BadgeVariant, ButtonVariant, Size, badge as ui_badge, button as ui_button, kbd as ui_kbd,
    progress as ui_progress_bar, separator as ui_sep, spinner as ui_spin,
};

use super::icons::{
    IconKind, TickmarkStyle, icon, icon_with_tick, play_icon_filled, tickmark_glyph,
};
use super::theme::{ProjectTone, ThemeId, radius};

/// Elevated v3 rounded panel container (`1px solid line`, continuous curve, `panel` surface).
pub(crate) fn panel_card(theme: Signal<ThemeId>) -> View {
    view()
        .rounded(px(radius::PANEL))
        .border_curve(BorderCurve::Continuous)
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

/// Primary theme-accent action button built on `nsh-ui` (`ButtonVariant::Default`, `Size::Md`).
pub(crate) fn primary_button(
    theme: Signal<ThemeId>,
    icon_kind: Option<IconKind>,
    label: impl IntoReactive<SharedString>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    ui_button()
        .variant(ButtonVariant::Default)
        .size(Size::Md)
        .on_press(move |_: &nsh_ui::PressEvent| on_press())
        .child(icon_kind.map(|k| icon(k, 16.0, move || theme.get().palette().on)))
        .child(
            text(label)
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().on),
        )
}

/// Subtle bordered secondary action button built on `nsh-ui` (`ButtonVariant::Outline`).
pub(crate) fn subtle_button(
    theme: Signal<ThemeId>,
    icon_kind: Option<IconKind>,
    label: impl IntoReactive<SharedString>,
    small: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    ui_button()
        .variant(ButtonVariant::Outline)
        .size(if small { Size::Sm } else { Size::Md })
        .on_press(move |_: &nsh_ui::PressEvent| on_press())
        .child(icon_kind.map(|k| {
            icon(k, if small { 14.0 } else { 16.0 }, move || {
                theme.get().palette().text
            })
        }))
        .child(
            text(label)
                .text_size(px(if small { 12.5 } else { 13.5 }))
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
        .on_press(on_press)
        .min_h(px(40.0))
        .px(px(20.0))
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .rounded(px(24.0))
        .bg(move || theme.get().palette().dark_btn_bg)
        .transition_colors()
        .hover(move |s| s.bg(move || theme.get().palette().dark_btn_hover))
        .active(|s| s.scale(0.97).opacity(0.90))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(icon_kind.map(|k| {
            if filled_play && k == IconKind::Play {
                play_icon_filled(15.0, move || theme.get().palette().dark_btn_on).into_element()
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

/// Compact square icon button built on `nsh-ui` (`icon_only`, `Outline` or `Ghost`, `Size::Sm`).
pub(crate) fn icon_button(
    theme: Signal<ThemeId>,
    icon_kind: IconKind,
    icon_px: f32,
    label: impl Into<SharedString>,
    bordered: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let label: SharedString = label.into();
    ui_button()
        .variant(if bordered {
            ButtonVariant::Outline
        } else {
            ButtonVariant::Ghost
        })
        .size(if icon_px >= 22.0 { Size::Md } else { Size::Sm })
        .icon_only(true)
        .accessibility_label(Some(label))
        .on_press(move |_: &nsh_ui::PressEvent| on_press())
        .child(icon(icon_kind, icon_px, move || {
            theme.get().palette().muted
        }))
}

/// Segmented control pill bar with concentric radii (`radius::WELL` outer, `radius::CHIP` inner).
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
        .border_curve(BorderCurve::Continuous)
        .bg(move || theme.get().palette().well);

    for (val, label) in options {
        let is_sel = move || current() == val;
        row = row.child(
            button()
                .accessibility_label(label)
                .selected(is_sel)
                .on_press(move || on_select(val))
                .px(px(12.0))
                .py(px(6.0))
                .rounded(px(radius::CHIP))
                .border_curve(BorderCurve::Continuous)
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() {
                        p.panel
                    } else {
                        p.well.opacity(0.0)
                    }
                })
                .transition_colors()
                .hover(move |s| {
                    s.bg(move || {
                        let p = theme.get().palette();
                        if is_sel() { p.panel } else { p.soft }
                    })
                })
                .active(|s| s.scale(0.98))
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
///
/// Defaults to a project-colored tinted fill for incomplete tasks (`!solid_open`) and the same
/// tinted fill with a crisp project-colored checkmark when completed (`!solid_done`). Users can
/// independently toggle solid fills for incomplete and completed states in Settings.
#[allow(clippy::too_many_arguments)]
pub(crate) fn checkbox_circle(
    theme: Signal<ThemeId>,
    tick_style: Signal<TickmarkStyle>,
    tone: Option<ProjectTone>,
    checked: impl Fn() -> bool + Copy + 'static,
    solid_open: impl Fn() -> bool + Copy + 'static,
    solid_done: impl Fn() -> bool + Copy + 'static,
    label: impl Into<SharedString>,
    on_toggle: impl Fn() + 'static,
) -> impl IntoElement {
    let label: SharedString = label.into();
    button()
        .accessibility_label(label)
        .selected(checked)
        .on_press(on_toggle)
        .w(px(36.0))
        .h(px(36.0))
        .flex_shrink(0.0)
        .items_center()
        .justify_center()
        .rounded(px(radius::PILL))
        .border(px(2.0))
        .border_color(move || {
            let p = theme.get().palette();
            if checked() {
                tone.map_or(p.green_fill, |t| t.habit_fill(p.is_dark))
            } else if solid_open() {
                tone.map_or(p.accent, |t| t.habit_fill(p.is_dark))
            } else {
                tone.map_or(p.box_border, |t| t.habit_soft_border(&p))
            }
        })
        .bg(move || {
            let p = theme.get().palette();
            if checked() {
                if solid_done() {
                    tone.map_or(p.green_fill, |t| t.habit_fill(p.is_dark))
                } else {
                    tone.map_or(p.green_soft, |t| t.habit_soft(&p))
                }
            } else if solid_open() {
                tone.map_or(p.accent, |t| t.habit_fill(p.is_dark))
            } else {
                tone.map_or(p.well, |t| t.habit_soft(&p))
            }
        })
        .transition_colors()
        .active(|s| s.scale(0.95))
        .hover(move |s| {
            s.border_color(move || {
                let p = theme.get().palette();
                tone.map_or(p.accent, |t| t.habit_fill(p.is_dark))
            })
        })
        .child(when(checked, move || {
            tickmark_glyph(
                move || tick_style.get(),
                21.0,
                move || {
                    let p = theme.get().palette();
                    if solid_done() {
                        tone.map_or(p.on_green, |t| t.habit_on_fill(p.is_dark))
                    } else {
                        tone.map_or(p.green_fill, |t| t.deep_for(&p))
                    }
                },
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

/// Compact recessed counter badge built on `nsh-ui` (`BadgeVariant::Secondary`, tabular digits).
pub(crate) fn count_pill(
    theme: Signal<ThemeId>,
    label: impl IntoReactive<SharedString>,
) -> impl IntoElement {
    ui_badge().variant(BadgeVariant::Secondary).child(
        text(label)
            .text_size(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .tabular_nums()
            .text_color(move || theme.get().palette().muted),
    )
}

/// Compact keyboard shortcut cap built on `nsh-ui::kbd`.
pub(crate) fn kbd_badge(label: &'static str) -> impl IntoElement {
    ui_kbd().child(
        text(label)
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM),
    )
}

/// Horizontal hairline divider built on `nsh-ui::separator`.
pub(crate) fn ui_divider() -> impl IntoElement {
    ui_sep()
}

/// Live activity spinner built on `nsh-ui::spinner`.
pub(crate) fn ui_spinner(size: Size, a11y_label: &'static str) -> impl IntoElement {
    ui_spin()
        .size(Some(size))
        .accessibility_label(Some(SharedString::from(a11y_label)))
}

/// Linear progress bar built on `nsh-ui::progress` (`ratio` in `0.0..=1.0`).
pub(crate) fn ui_progress(ratio: f32, a11y_label: &'static str) -> impl IntoElement {
    ui_progress_bar()
        .value((ratio.clamp(0.0, 1.0)) * 100.0)
        .accessibility_label(Some(SharedString::from(a11y_label)))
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
