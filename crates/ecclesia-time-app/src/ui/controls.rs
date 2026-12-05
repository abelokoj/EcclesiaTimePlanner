//! Styled UI primitives for Ecclesia Time Planner (`DESIGN.md`).
//!
//! Every feature screen composes exclusively from this module — never raw
//! `nsh_base` controls or raw hex colors.

use ecclesia_time_core::Priority;
use nsh_base::{PopoverEvent, button, input, popover};
use nsh_core::prelude::*;

use super::current_tickmark_shape;
use super::icons::{IconKind, icon, tickmark_badge, tickmark_indicator};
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
    label: impl Into<SharedString>,
    selected: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let label: SharedString = label.into();
    button()
        .accessibility_label(label.clone())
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
                .child(tickmark_indicator(
                    26.0,
                    current_tickmark_shape,
                    completed,
                    move || {
                        let p = theme.get().palette();
                        if completed() {
                            p.success
                        } else if urgent {
                            p.danger
                        } else {
                            p.ink_40
                        }
                    },
                    move || {
                        let p = theme.get().palette();
                        if completed() {
                            p.success
                        } else {
                            p.card.opacity(0.0)
                        }
                    },
                    move || theme.get().palette().on_accent,
                ))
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

/// Compact EcclesiaPDF-style control corner radius (`6 px`).
pub(crate) const COMPACT_CONTROL_RADIUS: f32 = 6.0;

/// Compact EcclesiaPDF-style popover dropdown selector (`h(34.0)` trigger with right-aligned
/// chevron, scrollable `max_h(280.0)` popup list, and active checkmark).
pub(crate) fn ec_dropdown<T>(
    theme: Signal<ThemeId>,
    accessibility_label: &'static str,
    width_px: f32,
    options: Vec<(T, SharedString)>,
    current: impl Fn() -> T + Copy + 'static,
    on_select: impl Fn(T) + Copy + 'static,
) -> impl IntoElement
where
    T: Copy + PartialEq + 'static,
{
    let open = signal(false);
    let label_lookup = options.clone();

    let trigger = button()
        .accessibility_label(accessibility_label)
        .cursor(Cursor::Pointer)
        .h(px(34.0))
        .min_w(px(width_px))
        .max_w(px((width_px + 48.0).max(width_px)))
        .px(px(10.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .rounded(px(COMPACT_CONTROL_RADIUS))
        .border_1()
        .border_color(move || theme.get().palette().line)
        .bg(move || theme.get().palette().paper)
        .hover(move |s| s.bg(move || theme.get().palette().well))
        .active(|s| s.opacity(0.84))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(
            text(move || {
                let active = current();
                label_lookup
                    .iter()
                    .find(|(val, _)| *val == active)
                    .map(|(_, label)| label.clone())
                    .unwrap_or_else(|| SharedString::from("Select"))
            })
            .flex_1()
            .min_w(px(0.0))
            .truncate()
            .text_size(crate::ui::fpx(13.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(move || theme.get().palette().ink),
        )
        .child(icon(IconKind::ChevronDown, 13.0, move || {
            theme.get().palette().ink_55
        }));

    popover()
        .open(move || Some(open.get()))
        .on_open_change(move |ev: &PopoverEvent| {
            if let PopoverEvent::OpenChange(next, _) = *ev {
                open.set(next);
            }
        })
        .placement(Placement::Bottom)
        .align(Align::End)
        .offset(px(4.0))
        .margin(px(8.0))
        .trigger(trigger)
        .child({
            let mut list = view().gap(px(2.0));
            for (val, label) in options {
                let selected = move || current() == val;
                list = list.child(
                    button()
                        .accessibility_label(label.clone())
                        .selected(selected)
                        .on_press(move || {
                            let _ = open.try_set(false);
                            on_select(val);
                        })
                        .cursor(Cursor::Pointer)
                        .w_full()
                        .h(px(32.0))
                        .px(px(10.0))
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .rounded(px(COMPACT_CONTROL_RADIUS))
                        .bg(move || {
                            let p = theme.get().palette();
                            if selected() {
                                p.accent_soft
                            } else {
                                p.card.opacity(0.0)
                            }
                        })
                        .hover(move |s| s.bg(move || theme.get().palette().well))
                        .focus_visible(move |s| {
                            s.outline(px(2.0))
                                .outline_color(move || theme.get().palette().accent)
                        })
                        .child(
                            text(label)
                                .flex_1()
                                .min_w(px(0.0))
                                .truncate()
                                .text_size(crate::ui::fpx(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if selected() { p.accent } else { p.ink }
                                }),
                        )
                        .child(
                            view()
                                .w(px(20.0))
                                .h(px(20.0))
                                .flex_shrink(0.0)
                                .items_center()
                                .justify_center()
                                .child(when(selected, move || {
                                    tickmark_badge(
                                        20.0,
                                        move || theme.get().palette().accent,
                                        move || theme.get().palette().on_accent,
                                    )
                                })),
                        ),
                );
            }

            view()
                .w(px((width_px + 24.0).max(200.0)))
                .p(px(4.0))
                .rounded(px(10.0))
                .border_1()
                .border_color(move || theme.get().palette().line)
                .bg(move || theme.get().palette().card)
                .shadow_lg()
                .child(scroll().max_h(px(280.0)).scrollbar(true).child(list))
        })
}

/// Compact EcclesiaPDF-style numeric entry + stepper box:
/// `[ − | <tabular input> unit | + ]` (`h(32.0)`, `CONTROL_RADIUS = 6px`).
///
/// Accepts direct keyboard entry (committed on Enter or blur and clamped to `min..=max`),
/// synchronizes automatically whenever external shortcuts update the value, and exposes
/// crisp `Decrease <name>` / `Increase <name>` stepper buttons.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ec_number_field(
    theme: Signal<ThemeId>,
    label: &'static str,
    get: impl Fn() -> i64 + Copy + 'static,
    set: impl Fn(i64) + Copy + 'static,
    min: i64,
    max: i64,
    step: i64,
    unit: &'static str,
) -> impl IntoElement {
    let draft = signal(untracked(get).to_string());
    let focused = signal(false);
    let input_ref = element_ref();

    effect(move || {
        let saved = get().clamp(min, max);
        if !focused.try_get().unwrap_or(false) {
            let formatted = saved.to_string();
            if untracked(|| draft.try_get()).as_deref() != Some(formatted.as_str()) {
                let _ = draft.try_set(formatted);
            }
        }
    });

    let commit = move || {
        let Some(raw) = untracked(|| draft.try_get()) else {
            return;
        };
        if let Ok(parsed) = raw.trim().parse::<i64>() {
            let clamped = parsed.clamp(min, max);
            let _ = draft.try_set(clamped.to_string());
            set(clamped);
        } else {
            let _ = draft.try_set(untracked(get).clamp(min, max).to_string());
        }
    };

    let step_by = move |delta: i64| {
        let next = untracked(get).saturating_add(delta).clamp(min, max);
        let _ = draft.try_set(next.to_string());
        set(next);
    };

    input_ref.on_focus_in(move || {
        let _ = focused.try_set(true);
    });
    input_ref.on_focus_out(move || {
        let _ = focused.try_set(false);
        commit();
    });

    view()
        .flex_row()
        .items_center()
        .h(px(32.0))
        .rounded(px(COMPACT_CONTROL_RADIUS))
        .border_1()
        .border_color(move || {
            let p = theme.get().palette();
            if focused.get() { p.accent } else { p.line }
        })
        .bg(move || theme.get().palette().paper)
        .overflow_hidden()
        .child(
            button()
                .accessibility_label(format!("Decrease {label}"))
                .on_press(move || step_by(-step))
                .w(px(26.0))
                .h_full()
                .flex_shrink(0.0)
                .items_center()
                .justify_center()
                .border_r_1()
                .border_color(move || theme.get().palette().line)
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .active(|s| s.opacity(0.75))
                .focus_visible(move |s| s.bg(move || theme.get().palette().accent_soft))
                .child(
                    text("−")
                        .text_size(crate::ui::fpx(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_70),
                ),
        )
        .child(
            input()
                .value(move || draft.get())
                .element_ref(&input_ref)
                .on_change(move |raw: &str| {
                    let _ = draft.try_set(raw.to_owned());
                })
                .on_submit(move |_: &str| commit())
                .label(label)
                .text_color(move || theme.get().palette().ink)
                .caret_color(move || theme.get().palette().accent)
                .text_size(crate::ui::fpx(13.0))
                .tabular_nums()
                .w(px(56.0))
                .px(px(8.0)),
        )
        .child(
            text(unit)
                .text_size(crate::ui::fpx(12.0))
                .text_color(move || theme.get().palette().ink_55)
                .pr(px(6.0)),
        )
        .child(
            button()
                .accessibility_label(format!("Increase {label}"))
                .on_press(move || step_by(step))
                .w(px(26.0))
                .h_full()
                .flex_shrink(0.0)
                .items_center()
                .justify_center()
                .border_l_1()
                .border_color(move || theme.get().palette().line)
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .active(|s| s.opacity(0.75))
                .focus_visible(move |s| s.bg(move || theme.get().palette().accent_soft))
                .child(
                    text("+")
                        .text_size(crate::ui::fpx(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_70),
                ),
        )
}

/// Compact EcclesiaPDF-style optional numeric entry box (`h(32.0)`): empty displays `placeholder`
/// (e.g. `"Never"`), typing a valid integer commits `Some(clamped)` live, clearing resets to `None`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ec_optional_number_field(
    theme: Signal<ThemeId>,
    label: &'static str,
    placeholder: &'static str,
    get: impl Fn() -> Option<i64> + Copy + 'static,
    set: impl Fn(Option<i64>) + Copy + 'static,
    min: i64,
    max: i64,
    unit: &'static str,
) -> impl IntoElement {
    let draft = signal(
        untracked(get)
            .map(|v| v.clamp(min, max).to_string())
            .unwrap_or_default(),
    );
    let focused = signal(false);
    let input_ref = element_ref();

    effect(move || {
        let saved = get().map(|v| v.clamp(min, max));
        if !focused.try_get().unwrap_or(false) {
            let formatted = saved.map(|v| v.to_string()).unwrap_or_default();
            if untracked(|| draft.try_get()).as_deref() != Some(formatted.as_str()) {
                let _ = draft.try_set(formatted);
            }
        }
    });

    let commit = move || {
        let Some(raw) = untracked(|| draft.try_get()) else {
            return;
        };
        if raw.trim().is_empty() {
            let _ = draft.try_set(String::new());
            set(None);
        } else if let Ok(parsed) = raw.trim().parse::<i64>() {
            let clamped = parsed.clamp(min, max);
            let _ = draft.try_set(clamped.to_string());
            set(Some(clamped));
        } else {
            let _ = draft.try_set(
                untracked(get)
                    .map(|v| v.clamp(min, max).to_string())
                    .unwrap_or_default(),
            );
        }
    };

    input_ref.on_focus_in(move || {
        let _ = focused.try_set(true);
    });
    input_ref.on_focus_out(move || {
        let _ = focused.try_set(false);
        commit();
    });

    view()
        .flex_row()
        .items_center()
        .h(px(32.0))
        .rounded(px(COMPACT_CONTROL_RADIUS))
        .border_1()
        .border_color(move || {
            let p = theme.get().palette();
            if focused.get() { p.accent } else { p.line }
        })
        .bg(move || theme.get().palette().paper)
        .overflow_hidden()
        .child(
            input()
                .value(move || draft.get())
                .element_ref(&input_ref)
                .placeholder(placeholder)
                .label(label)
                .on_change(move |raw: &str| {
                    let _ = draft.try_set(raw.to_owned());
                    if raw.trim().is_empty() {
                        set(None);
                    } else if let Ok(parsed) = raw.trim().parse::<i64>() {
                        set(Some(parsed.clamp(min, max)));
                    }
                })
                .on_submit(move |_: &str| commit())
                .text_color(move || theme.get().palette().ink)
                .placeholder_color(move || theme.get().palette().ink_55)
                .caret_color(move || theme.get().palette().accent)
                .text_size(crate::ui::fpx(13.0))
                .tabular_nums()
                .w(px(100.0))
                .px(px(10.0)),
        )
        .child(
            text(unit)
                .text_size(crate::ui::fpx(12.0))
                .text_color(move || theme.get().palette().ink_55)
                .pr(px(6.0)),
        )
        .child(when(
            move || get().is_some(),
            move || {
                button()
                    .accessibility_label(format!("Clear {label}"))
                    .on_press(move || {
                        let _ = draft.try_set(String::new());
                        set(None);
                    })
                    .w(px(24.0))
                    .h_full()
                    .flex_shrink(0.0)
                    .items_center()
                    .justify_center()
                    .border_l_1()
                    .border_color(move || theme.get().palette().line)
                    .hover(move |s| s.bg(move || theme.get().palette().well))
                    .active(|s| s.opacity(0.75))
                    .child(
                        text("×")
                            .text_size(crate::ui::fpx(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || theme.get().palette().ink_55),
                    )
            },
        ))
}
