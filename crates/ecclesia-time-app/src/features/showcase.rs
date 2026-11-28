//! Phase 0 Horological Design System Showcase (`DESIGN.md` §4).
//!
//! Demonstrates the 6 runtime-swappable themes, drift-free `FocusTimer` dial
//! backed by `RunningAnchor`, and interactive daily task slate.

use std::time::Duration;

use ecclesia_clocks::{FocusPhase, FocusPreset, FocusTimer};
use ecclesia_temporal::AbsoluteInstant;
use ecclesia_time_core::{TaskItem, phase0_sample_tasks, summarize_minutes};
use nsh_base::button;
use nsh_core::prelude::*;

use crate::ui::{
    controls::{
        BadgeTone, ButtonTone, TaskRowSpec, ec_badge, ec_button, ec_card, ec_task_row,
        ec_theme_chip,
    },
    dial::focus_dial,
    icons::{IconKind, icon},
    theme::{ThemeId, radius},
};

/// Top-level workspace navigation sections previewed in the Phase 0 rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
enum Section {
    #[default]
    Today,
    Focus,
    Clocks,
    Habits,
}

impl Section {
    const fn all() -> [Self; 4] {
        [Self::Today, Self::Focus, Self::Clocks, Self::Habits]
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Focus => "Focus",
            Self::Clocks => "Clocks",
            Self::Habits => "Habits",
        }
    }

    const fn icon(self) -> IconKind {
        match self {
            Self::Today => IconKind::CheckSquare,
            Self::Focus => IconKind::Target,
            Self::Clocks => IconKind::Clock,
            Self::Habits => IconKind::Flame,
        }
    }
}

fn now_instant() -> AbsoluteInstant {
    AbsoluteInstant::from_utc_ms(nsh_core::time::unix_ms() as i64)
}

/// Interactive Phase 0 Horological Design System Showcase.
#[component]
pub(crate) fn Showcase() -> impl IntoElement {
    let initial_theme = if dark() { ThemeId::Ink } else { ThemeId::Paper };
    let theme = signal(initial_theme);
    let active_section = signal(Section::Today);
    let focus = signal(FocusTimer::new(FocusPreset::Pomodoro));
    let clock_now = signal(now_instant());
    let tasks = signal(phase0_sample_tasks());

    // Adaptive 4 Hz tick while a focus timer is running; obeys `Clock::manual()` in tests.
    let _ticker = set_interval(Duration::from_millis(250), move || {
        if focus.with_untracked(FocusTimer::is_running) {
            clock_now.set(now_instant());
        }
    });

    view()
        .flex_1()
        .flex_row()
        .bg(move || theme.get().palette().paper)
        .text_color(move || theme.get().palette().ink)
        .child(nav_rail(theme, active_section))
        .child(
            scroll().flex_1().child(
                view()
                    .p(px(28.0))
                    .gap(px(24.0))
                    .child(header_bar(theme, active_section))
                    .child(theme_selector_strip(theme))
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(20.0))
                            .items_start()
                            .child(focus_panel(theme, focus, clock_now))
                            .child(today_slate_panel(theme, tasks)),
                    ),
            ),
        )
}

fn nav_rail(theme: Signal<ThemeId>, active: Signal<Section>) -> impl IntoElement {
    view()
        .w(px(196.0))
        .p(px(16.0))
        .gap(px(6.0))
        .bg(move || theme.get().palette().card)
        .border_r_1()
        .border_color(move || theme.get().palette().line)
        .child(
            view()
                .px(px(10.0))
                .pt(px(6.0))
                .pb(px(16.0))
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(icon(IconKind::Clock, 20.0, move || {
                    theme.get().palette().accent
                }))
                .child(
                    text("Ecclesia")
                        .text_size(crate::ui::fpx(16.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme.get().palette().ink),
                ),
        )
        .children(Section::all().into_iter().map(move |section| {
            button()
                .accessibility_label(section.label())
                .selected(move || active.get() == section)
                .on_press(move || active.set(section))
                .h(px(38.0))
                .px(px(12.0))
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .rounded(px(radius::CONTROL))
                .bg(move || {
                    let p = theme.get().palette();
                    if active.get() == section {
                        p.accent_soft
                    } else {
                        p.card.opacity(0.0)
                    }
                })
                .hover(move |s| {
                    s.bg(move || {
                        let p = theme.get().palette();
                        if active.get() == section {
                            p.accent_soft
                        } else {
                            p.well
                        }
                    })
                })
                .active(|s| s.opacity(0.8))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(icon(section.icon(), 16.0, move || {
                    let p = theme.get().palette();
                    if active.get() == section {
                        p.accent
                    } else {
                        p.ink_55
                    }
                }))
                .child(
                    text(section.label())
                        .text_size(crate::ui::fpx(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            let p = theme.get().palette();
                            if active.get() == section {
                                p.accent
                            } else {
                                p.ink
                            }
                        }),
                )
        }))
        .child(view().flex_1())
        .child(
            view()
                .px(px(10.0))
                .py(px(10.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().well)
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(icon(IconKind::Shield, 15.0, move || {
                    theme.get().palette().success
                }))
                .child(
                    text("Local-First Vault")
                        .text_size(crate::ui::fpx(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_70),
                ),
        )
}

fn header_bar(theme: Signal<ThemeId>, active: Signal<Section>) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .child(
            view()
                .gap(px(4.0))
                .child(
                    text(move || format!("Ecclesia Time Planner — {}", active.get().label()))
                        .text_size(crate::ui::fpx(26.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text("Private, local-first horological workspace · Phase 0 Design System")
                        .text_size(crate::ui::fpx(13.5))
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(ec_badge(theme, BadgeTone::Accent, move || {
            format!("Theme: {}", theme.get().label())
        }))
}

fn theme_selector_strip(theme: Signal<ThemeId>) -> impl IntoElement {
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .children(
            ThemeId::all()
                .into_iter()
                .map(move |candidate| ec_theme_chip(theme, candidate)),
        )
}

fn focus_panel(
    theme: Signal<ThemeId>,
    focus: Signal<FocusTimer>,
    clock_now: Signal<AbsoluteInstant>,
) -> impl IntoElement {
    ec_card(theme)
        .w(px(336.0))
        .gap(px(18.0))
        .items_center()
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("Deep Focus")
                        .text_size(crate::ui::fpx(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    let timer = focus.get();
                    match timer.phase() {
                        FocusPhase::Focus => format!("Sessions: {}", timer.completed_sessions()),
                        FocusPhase::Break => "Break".to_owned(),
                    }
                })),
        )
        .child(
            view()
                .flex_row()
                .gap(px(6.0))
                .children(FocusPreset::all().into_iter().map(move |preset| {
                    button()
                        .accessibility_label(preset.label())
                        .selected(move || focus.get().preset() == preset)
                        .on_press(move || {
                            clock_now.set(now_instant());
                            focus.update(|timer| timer.select_preset(preset));
                        })
                        .h(px(30.0))
                        .px(px(10.0))
                        .items_center()
                        .justify_center()
                        .rounded(px(radius::PILL))
                        .bg(move || {
                            let p = theme.get().palette();
                            if focus.get().preset() == preset {
                                p.accent_soft
                            } else {
                                p.well
                            }
                        })
                        .active(|s| s.opacity(0.8))
                        .child(
                            text(preset.short_label())
                                .text_size(crate::ui::fpx(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .tabular_nums()
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if focus.get().preset() == preset {
                                        p.accent
                                    } else {
                                        p.ink_70
                                    }
                                }),
                        )
                })),
        )
        .child(focus_dial(
            theme,
            move || focus.get().progress(clock_now.get()),
            move || focus.get().is_overtime(clock_now.get()),
            move || focus.get().format_readout(clock_now.get()).into(),
            move || {
                let timer = focus.get();
                let state = if timer.is_running() {
                    "Running"
                } else {
                    "Ready"
                };
                format!("{} · {}", timer.preset().short_label(), state).into()
            },
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    move || {
                        if focus.get().is_running() {
                            "Pause"
                        } else {
                            "Start Focus"
                        }
                    },
                    move || {
                        let now = now_instant();
                        clock_now.set(now);
                        focus.update(|timer| timer.toggle(now));
                    },
                ))
                .child(ec_button(theme, ButtonTone::Secondary, "+5m", move || {
                    focus.update(|timer| timer.extend(Duration::from_secs(5 * 60)));
                }))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Reset",
                    move || {
                        clock_now.set(now_instant());
                        focus.update(FocusTimer::reset);
                    },
                )),
        )
}

fn today_slate_panel(theme: Signal<ThemeId>, tasks: Signal<Vec<TaskItem>>) -> impl IntoElement {
    let initial_items = tasks.get_untracked();
    ec_card(theme)
        .flex_1()
        .min_w(px(360.0))
        .gap(px(14.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    text("Today's Slate")
                        .text_size(crate::ui::fpx(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Success, move || {
                    let (done, total) = tasks.with(|list| summarize_minutes(list));
                    format!("{done}m / {total}m planned")
                })),
        )
        .child(
            view()
                .gap(px(8.0))
                .children(initial_items.into_iter().map(move |item| {
                    let id = item.id;
                    ec_task_row(
                        theme,
                        TaskRowSpec {
                            title: item.title.into(),
                            time_slot: item.time_slot.map(Into::into),
                            project: item.project.into(),
                            priority: item.priority,
                            estimate_minutes: item.estimate_minutes,
                        },
                        move || {
                            tasks.with(|list| {
                                list.iter()
                                    .find(|entry| entry.id == id)
                                    .is_some_and(|entry| entry.completed)
                            })
                        },
                        move || {
                            tasks.update(|list| {
                                if let Some(entry) = list.iter_mut().find(|entry| entry.id == id) {
                                    entry.completed = !entry.completed;
                                }
                            });
                        },
                    )
                })),
        )
}
