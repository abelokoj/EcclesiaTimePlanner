//! Dedicated Settings Window following EcclesiaPDF's two-pane documentation style:
//!
//! - Left navigation sidebar (`248 px`) with a `3 px` vertical accent bar on the active
//!   section, live search input filtering every setting row, and General vs. Advanced groups.
//! - Right scrollable content pane with section title, summary, and grouped cards (`10 px`
//!   radius) of hairline-divided rows (label + description on the left, compact dropdown or
//!   numeric stepper/entry control on the right, `6 px` control radius).
//! - Opens as a movable native OS window (`WindowKind::Normal`) on desktop so your planner
//!   stays visible beside Settings; automatically falls back to a centered in-window modal
//!   dialog when multi-window hosting is unavailable (such as headless tests).
//! - Every change applies and persists immediately to device-local storage (no Save/Cancel).

use ecclesia_audio::SoundscapePreset;
use ecclesia_clocks::{FocusMode, FocusPreset};
use ecclesia_time_platform::{
    AppIconGroup, AppIconId, NotificationPrivacy, apply_app_icon, local_app_data_dir,
};
use nsh_base::{PopoverEvent, button, popover};
use nsh_core::desktop::WindowKind;
use nsh_core::element::desktop::{OpenChange, WindowRef, open_window};
use nsh_core::geometry::percentage;
use nsh_core::keymap::When;
use nsh_core::prelude::*;

use crate::state::{AppStore, DialTrailStyle, FocusDialVariant, NavSection};
use crate::ui::{
    DEFAULT_FONT_PX, DEFAULT_SIDEBAR_ICON_SIZE_PX, DEFAULT_UI_SCALE_PCT, MAX_FONT_PX,
    MAX_SIDEBAR_ICON_SIZE_PX, MAX_UI_SCALE_PCT, MIN_FONT_PX, MIN_SIDEBAR_ICON_SIZE_PX,
    MIN_UI_SCALE_PCT, TickmarkShape,
    controls::{
        BadgeTone, ButtonTone, COMPACT_CONTROL_RADIUS, ec_badge, ec_button, ec_dropdown, ec_input,
        ec_number_field, ec_optional_number_field, ec_pill_tab,
    },
    fpx,
    icons::{IconKind, icon, tickmark_badge, tickmark_indicator},
    set_current_font_px, set_current_tickmark_shape,
    theme::ThemeId,
};

/// Standalone native Settings window dimensions (matching EcclesiaPDF).
const STANDALONE_WIDTH: f32 = 980.0;
const STANDALONE_HEIGHT: f32 = 680.0;

/// Modal fallback dimensions when multi-window hosting is unavailable.
const MODAL_WIDTH: f32 = 960.0;
const MODAL_HEIGHT: f32 = 640.0;

/// Left settings sidebar width (`EcclesiaPDF` `SIDEBAR_WIDTH`).
const SIDEBAR_WIDTH: f32 = 248.0;

/// Minimum height of each section navigation button in the sidebar (`EcclesiaPDF`).
const SIDEBAR_ROW_HEIGHT: f32 = 34.0;

/// Corner radius of grouped settings cards (`EcclesiaPDF` `CARD_RADIUS`).
const CARD_RADIUS: f32 = 10.0;

/// Active left accent bar width (`EcclesiaPDF` `ACCENT_BAR_WIDTH`).
const ACCENT_BAR_WIDTH: f32 = 3.0;

/// Selectable default focus cadence options for the compact Focus Cadence dropdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FocusCadenceOption {
    Classic,
    DeepWork,
    MicroStart,
    Flowtime,
}

/// Selectable default ambient soundscape options for the compact Soundscape dropdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SoundscapeOption {
    DeepFocus,
    RainyStudy,
}

/// Top-level sections in the Settings sidebar, split into General and Advanced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SettingsSection {
    /// Runtime themes, overall UI scale, app font size, icon sizes, and all 12 bundled app icons.
    #[default]
    Appearance,
    /// Daily work capacity, 24h/12h clock format, week start, focus cadence, and idle threshold.
    ScheduleAndClocks,
    /// Ambient soundscape presets, completion chimes, and reduced motion.
    FocusAndAudio,
    /// 3-tier lock-screen notification privacy, Strict Offline Mode, and auto-lock timeout.
    PrivacyAndSecurity,
    /// Active keyboard shortcuts reference.
    Shortcuts,
    /// Power-user data paths, Vault & Sync jump, and resetting preferences.
    Advanced,
}

impl SettingsSection {
    const GENERAL: [Self; 5] = [
        Self::Appearance,
        Self::ScheduleAndClocks,
        Self::FocusAndAudio,
        Self::PrivacyAndSecurity,
        Self::Shortcuts,
    ];

    const ADVANCED: [Self; 1] = [Self::Advanced];

    const fn title(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance & Icon",
            Self::ScheduleAndClocks => "Schedule & Clocks",
            Self::FocusAndAudio => "Focus & Audio",
            Self::PrivacyAndSecurity => "Privacy & Security",
            Self::Shortcuts => "Shortcuts",
            Self::Advanced => "Advanced & Data",
        }
    }

    const fn summary(self) -> &'static str {
        match self {
            Self::Appearance => {
                "Choose a horological or Quiet.md theme, tune UI scale, font size, and sidebar icon size, or switch between all 12 bundled app icons."
            }
            Self::ScheduleAndClocks => {
                "Configure daily capacity limits, clock display format, week start day, default focus cadence, and idle recovery threshold."
            }
            Self::FocusAndAudio => {
                "Tune procedural ambient soundscapes, completion chimes, and reduced-motion animations."
            }
            Self::PrivacyAndSecurity => {
                "Control OS lock-screen notification redaction, Strict Offline Mode, and automatic vault locking."
            }
            Self::Shortcuts => "Global keyboard shortcuts available across every workspace.",
            Self::Advanced => {
                "Inspect local preference storage, open Zero-Knowledge Vault & Sync, or reset settings to defaults."
            }
        }
    }

    const fn icon_kind(self) -> IconKind {
        match self {
            Self::Appearance => IconKind::Settings,
            Self::ScheduleAndClocks => IconKind::Clock,
            Self::FocusAndAudio => IconKind::Target,
            Self::PrivacyAndSecurity => IconKind::Shield,
            Self::Shortcuts => IconKind::Search,
            Self::Advanced => IconKind::Lock,
        }
    }

    const fn search_terms(self) -> &'static str {
        match self {
            Self::Appearance => {
                "appearance theme paper snow dawn quiet light quiet dark ink nord forge dracula material dark purple teal ui scale zoom font size text sidebar icon size tickmark checkmark checkbox rounded box circular app icon chronometer obsidian titanium sandstone brass meridian hourglass tango desktop"
            }
            Self::ScheduleAndClocks => {
                "schedule clock 24 hour 12 hour am pm capacity daily budget week monday sunday focus preset pomodoro flowtime deep work idle threshold work time microsecond digits precision hour minute hands dial sweep second 60 tick ring trail arc connector comet channel"
            }
            Self::FocusAndAudio => {
                "focus audio soundscape ambient noise rain alpha chimes bell reduced motion animation"
            }
            Self::PrivacyAndSecurity => {
                "privacy security notification lock screen redact offline mode strict auto lock vault activity watcher"
            }
            Self::Shortcuts => "shortcuts keyboard keybindings ctrl cmd command palette zoom",
            Self::Advanced => "advanced data settings json reset defaults vault sync",
        }
    }

    fn matches_query(self, query: &str) -> bool {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return true;
        }
        self.title().to_ascii_lowercase().contains(&needle)
            || self.summary().to_ascii_lowercase().contains(&needle)
            || self.search_terms().contains(&needle)
    }
}

/// Handle managing the EcclesiaPDF-style Settings window (standalone OS window on desktop,
/// centered in-window modal dialog when multi-window hosting is unavailable).
#[derive(Clone, Copy)]
pub(crate) struct SettingsWindow {
    fallback_open: Signal<bool>,
    detached: Stored<Option<WindowRef>>,
}

impl SettingsWindow {
    /// Creates a closed Settings window handle.
    pub(crate) fn new() -> Self {
        Self {
            fallback_open: signal(false),
            detached: stored(None),
        }
    }

    /// Opens Settings in a standalone movable native OS window (or focuses the existing one),
    /// falling back to a centered in-window modal dialog where multi-window hosting is unavailable.
    pub(crate) fn open(self, store: AppStore) {
        if let Some(existing) = self.detached.get() {
            existing.focus();
            return;
        }

        let win = nsh_core::element::desktop::window()
            .id("settings")
            .kind(WindowKind::Normal)
            .title("Settings | Ecclesia Time Planner")
            .default_size(size(px(STANDALONE_WIDTH), px(STANDALONE_HEIGHT)))
            .restore_bounds(true)
            .on_open_change(move |event: &OpenChange| {
                if !event.open {
                    let _ = self.detached.try_with(|slot| *slot = None);
                }
            })
            .content(move || {
                let close = move || self.close();
                let in_fields = KeyOptions {
                    when: When::Always,
                    ..KeyOptions::default()
                };
                on_key_with("escape", in_fields, move |_| close());
                view()
                    .relative()
                    .flex_1()
                    .overflow_hidden()
                    .bg(move || store.theme.get().palette().paper)
                    .child(
                        view()
                            .absolute()
                            .top_0()
                            .left_0()
                            .origin_top_left()
                            .scale(move || f32::from(store.ui_scale_pct.get()) / 100.0)
                            .w(move || percentage(100.0 / f32::from(store.ui_scale_pct.get())))
                            .h(move || percentage(100.0 / f32::from(store.ui_scale_pct.get())))
                            .bg(move || store.theme.get().palette().paper)
                            .text_color(move || store.theme.get().palette().ink)
                            .child(settings_body(store, close)),
                    )
            });

        match open_window(win) {
            Some(window_ref) => {
                let _ = self.detached.replace(Some(window_ref));
                self.fallback_open.set(false);
            }
            None => {
                self.fallback_open.set(true);
            }
        }
    }

    /// Returns `true` when the centered in-window modal fallback is currently visible.
    pub(crate) fn is_fallback_open(self) -> bool {
        self.fallback_open.get_untracked()
    }

    /// Closes Settings whether presented as a standalone OS window or modal fallback.
    pub(crate) fn close(self) {
        let _ = self.fallback_open.try_set(false);
        if let Some(window) = self.detached.try_with(Option::take).flatten() {
            window.close();
        }
    }

    /// Renders the centered in-window modal fallback when multi-window hosting is unavailable.
    pub(crate) fn fallback_modal(self, store: AppStore) -> impl IntoElement {
        let theme = store.theme;
        let close = move || self.close();
        when(self.fallback_open, move || {
            view()
                .absolute()
                .inset_0()
                .z_index(90)
                .bg(black().opacity(0.45))
                .items_center()
                .justify_center()
                .p(px(24.0))
                .child(
                    view()
                        .w(px(MODAL_WIDTH))
                        .h(px(MODAL_HEIGHT))
                        .max_w(percentage(0.96))
                        .max_h(percentage(0.94))
                        .rounded(px(CARD_RADIUS))
                        .overflow_hidden()
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .bg(move || theme.get().palette().paper)
                        .child(settings_body(store, close)),
                )
        })
    }
}

/// Shared EcclesiaPDF-style two-pane Settings layout (left sidebar + scrollable right pane).
fn settings_body(store: AppStore, close: impl Fn() + Copy + 'static) -> View {
    let active_section = signal(SettingsSection::default());
    let search_query = signal(String::new());

    // Auto-select first matching section when typing into search.
    effect(move || {
        let q = search_query.get();
        let cur = active_section.get_untracked();
        if !q.trim().is_empty()
            && !cur.matches_query(&q)
            && let Some(found) = SettingsSection::GENERAL
                .into_iter()
                .chain(SettingsSection::ADVANCED)
                .find(|s| s.matches_query(&q))
        {
            active_section.set(found);
        }
    });

    view()
        .flex_1()
        .flex_row()
        .min_h(px(0.0))
        .child(dynamic(move || {
            let _fs = store.font_size_px.get();
            let icon_px = f32::from(store.sidebar_icon_size_px.get()).clamp(16.0, 26.0);
            settings_sidebar(store, active_section, search_query, icon_px, close).into_element()
        }))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .bg(move || store.theme.get().palette().paper)
                .child(
                    scroll().flex_1().scrollbar(true).child(
                        view()
                            .w_full()
                            .px(px(28.0))
                            .py(px(24.0))
                            .child(dynamic(move || {
                                let sec = active_section.get();
                                let _fs = store.font_size_px.get();
                                let _tm = store.tickmark_shape.get();
                                section_content(store, sec, close).into_element()
                            })),
                    ),
                ),
        )
}

fn settings_sidebar(
    store: AppStore,
    active_section: Signal<SettingsSection>,
    search_query: Signal<String>,
    icon_px: f32,
    close: impl Fn() + Copy + 'static,
) -> View {
    let theme = store.theme;

    let mut nav_list = view()
        .gap(px(2.0))
        .px(px(10.0))
        .py(px(4.0))
        .child(group_caption(store, "GENERAL"));
    for sec in SettingsSection::GENERAL {
        nav_list = nav_list.child(sidebar_section_row(
            store,
            sec,
            active_section,
            search_query,
            icon_px,
        ));
    }
    nav_list = nav_list
        .child(
            view()
                .my(px(8.0))
                .mx(px(10.0))
                .h(px(1.0))
                .bg(move || theme.get().palette().line),
        )
        .child(group_caption(store, "ADVANCED"));
    for sec in SettingsSection::ADVANCED {
        nav_list = nav_list.child(sidebar_section_row(
            store,
            sec,
            active_section,
            search_query,
            icon_px,
        ));
    }

    view()
        .w(px(SIDEBAR_WIDTH))
        .bg(move || theme.get().palette().card)
        .border_r_1()
        .border_color(move || theme.get().palette().line)
        .child(
            view()
                .px(px(16.0))
                .pt(px(18.0))
                .pb(px(12.0))
                .gap(px(10.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text("Settings")
                                .text_size(move || fpx(16.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(ec_button(theme, ButtonTone::Secondary, "Close", close)),
                )
                .child(ec_input(theme, "Search settings...", search_query, |_| {})),
        )
        .child(scroll().flex_1().child(nav_list))
        .child(
            view()
                .p(px(14.0))
                .gap(px(4.0))
                .border_t_1()
                .border_color(move || theme.get().palette().line)
                .child(
                    text("Changes apply & save automatically")
                        .text_size(move || fpx(11.5))
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
}

fn group_caption(store: AppStore, label: &'static str) -> View {
    let theme = store.theme;
    view().px(px(10.0)).pt(px(8.0)).pb(px(4.0)).child(
        text(label)
            .text_size(move || fpx(10.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(move || theme.get().palette().ink_55),
    )
}

fn sidebar_section_row(
    store: AppStore,
    section: SettingsSection,
    active_section: Signal<SettingsSection>,
    search_query: Signal<String>,
    icon_px: f32,
) -> impl IntoElement {
    let theme = store.theme;
    let row_h = (icon_px + 14.0).max(SIDEBAR_ROW_HEIGHT);

    when(
        move || section.matches_query(&search_query.get()),
        move || {
            button()
                .accessibility_label(format!("Settings section {}", section.title()))
                .selected(move || active_section.get() == section)
                .on_press(move || active_section.set(section))
                .min_h(px(row_h))
                .px(px(10.0))
                .py(px(6.0))
                .relative()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .rounded(px(COMPACT_CONTROL_RADIUS))
                .bg(move || {
                    let p = theme.get().palette();
                    if active_section.get() == section {
                        p.accent_soft
                    } else {
                        p.card.opacity(0.0)
                    }
                })
                .hover(move |s| {
                    s.bg(move || {
                        let p = theme.get().palette();
                        if active_section.get() == section {
                            p.accent_soft
                        } else {
                            p.well
                        }
                    })
                })
                .active(|s| s.opacity(0.84))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(
                    // EcclesiaPDF signature 3px left primary accent bar on active section
                    view()
                        .w(px(ACCENT_BAR_WIDTH))
                        .h(px(18.0))
                        .rounded(px(2.0))
                        .bg(move || {
                            let p = theme.get().palette();
                            if active_section.get() == section {
                                p.accent
                            } else {
                                p.card.opacity(0.0)
                            }
                        }),
                )
                .child(icon(section.icon_kind(), icon_px, move || {
                    let p = theme.get().palette();
                    if active_section.get() == section {
                        p.accent
                    } else {
                        p.ink_55
                    }
                }))
                .child(
                    text(section.title())
                        .text_size(move || fpx(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            let p = theme.get().palette();
                            if active_section.get() == section {
                                p.accent
                            } else {
                                p.ink
                            }
                        }),
                )
        },
    )
}

fn section_content(
    store: AppStore,
    section: SettingsSection,
    close: impl Fn() + Copy + 'static,
) -> View {
    let theme = store.theme;

    let header = view()
        .gap(px(4.0))
        .pb(px(16.0))
        .border_b_1()
        .border_color(move || theme.get().palette().line)
        .child(
            text(section.title())
                .text_size(move || fpx(22.0))
                .font_weight(FontWeight::BOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(
            text(section.summary())
                .text_size(move || fpx(13.0))
                .text_color(move || theme.get().palette().ink_55),
        );

    let body = match section {
        SettingsSection::Appearance => appearance_section(store),
        SettingsSection::ScheduleAndClocks => schedule_clocks_section(store),
        SettingsSection::FocusAndAudio => focus_audio_section(store),
        SettingsSection::PrivacyAndSecurity => privacy_security_section(store, close),
        SettingsSection::Shortcuts => shortcuts_section(store),
        SettingsSection::Advanced => advanced_section(store, close),
    };

    view().w_full().gap(px(20.0)).child(header).child(body)
}

/// EcclesiaPDF grouped card of hairline-divided setting rows (`CARD_RADIUS = 10px`).
fn settings_group_card(store: AppStore, title: &'static str, rows: Vec<AnyElement>) -> View {
    let theme = store.theme;
    let mut inner = view()
        .rounded(px(CARD_RADIUS))
        .bg(move || theme.get().palette().card)
        .border_1()
        .border_color(move || theme.get().palette().line)
        .overflow_hidden();

    for (idx, row) in rows.into_iter().enumerate() {
        if idx > 0 {
            inner = inner.child(
                view()
                    .h(px(1.0))
                    .w_full()
                    .bg(move || theme.get().palette().line),
            );
        }
        inner = inner.child(row);
    }

    view()
        .w_full()
        .gap(px(8.0))
        .child(
            text(title)
                .text_size(move || fpx(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink_70),
        )
        .child(inner)
}

/// Standard EcclesiaPDF setting row: label + hint on the left, compact interactive control on the right.
fn setting_row(
    store: AppStore,
    label: &'static str,
    hint: &'static str,
    control: impl IntoElement,
) -> AnyElement {
    let theme = store.theme;
    view()
        .w_full()
        .px(px(16.0))
        .py(px(12.0))
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .child(
            view()
                .flex_1()
                .min_w(px(220.0))
                .gap(px(2.0))
                .child(
                    text(label)
                        .text_size(move || fpx(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(hint)
                        .text_size(move || fpx(12.0))
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(control)
        .into_element()
}

// ============================================================================
// 1. Appearance & Icon (EcclesiaPDF compact dropdowns + numeric stepper fields)
// ============================================================================

/// EcclesiaPDF-style compact Theme dropdown (`h(34.0)` trigger + scrollable `w(240.0)` popover)
/// with live dual-tone paper/accent swatch dots and active checkmarks for all 10 themes.
pub(crate) fn theme_dropdown_picker(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let open = signal(false);

    let trigger = button()
        .accessibility_label("Color Theme")
        .cursor(Cursor::Pointer)
        .h(px(34.0))
        .min_w(px(210.0))
        .max_w(px(250.0))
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
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(dynamic(move || {
            let current = theme.get();
            let preview = current.palette();
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .flex_1()
                .min_w(px(0.0))
                .child(
                    view()
                        .size(px(14.0))
                        .flex_shrink(0.0)
                        .rounded(px(7.0))
                        .bg(preview.paper)
                        .border_2()
                        .border_color(preview.accent),
                )
                .child(
                    text(current.label())
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(fpx(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink),
                )
        }))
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
            let list = ThemeId::all()
                .into_iter()
                .fold(view().gap(px(2.0)), |col, candidate| {
                    let preview = candidate.palette();
                    let selected = move || theme.get() == candidate;
                    col.child(
                        button()
                            .accessibility_label(format!("Theme {}", candidate.label()))
                            .selected(selected)
                            .on_press(move || {
                                let _ = open.try_set(false);
                                theme.set(candidate);
                                store.persist_settings();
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
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .child(
                                        view()
                                            .size(px(14.0))
                                            .flex_shrink(0.0)
                                            .rounded(px(7.0))
                                            .bg(preview.paper)
                                            .border_2()
                                            .border_color(preview.accent),
                                    )
                                    .child(
                                        text(candidate.label())
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .truncate()
                                            .text_size(fpx(13.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(move || {
                                                let p = theme.get().palette();
                                                if selected() { p.accent } else { p.ink }
                                            }),
                                    ),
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
                    )
                });

            view()
                .w(px(240.0))
                .p(px(6.0))
                .rounded(px(CARD_RADIUS))
                .border_1()
                .border_color(move || theme.get().palette().line)
                .bg(move || theme.get().palette().card)
                .shadow_lg()
                .child(scroll().max_h(px(340.0)).scrollbar(true).child(list))
        })
}

/// EcclesiaPDF-style compact App Icon dropdown picker (`w(330.0)`, `h(38.0)` trigger, `26×26 px`
/// `ResizeMode::Contain` icon previews, scrollable `max_h(280.0)` popup over all 12 icons).
pub(crate) fn app_icon_dropdown_picker(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let open = signal(false);

    let trigger = button()
        .accessibility_label("App Icon")
        .cursor(Cursor::Pointer)
        .w(px(330.0))
        .h(px(38.0))
        .px(px(10.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .rounded(px(COMPACT_CONTROL_RADIUS))
        .border_1()
        .border_color(move || theme.get().palette().line)
        .bg(move || theme.get().palette().paper)
        .hover(move |s| s.bg(move || theme.get().palette().well))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .flex_1()
                .min_w(px(0.0))
                .child(
                    image(move || store.app_icon.get().tile_data_uri())
                        .w(px(26.0))
                        .h(px(26.0))
                        .flex_shrink(0.0)
                        .rounded(px(5.0))
                        .object_fit(ResizeMode::Contain),
                )
                .child(
                    text(move || store.app_icon.get().label())
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(fpx(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink),
                ),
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
            let groups = [
                ("Swiss Chronometers (5)", AppIconGroup::Chronometer),
                ("Hourglass Editions (2)", AppIconGroup::Hourglass),
                ("Tango Desktop Editions (5)", AppIconGroup::Tango),
            ];
            let mut list = view().gap(px(2.0));
            for (heading, group) in groups {
                list = list.child(
                    view().px(px(10.0)).pt(px(6.0)).pb(px(2.0)).child(
                        text(heading)
                            .text_size(fpx(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().ink_55),
                    ),
                );
                for preset in AppIconId::all()
                    .into_iter()
                    .filter(|id| id.group() == group)
                {
                    let selected = move || store.app_icon.get() == preset;
                    list = list.child(
                        button()
                            .accessibility_label(format!("App Icon {}", preset.label()))
                            .selected(selected)
                            .on_press(move || {
                                let _ = open.try_set(false);
                                store.app_icon.set(preset);
                                if crate::persistence::is_ephemeral_test_process() {
                                    store.app_icon_status.set(Some(format!(
                                        "{}: active in session",
                                        preset.label()
                                    )));
                                } else {
                                    match apply_app_icon(preset) {
                                        Ok(report) => {
                                            store.app_icon_status.set(Some(format!(
                                                "{}: {}",
                                                preset.label(),
                                                report.note.message()
                                            )));
                                        }
                                        Err(err) => {
                                            store.app_icon_status.set(Some(format!(
                                                "Saved {} locally; OS update note: {err}",
                                                preset.label()
                                            )));
                                        }
                                    }
                                }
                            })
                            .cursor(Cursor::Pointer)
                            .w_full()
                            .h(px(36.0))
                            .px(px(10.0))
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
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
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.0))
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .child(
                                        image(preset.tile_data_uri())
                                            .w(px(26.0))
                                            .h(px(26.0))
                                            .flex_shrink(0.0)
                                            .rounded(px(5.0))
                                            .object_fit(ResizeMode::Contain),
                                    )
                                    .child(
                                        text(preset.label())
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .truncate()
                                            .text_size(fpx(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(move || {
                                                let p = theme.get().palette();
                                                if selected() { p.accent } else { p.ink }
                                            }),
                                    ),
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
            }

            view()
                .w(px(330.0))
                .p(px(4.0))
                .rounded(px(COMPACT_CONTROL_RADIUS))
                .border_1()
                .border_color(move || theme.get().palette().line)
                .bg(move || theme.get().palette().card)
                .shadow_lg()
                .child(scroll().max_h(px(340.0)).scrollbar(true).child(list))
        })
}

/// EcclesiaPDF-style compact Tickmark Style dropdown (`Rounded Box` vs. `Circular`) with a live
/// preview of the bold calligraphic SVG tickmark inside each shape option.
fn tickmark_shape_dropdown_picker(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let open = signal(false);

    let trigger = button()
        .accessibility_label("Tickmark Style")
        .cursor(Cursor::Pointer)
        .h(px(34.0))
        .min_w(px(195.0))
        .max_w(px(240.0))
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
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(dynamic(move || {
            let active = store.tickmark_shape.get();
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .flex_1()
                .min_w(px(0.0))
                .child(tickmark_indicator(
                    20.0,
                    move || active,
                    || true,
                    move || theme.get().palette().success,
                    move || theme.get().palette().success,
                    move || theme.get().palette().on_accent,
                ))
                .child(
                    text(active.label())
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(fpx(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink),
                )
        }))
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
            let list =
                TickmarkShape::all()
                    .into_iter()
                    .fold(view().gap(px(2.0)), |col, candidate| {
                        let selected = move || store.tickmark_shape.get() == candidate;
                        col.child(
                            button()
                                .accessibility_label(format!("Tickmark {}", candidate.label()))
                                .selected(selected)
                                .on_press(move || {
                                    let _ = open.try_set(false);
                                    set_current_tickmark_shape(candidate);
                                    store.tickmark_shape.set(candidate);
                                    store.persist_settings();
                                })
                                .cursor(Cursor::Pointer)
                                .w_full()
                                .h(px(36.0))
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
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(10.0))
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .child(tickmark_indicator(
                                            20.0,
                                            move || candidate,
                                            || true,
                                            move || theme.get().palette().success,
                                            move || theme.get().palette().success,
                                            move || theme.get().palette().on_accent,
                                        ))
                                        .child(
                                            text(candidate.label())
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .truncate()
                                                .text_size(fpx(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(move || {
                                                    let p = theme.get().palette();
                                                    if selected() { p.accent } else { p.ink }
                                                }),
                                        ),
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
                        )
                    });

            view()
                .w(px(220.0))
                .p(px(4.0))
                .rounded(px(CARD_RADIUS))
                .border_1()
                .border_color(move || theme.get().palette().line)
                .bg(move || theme.get().palette().card)
                .shadow_lg()
                .child(list)
        })
}

fn appearance_section(store: AppStore) -> View {
    let theme = store.theme;

    let theme_row = setting_row(
        store,
        "Color Theme",
        "10 built-in editorial, Quiet.md (Light & Dark), and horological palettes.",
        theme_dropdown_picker(store),
    );

    let ui_scale_row = setting_row(
        store,
        "Overall App UI Scale",
        "Zooms the entire interface proportionally (Ctrl+= / Ctrl+- / Ctrl+0).",
        ec_number_field(
            theme,
            "Overall App UI Scale",
            move || i64::from(store.ui_scale_pct.get()),
            move |next| {
                store.ui_scale_pct.set(next as u16);
                store.persist_settings();
            },
            i64::from(MIN_UI_SCALE_PCT),
            i64::from(MAX_UI_SCALE_PCT),
            5,
            "%",
        ),
    );

    let font_size_row = setting_row(
        store,
        "App Font Size",
        "Adjusts text readability independently of overall UI scale (Ctrl+Alt+= / - / 0).",
        ec_number_field(
            theme,
            "App Font Size",
            move || i64::from(store.font_size_px.get()),
            move |next| {
                let pt = next as u16;
                set_current_font_px(pt);
                store.font_size_px.set(pt);
                store.persist_settings();
            },
            i64::from(MIN_FONT_PX),
            i64::from(MAX_FONT_PX),
            1,
            "pt",
        ),
    );

    let sidebar_icon_size_row = setting_row(
        store,
        "Sidebar Icon Size",
        "Icon glyph size in the workspace rail and Settings sidebar (default 24 px, matching EcclesiaPDF).",
        ec_number_field(
            theme,
            "Sidebar Icon Size",
            move || i64::from(store.sidebar_icon_size_px.get()),
            move |next| {
                store.sidebar_icon_size_px.set(next as u16);
                store.persist_settings();
            },
            i64::from(MIN_SIDEBAR_ICON_SIZE_PX),
            i64::from(MAX_SIDEBAR_ICON_SIZE_PX),
            2,
            "px",
        ),
    );

    let tickmark_shape_row = setting_row(
        store,
        "Tickmark Style",
        "Choose a rounded-edge box or circular container for checkmarks and checkboxes across the entire app.",
        tickmark_shape_dropdown_picker(store),
    );

    let app_icon_row = setting_row(
        store,
        "App Icon",
        "All 12 bundled Chronometer, Hourglass, and Tango editions; updates window, taskbar, and shortcuts immediately.",
        app_icon_dropdown_picker(store),
    );

    let status_banner = dynamic(move || {
        store.app_icon_status.get().map(|msg| {
            view()
                .w_full()
                .px(px(14.0))
                .py(px(10.0))
                .rounded(px(COMPACT_CONTROL_RADIUS))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .child(
                    text(msg)
                        .text_size(move || fpx(12.0))
                        .text_color(move || theme.get().palette().ink_70),
                )
        })
    });

    view()
        .w_full()
        .gap(px(16.0))
        .child(settings_group_card(
            store,
            "Theme, Typography & Icons",
            vec![
                theme_row,
                ui_scale_row,
                font_size_row,
                sidebar_icon_size_row,
                tickmark_shape_row,
                app_icon_row,
            ],
        ))
        .child(status_banner)
}

// ============================================================================
// 2. Schedule & Clocks
// ============================================================================

fn schedule_clocks_section(store: AppStore) -> View {
    let theme = store.theme;

    let capacity_row = setting_row(
        store,
        "Daily Planned Capacity Budget",
        "Workload warning threshold on Today's agenda and 24-hour day dial (60–720 min).",
        ec_number_field(
            theme,
            "Daily Planned Capacity Budget",
            move || i64::from(store.daily_capacity_min.get()),
            move |next| {
                store.daily_capacity_min.set(next as u32);
                store.persist_settings();
            },
            60,
            720,
            30,
            "min",
        ),
    );

    let clock_format_row = setting_row(
        store,
        "Clock Display Format",
        "Applies globally across Today, Work Time, Clocks, Alarms, Timers, Analytics, and Time Math.",
        ec_dropdown(
            theme,
            "Clock Display Format",
            190.0,
            vec![
                (true, SharedString::from("24-Hour (14:30)")),
                (false, SharedString::from("12-Hour (2:30 PM)")),
            ],
            move || store.use_24h_clock.get(),
            move |use_24h| {
                store.use_24h_clock.set(use_24h);
                store.persist_settings();
            },
        ),
    );

    let week_start_row = setting_row(
        store,
        "First Day of Week",
        "Used for calendar weeks, weekly reviews, and habit grace-day resets.",
        ec_dropdown(
            theme,
            "First Day of Week",
            190.0,
            vec![
                (true, SharedString::from("Monday (ISO)")),
                (false, SharedString::from("Sunday")),
            ],
            move || store.week_starts_monday.get(),
            move |monday| {
                store.week_starts_monday.set(monday);
                store.persist_settings();
            },
        ),
    );

    let focus_preset_row = setting_row(
        store,
        "Default Focus Cadence",
        "Sets the active timer mode in the Focus studio.",
        ec_dropdown(
            theme,
            "Default Focus Cadence",
            190.0,
            vec![
                (
                    FocusCadenceOption::Classic,
                    SharedString::from("Pomodoro 25/5"),
                ),
                (
                    FocusCadenceOption::DeepWork,
                    SharedString::from("Deep Work 50/10"),
                ),
                (
                    FocusCadenceOption::MicroStart,
                    SharedString::from("Micro-Start 15/3"),
                ),
                (FocusCadenceOption::Flowtime, SharedString::from("Flowtime")),
            ],
            move || {
                let timer = store.focus_timer.get();
                if matches!(timer.mode(), FocusMode::Flowtime { .. }) {
                    FocusCadenceOption::Flowtime
                } else {
                    match timer.preset() {
                        FocusPreset::Pomodoro => FocusCadenceOption::Classic,
                        FocusPreset::DeepWork => FocusCadenceOption::DeepWork,
                        FocusPreset::MicroStart => FocusCadenceOption::MicroStart,
                        _ => FocusCadenceOption::Classic,
                    }
                }
            },
            move |choice| {
                store.focus_timer.update(|timer| match choice {
                    FocusCadenceOption::Classic => timer.select_preset(FocusPreset::Pomodoro),
                    FocusCadenceOption::DeepWork => timer.select_preset(FocusPreset::DeepWork),
                    FocusCadenceOption::MicroStart => timer.select_preset(FocusPreset::MicroStart),
                    FocusCadenceOption::Flowtime => {
                        let _ = timer.select_mode(FocusMode::Flowtime { break_divisor: 5 });
                    }
                });
            },
        ),
    );

    let idle_threshold_row = setting_row(
        store,
        "OS Idle Recovery Threshold",
        "Prompts to keep, discard, or log idle time as a break when away while a timer is running.",
        ec_number_field(
            theme,
            "OS Idle Recovery Threshold",
            move || i64::from(store.idle_threshold_minutes.get()),
            move |next| store.idle_threshold_minutes.set(next as u16),
            1,
            60,
            1,
            "min",
        ),
    );

    let dial_style_row = setting_row(
        store,
        "Clock Dial Style",
        "Choose between the Rung 60-Tick Ring or the Swiss vermilion Sweep Second Hand on Focus and Timer dials.",
        view()
            .flex_row()
            .flex_wrap()
            .gap(px(6.0))
            .child(ec_pill_tab(
                theme,
                FocusDialVariant::TickRing.label(),
                move || store.focus_dial_variant.get() == FocusDialVariant::TickRing,
                move || {
                    store.focus_dial_variant.set(FocusDialVariant::TickRing);
                    store.persist_settings();
                },
            ))
            .child(ec_pill_tab(
                theme,
                FocusDialVariant::SweepHand.label(),
                move || store.focus_dial_variant.get() == FocusDialVariant::SweepHand,
                move || {
                    store.focus_dial_variant.set(FocusDialVariant::SweepHand);
                    store.persist_settings();
                },
            )),
    );

    let dial_trail_row = setting_row(
        store,
        "Dial Progress Trail Connector",
        "Curved arc style connecting 0 to the moving red tracker dot and the target endstop button.",
        ec_dropdown(
            theme,
            "Dial Progress Trail Connector",
            240.0,
            vec![
                (
                    DialTrailStyle::SolidTrail,
                    SharedString::from("Solid Trail + Dashed Runway"),
                ),
                (
                    DialTrailStyle::CometGlow,
                    SharedString::from("Comet Glow + Pin Endstop"),
                ),
                (
                    DialTrailStyle::SculptedChannel,
                    SharedString::from("Sculpted Track Channel"),
                ),
            ],
            move || store.dial_trail_style.get(),
            move |style| {
                store.dial_trail_style.set(style);
                store.persist_settings();
            },
        ),
    );

    let microsecond_digits_row = setting_row(
        store,
        "Microsecond Precision Digits",
        "Fractional second digits shown on live clocks, shifts, timers, and countdowns (default 2; 0 hides fractional digits; 6 shows full microseconds).",
        ec_number_field(
            theme,
            "Microsecond Precision Digits",
            move || i64::from(store.microsecond_digits.get()),
            move |next| {
                store.microsecond_digits.set((next as u8).min(6));
                store.persist_settings();
            },
            0,
            6,
            1,
            "digits",
        ),
    );

    let hour_minute_hands_row = setting_row(
        store,
        "Clock Dial Hour & Minute Hands",
        "Display stylish tapered Braun/Swiss hour and minute hands on the 3D rotary Focus and Timer dials.",
        view()
            .flex_row()
            .flex_wrap()
            .gap(px(6.0))
            .child(ec_pill_tab(
                theme,
                "Off",
                move || !store.show_hour_minute_hands.get(),
                move || {
                    store.show_hour_minute_hands.set(false);
                    store.persist_settings();
                },
            ))
            .child(ec_pill_tab(
                theme,
                "Hour & Minute Hands",
                move || store.show_hour_minute_hands.get(),
                move || {
                    store.show_hour_minute_hands.set(true);
                    store.persist_settings();
                },
            )),
    );

    view().w_full().gap(px(18.0)).child(settings_group_card(
        store,
        "Planning & Timekeeping",
        vec![
            capacity_row,
            clock_format_row,
            dial_style_row,
            dial_trail_row,
            hour_minute_hands_row,
            microsecond_digits_row,
            week_start_row,
            focus_preset_row,
            idle_threshold_row,
        ],
    ))
}

// ============================================================================
// 3. Focus & Audio
// ============================================================================

fn focus_audio_section(store: AppStore) -> View {
    let theme = store.theme;

    let soundscape_row = setting_row(
        store,
        "Default Ambient Soundscape",
        "Pure-Rust procedural DSP channels synthesized offline with zero network streaming.",
        ec_dropdown(
            theme,
            "Default Ambient Soundscape",
            190.0,
            vec![
                (
                    SoundscapeOption::DeepFocus,
                    SharedString::from("Deep Focus"),
                ),
                (
                    SoundscapeOption::RainyStudy,
                    SharedString::from("Rainy Study"),
                ),
            ],
            move || {
                store.soundscape_preset.with(|p| {
                    if p.name() == "Rainy Study" {
                        SoundscapeOption::RainyStudy
                    } else {
                        SoundscapeOption::DeepFocus
                    }
                })
            },
            move |choice| match choice {
                SoundscapeOption::DeepFocus => {
                    store.soundscape_preset.set(SoundscapePreset::deep_focus());
                }
                SoundscapeOption::RainyStudy => {
                    store.soundscape_preset.set(SoundscapePreset::rainy_study());
                }
            },
        ),
    );

    let chimes_row = setting_row(
        store,
        "Horological Completion Chimes",
        "Play synthesized Zen Bowl and Break Bell cues when focus intervals finish.",
        view()
            .flex_row()
            .gap(px(6.0))
            .child(ec_pill_tab(
                theme,
                "Enabled",
                move || store.chimes_enabled.get(),
                move || {
                    store.chimes_enabled.set(true);
                    store.persist_settings();
                },
            ))
            .child(ec_pill_tab(
                theme,
                "Muted",
                move || !store.chimes_enabled.get(),
                move || {
                    store.chimes_enabled.set(false);
                    store.persist_settings();
                },
            )),
    );

    let motion_row = setting_row(
        store,
        "Reduced Motion",
        "Minimizes spring animations and transitions for motion-sensitive viewing.",
        view()
            .flex_row()
            .gap(px(6.0))
            .child(ec_pill_tab(
                theme,
                "Standard",
                move || !store.reduced_motion.get(),
                move || {
                    store.reduced_motion.set(false);
                    store.persist_settings();
                },
            ))
            .child(ec_pill_tab(
                theme,
                "Reduced",
                move || store.reduced_motion.get(),
                move || {
                    store.reduced_motion.set(true);
                    store.persist_settings();
                },
            )),
    );

    view().w_full().gap(px(18.0)).child(settings_group_card(
        store,
        "Audio & Motion",
        vec![soundscape_row, chimes_row, motion_row],
    ))
}

// ============================================================================
// 4. Privacy & Security
// ============================================================================

fn privacy_security_section(store: AppStore, close: impl Fn() + Copy + 'static) -> View {
    let theme = store.theme;

    let privacy_row = setting_row(
        store,
        "OS Notification Privacy Mode",
        "Redacts task and alarm titles on OS lock screens while your vault is locked (AGENTS.md D10).",
        ec_dropdown(
            theme,
            "OS Notification Privacy Mode",
            210.0,
            vec![
                (NotificationPrivacy::Full, SharedString::from("Full")),
                (
                    NotificationPrivacy::RedactedWhenLocked,
                    SharedString::from("Redacted When Locked"),
                ),
                (
                    NotificationPrivacy::AlwaysPrivate,
                    SharedString::from("Always Private"),
                ),
            ],
            move || store.notification_privacy.get(),
            move |mode| {
                store.notification_privacy.set(mode);
                store.persist_settings();
            },
        ),
    );

    let offline_row = setting_row(
        store,
        "Strict Offline Mode",
        "Never initializes network stacks for sync, CalDAV, or subscriptions (100% air-gapped local mode).",
        view()
            .flex_row()
            .gap(px(6.0))
            .child(ec_pill_tab(
                theme,
                "Local-First",
                move || !store.strict_offline_mode.get(),
                move || {
                    store.strict_offline_mode.set(false);
                    store.persist_settings();
                },
            ))
            .child(ec_pill_tab(
                theme,
                "Strict Offline",
                move || store.strict_offline_mode.get(),
                move || {
                    store.strict_offline_mode.set(true);
                    store.persist_settings();
                },
            )),
    );

    let vault_lock_toggle_row = setting_row(
        store,
        "Vault Lock",
        "Disabled by default. Turn On to enable the Zero-Knowledge Lock Curtain shortcut (Ctrl/Cmd+Shift+L), sidebar lock button, and auto-lock timeout.",
        view()
            .flex_row()
            .flex_wrap()
            .gap(px(6.0))
            .child(ec_pill_tab(
                theme,
                "Disabled (Off)",
                move || !store.vault_lock_enabled.get(),
                move || {
                    store.vault_lock_enabled.set(false);
                    store.vault_locked.set(false);
                    store.persist_settings();
                },
            ))
            .child(ec_pill_tab(
                theme,
                "Enabled (On)",
                move || store.vault_lock_enabled.get(),
                move || {
                    store.vault_lock_enabled.set(true);
                    store.persist_settings();
                },
            )),
    );

    let autolock_row = setting_row(
        store,
        "Auto-Lock Vault Timeout",
        "Minutes of inactivity before engaging the Zero-Knowledge Lock Curtain (requires Vault Lock On; leave blank for Never).",
        ec_optional_number_field(
            theme,
            "Auto-Lock Vault Timeout",
            "Never",
            move || store.auto_lock_minutes.get().map(i64::from),
            move |next| {
                let parsed = next.map(|v| v as u16);
                store.auto_lock_minutes.set(parsed);
                if parsed.is_some() {
                    store.vault_lock_enabled.set(true);
                }
                store.persist_settings();
            },
            1,
            240,
            "min",
        ),
    );

    let activity_watcher_row = setting_row(
        store,
        "Opt-In Local Activity Watcher",
        "Strictly OFF by default. Records active app/title locally inside encrypted vault.ecbin with automatic privacy blocklist.",
        view()
            .flex_row()
            .flex_wrap()
            .gap(px(6.0))
            .child(ec_pill_tab(
                theme,
                "Disabled (Default)",
                move || !store.activity_policy.with(|p| p.enabled),
                move || store.activity_policy.update(|p| p.enabled = false),
            ))
            .child(ec_pill_tab(
                theme,
                "Enabled (Local Vault)",
                move || store.activity_policy.with(|p| p.enabled),
                move || store.activity_policy.update(|p| p.enabled = true),
            )),
    );

    let lock_now_row = setting_row(
        store,
        "Zero-Knowledge Vault Curtain",
        "Immediately hides active workspace views and redacts sensitive OS alerts (enables Vault Lock if currently off).",
        ec_button(theme, ButtonTone::Danger, "Lock Vault Now", move || {
            store.vault_lock_enabled.set(true);
            store.vault_locked.set(true);
            store.persist_settings();
            close();
        }),
    );

    view().w_full().gap(px(18.0)).child(settings_group_card(
        store,
        "Zero-Knowledge Privacy & Lock",
        vec![
            vault_lock_toggle_row,
            privacy_row,
            offline_row,
            autolock_row,
            activity_watcher_row,
            lock_now_row,
        ],
    ))
}

// ============================================================================
// 5. Shortcuts
// ============================================================================

fn shortcuts_section(store: AppStore) -> View {
    let theme = store.theme;
    let items = [
        (
            "Command Palette & Time Math",
            "Jump to any screen, switch theme/icon, or calculate time math",
            "Ctrl / Cmd + K",
        ),
        (
            "Open Settings",
            "Open or focus the dedicated Settings window from anywhere",
            "Ctrl / Cmd + ,",
        ),
        (
            "Toggle Left Sidebars",
            "Collapse the left icon rail & navigation sidebar for maximum workspace width, or expand them back",
            "Ctrl / Cmd + B",
        ),
        (
            "Jump to Overview Command Center",
            "Return to the v2 Overview hero tracker, Weekly Goal arc, and Week at a Glance Gantt",
            "Ctrl / Cmd + Shift + O",
        ),
        (
            "Jump to Planner Workspaces",
            "1 Today | 2 Tasks | 3 Focus | 4 Habits | 5 Analytics",
            "Ctrl / Cmd + 1 – 5",
        ),
        (
            "Jump to Work Time & Timesheets",
            "Open the dedicated Work Time clock, timesheet grid, overtime bank, and billing workspace",
            "Ctrl / Cmd + Shift + W",
        ),
        (
            "Jump to Reminders & Event Countdowns",
            "Open scheduled event reminders and live Time left to <event> countdowns",
            "Ctrl / Cmd + Shift + R",
        ),
        (
            "Jump to Clock & Time Workspaces",
            "6 Timers | 7 Alarm | 8 Stopwatch | 9 World Clock",
            "Ctrl / Cmd + 6 – 9",
        ),
        (
            "Zoom Overall UI In (+5%)",
            "Increase overall application UI scale up to 140% (supports + / =)",
            "Ctrl / Cmd + =",
        ),
        (
            "Zoom Overall UI Out (−5%)",
            "Decrease overall application UI scale down to 80%",
            "Ctrl / Cmd + -",
        ),
        (
            "Reset Overall UI Scale (100%)",
            "Restore overall UI scale to natural 100%",
            "Ctrl / Cmd + 0",
        ),
        (
            "Increase / Decrease App Font Size",
            "Adjust text size independently (11 pt – 22 pt); Ctrl+Alt+0 resets to 14 pt",
            "Ctrl / Cmd + Alt + = / - / 0",
        ),
        (
            "Lock / Unlock Vault Curtain",
            "Toggle the Zero-Knowledge Lock Curtain (when Vault Lock is enabled in Privacy & Security)",
            "Ctrl / Cmd + Shift + L",
        ),
        (
            "Close Overlay / Settings / Alert",
            "Dismiss Command Palette, Settings, or active timer/alarm alert",
            "Escape",
        ),
    ];

    let rows: Vec<AnyElement> = items
        .into_iter()
        .map(|(label, hint, keys)| {
            setting_row(
                store,
                label,
                hint,
                ec_badge(theme, BadgeTone::Neutral, keys),
            )
        })
        .collect();

    view()
        .w_full()
        .gap(px(18.0))
        .child(settings_group_card(store, "Keyboard Shortcuts", rows))
}

// ============================================================================
// 6. Advanced & Data
// ============================================================================

fn advanced_section(store: AppStore, close: impl Fn() + Copy + 'static) -> View {
    let theme = store.theme;
    let path_label = local_app_data_dir()
        .map(|d| d.join("settings.json").display().to_string())
        .unwrap_or_else(|| "In-memory session (headless/sandbox)".to_owned());

    let path_row = setting_row(
        store,
        "Local Preferences File",
        "Device-local non-sensitive UI preferences (never synced across devices).",
        text(path_label)
            .text_size(move || fpx(11.5))
            .font_family("JetBrains Mono, Consolas, monospace")
            .text_color(move || theme.get().palette().ink_70),
    );

    let vault_row = setting_row(
        store,
        "Zero-Knowledge Vault & BYOS Sync",
        "Manage BIP-39 24-word keys, OneDrive/Drive/GitHub/GitLab ECSP v1 targets, and Crypto Inspector.",
        ec_button(
            theme,
            ButtonTone::Secondary,
            "Open Vault & Sync",
            move || {
                store.section.set(NavSection::VaultSync);
                close();
            },
        ),
    );

    let reset_row = setting_row(
        store,
        "Reset Display & Preference Defaults",
        "Restores 100% UI scale, 14 pt font size, 24 px sidebar icons, Paper theme, default Swiss Chronometer icon, and 6h daily budget.",
        ec_button(
            theme,
            ButtonTone::Secondary,
            "Reset to Defaults",
            move || {
                store.theme.set(ThemeId::Paper);
                store.ui_scale_pct.set(DEFAULT_UI_SCALE_PCT);
                set_current_font_px(DEFAULT_FONT_PX);
                store.font_size_px.set(DEFAULT_FONT_PX);
                store.sidebar_icon_size_px.set(DEFAULT_SIDEBAR_ICON_SIZE_PX);
                set_current_tickmark_shape(TickmarkShape::default());
                store.tickmark_shape.set(TickmarkShape::default());
                store.daily_capacity_min.set(360);
                store.use_24h_clock.set(true);
                store.week_starts_monday.set(true);
                store.strict_offline_mode.set(false);
                store.vault_lock_enabled.set(false);
                store.vault_locked.set(false);
                store.auto_lock_minutes.set(None);
                store.focus_dial_variant.set(FocusDialVariant::default());
                store.dial_trail_style.set(DialTrailStyle::default());
                store.show_hour_minute_hands.set(false);
                store.microsecond_digits.set(2);
                store.sidebar_open.set(true);
                store.chimes_enabled.set(true);
                store.reduced_motion.set(false);
                store
                    .notification_privacy
                    .set(NotificationPrivacy::RedactedWhenLocked);
                store.app_icon.set(AppIconId::PaperChronometer);
                let _ = apply_app_icon(AppIconId::PaperChronometer);
                store.app_icon_status.set(Some(
                    "Restored default Braun Swiss Chronometer and preference defaults.".to_owned(),
                ));
                store.persist_settings();
            },
        ),
    );

    let reset_workspace_row = setting_row(
        store,
        "Reset Workspace to Sample Data",
        "Clears the encrypted local vault snapshot and restores fresh sample tasks, clocks, and habits for today.",
        ec_button(
            theme,
            ButtonTone::Danger,
            "Reset Sample Workspace",
            move || {
                store.reset_workspace_to_demo();
            },
        ),
    );

    view().w_full().gap(px(18.0)).child(settings_group_card(
        store,
        "Storage, Sync & Recovery",
        vec![path_row, vault_row, reset_row, reset_workspace_row],
    ))
}
