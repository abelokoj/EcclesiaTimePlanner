//! Styled UI primitives for Ecclesia Time Planner (`DESIGN.md`).
//!
//! Every feature screen composes exclusively from this module — never raw
//! `nsh_base` controls or raw hex colors.

use ecclesia_time_core::Priority;
use nsh_base::{button, input};
use nsh_core::prelude::*;

use super::icons::{IconKind, icon};
use super::theme::{ThemeId, radius};

/// Visual prominence variant for [`ec_button`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonTone {
    /// High-contrast primary accent button.
    Primary,
    /// Subtle surface button with crisp hairline border.
    Secondary,
    /// Destructive / urgent accent button.
    Danger,
}

/// Primary styled button primitive wrapping `nsh_base::button` with keyboard focus
/// ring, accessible press feedback, and reactive theme tokens.
pub(crate) fn ec_button(
    theme: Signal<ThemeId>,
    tone: ButtonTone,
    label: impl IntoReactive<SharedString>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_press)
        .min_h(px(36.0))
        .px(px(14.0))
        .py(px(7.0))
        .items_center()
        .justify_center()
        .rounded(px(radius::CONTROL))
        .border_1()
        .border_color(move || {
            let p = theme.get().palette();
            match tone {
                ButtonTone::Primary => p.accent,
                ButtonTone::Secondary => p.line,
                ButtonTone::Danger => p.danger,
            }
        })
        .bg(move || {
            let p = theme.get().palette();
            match tone {
                ButtonTone::Primary => p.accent,
                ButtonTone::Secondary => p.card,
                ButtonTone::Danger => p.danger,
            }
        })
        .hover(move |s| {
            s.bg(move || {
                let p = theme.get().palette();
                match tone {
                    ButtonTone::Primary => p.accent.opacity(0.92),
                    ButtonTone::Secondary => p.well,
                    ButtonTone::Danger => p.danger.opacity(0.92),
                }
            })
        })
        .active(|s| s.opacity(0.82))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(
            text(label)
                .text_size(crate::ui::fpx(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    let p = theme.get().palette();
                    match tone {
                        ButtonTone::Primary | ButtonTone::Danger => p.on_accent,
                        ButtonTone::Secondary => p.ink,
                    }
                }),
        )
}

/// Styled controlled text input wrapping `nsh_base::input`.
pub(crate) fn ec_input(
    theme: Signal<ThemeId>,
    placeholder: &'static str,
    value: Signal<String>,
    on_submit: impl Fn(&str) + 'static,
) -> impl IntoElement {
    input()
        .value(move || value.get())
        .on_change(move |text: &str| value.set(text.to_owned()))
        .on_submit(on_submit)
        .placeholder(placeholder)
        .placeholder_color(move || theme.get().palette().ink_55)
        .caret_color(move || theme.get().palette().accent)
        .min_h(px(38.0))
        .px(px(12.0))
        .py(px(7.0))
        .text_size(crate::ui::fpx(13.5))
        .text_color(move || theme.get().palette().ink)
        .bg(move || theme.get().palette().well)
        .rounded(px(radius::CONTROL))
        .border_1()
        .border_color(move || theme.get().palette().line)
        .focus(move |s| s.border_color(move || theme.get().palette().accent))
}

/// Compact pill segment tab button for sub-view switching.
pub(crate) fn ec_pill_tab(
    theme: Signal<ThemeId>,
    label: &'static str,
    selected: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .accessibility_label(label)
        .selected(selected)
        .on_press(on_press)
        .min_h(px(32.0))
        .px(px(12.0))
        .py(px(5.0))
        .items_center()
        .justify_center()
        .rounded(px(radius::PILL))
        .bg(move || {
            let p = theme.get().palette();
            if selected() { p.accent_soft } else { p.well }
        })
        .active(|s| s.opacity(0.8))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(
            text(label)
                .text_size(crate::ui::fpx(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    let p = theme.get().palette();
                    if selected() { p.accent } else { p.ink_70 }
                }),
        )
}

/// Semantic tone for [`ec_badge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BadgeTone {
    /// Quiet recessed metadata badge.
    Neutral,
    /// Accent highlight badge.
    Accent,
    /// Urgent / P1 priority badge.
    Danger,
    /// Completed / on-track badge.
    Success,
}

/// Compact monospace/tabular pill badge.
pub(crate) fn ec_badge(
    theme: Signal<ThemeId>,
    tone: BadgeTone,
    label: impl IntoReactive<SharedString>,
) -> impl IntoElement {
    view()
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(radius::PILL))
        .bg(move || {
            let p = theme.get().palette();
            match tone {
                BadgeTone::Neutral => p.well,
                BadgeTone::Accent => p.accent_soft,
                BadgeTone::Danger => p.danger_soft,
                BadgeTone::Success => p.success_soft,
            }
        })
        .child(
            text(label)
                .text_size(crate::ui::fpx(11.0))
                .font_weight(FontWeight::MEDIUM)
                .tabular_nums()
                .text_color(move || {
                    let p = theme.get().palette();
                    match tone {
                        BadgeTone::Neutral => p.ink_70,
                        BadgeTone::Accent => p.accent,
                        BadgeTone::Danger => p.danger,
                        BadgeTone::Success => p.success,
                    }
                }),
        )
}

/// Clean single-elevation card container (`1px` hairline border, `16px` radius).
pub(crate) fn ec_card(theme: Signal<ThemeId>) -> View {
    view()
        .p(px(20.0))
        .rounded(px(radius::CARD))
        .bg(move || theme.get().palette().card)
        .border_1()
        .border_color(move || theme.get().palette().line)
}

/// Crisp horizontal progress bar (`0.0..=1.0`).
pub(crate) fn ec_progress_bar(
    theme: Signal<ThemeId>,
    fraction: impl Fn() -> f32 + Copy + 'static,
    tone: BadgeTone,
) -> impl IntoElement {
    view()
        .w_full()
        .h(px(7.0))
        .rounded(px(radius::PILL))
        .bg(move || theme.get().palette().well)
        .overflow_hidden()
        .child(
            view()
                .h_full()
                .w(move || percentage(fraction().clamp(0.0, 1.0)))
                .rounded(px(radius::PILL))
                .bg(move || {
                    let p = theme.get().palette();
                    match tone {
                        BadgeTone::Neutral => p.ink_55,
                        BadgeTone::Accent => p.accent,
                        BadgeTone::Danger => p.danger,
                        BadgeTone::Success => p.success,
                    }
                }),
        )
}

/// Tactile theme selector chip displaying a dual-tone paper/accent swatch dot.
pub(crate) fn ec_theme_chip(theme: Signal<ThemeId>, candidate: ThemeId) -> impl IntoElement {
    let preview = candidate.palette();
    button()
        .accessibility_label(format!("Theme {}", candidate.label()))
        .selected(move || theme.get() == candidate)
        .on_press(move || theme.set(candidate))
        .min_h(px(34.0))
        .px(px(10.0))
        .py(px(6.0))
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .rounded(px(radius::CONTROL))
        .border_1()
        .border_color(move || {
            let p = theme.get().palette();
            if theme.get() == candidate {
                p.accent
            } else {
                p.line
            }
        })
        .bg(move || {
            let p = theme.get().palette();
            if theme.get() == candidate {
                p.accent_soft
            } else {
                p.card
            }
        })
        .active(|s| s.opacity(0.8))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(
            view()
                .size(px(14.0))
                .rounded(px(7.0))
                .bg(preview.paper)
                .border_2()
                .border_color(preview.accent),
        )
        .child(
            text(candidate.label())
                .text_size(crate::ui::fpx(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme.get().palette().ink),
        )
}

/// Display fields for a single [`ec_task_row`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TaskRowSpec {
    pub(crate) title: SharedString,
    pub(crate) time_slot: Option<SharedString>,
    pub(crate) project: SharedString,
    pub(crate) priority: Priority,
    pub(crate) estimate_minutes: u16,
}

/// Interactive task row with tactile circular completion checkbox and metadata badges.
pub(crate) fn ec_task_row(
    theme: Signal<ThemeId>,
    spec: TaskRowSpec,
    completed: impl Fn() -> bool + Copy + 'static,
    on_toggle: impl Fn() + 'static,
) -> impl IntoElement {
    let urgent = spec.priority == Priority::P1;
    let toggle_label: SharedString = format!("Toggle {}", spec.title).into();
    button()
        .accessibility_label(toggle_label)
        .on_press(on_toggle)
        .w_full()
        .px(px(14.0))
        .py(px(12.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .rounded(px(radius::WELL))
        .bg(move || {
            let p = theme.get().palette();
            if completed() {
                p.well.opacity(0.65)
            } else {
                p.card
            }
        })
        .border_1()
        .border_color(move || theme.get().palette().line)
        .hover(move |s| s.bg(move || theme.get().palette().well))
        .active(|s| s.opacity(0.85))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(
            view()
                .flex_1()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(
                    view()
                        .size(px(22.0))
                        .rounded(px(11.0))
                        .items_center()
                        .justify_center()
                        .border_2()
                        .border_color(move || {
                            let p = theme.get().palette();
                            if completed() {
                                p.success
                            } else if urgent {
                                p.danger
                            } else {
                                p.ink_40
                            }
                        })
                        .bg(move || {
                            let p = theme.get().palette();
                            if completed() {
                                p.success
                            } else {
                                p.card.opacity(0.0)
                            }
                        })
                        .child(icon(IconKind::Check, 13.0, move || {
                            let p = theme.get().palette();
                            if completed() {
                                p.on_accent
                            } else {
                                p.card.opacity(0.0)
                            }
                        })),
                )
                .child(
                    view()
                        .flex_1()
                        .gap(px(3.0))
                        .child(
                            text(spec.title)
                                .text_size(crate::ui::fpx(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if completed() { p.ink_55 } else { p.ink }
                                }),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(spec.time_slot.map(|slot| {
                                    text(slot)
                                        .text_size(crate::ui::fpx(11.5))
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().ink_55)
                                }))
                                .child(
                                    text(spec.project)
                                        .text_size(crate::ui::fpx(11.5))
                                        .text_color(move || theme.get().palette().ink_55),
                                ),
                        ),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(ec_badge(
                    theme,
                    if urgent {
                        BadgeTone::Danger
                    } else {
                        BadgeTone::Neutral
                    },
                    spec.priority.badge(),
                ))
                .child(ec_badge(
                    theme,
                    BadgeTone::Neutral,
                    format!("{}m", spec.estimate_minutes),
                )),
        )
}
