//! Dedicated Settings Window following EcclesiaPDF's two-pane documentation style:
//!
//! - Left navigation sidebar (`248 px`) with a `3 px` vertical accent bar on the active
//!   section, live search input filtering every setting row, and General vs. Advanced groups.
//! - Right scrollable content pane with section title, summary, and grouped cards of
//!   hairline-divided rows (label + description on the left, control on the right).
//! - Opens as a movable native OS window (`WindowKind::Normal`) on desktop so your planner
//!   stays visible beside Settings; automatically falls back to a centered in-window modal
//!   dialog when multi-window hosting is unavailable (such as headless tests).
//! - Every change applies and persists immediately to device-local storage (no Save/Cancel).

use ecclesia_audio::SoundscapePreset;
use ecclesia_clocks::FocusPreset;
use ecclesia_time_platform::{
    AppIconGroup, AppIconId, NotificationPrivacy, apply_app_icon, local_app_data_dir,
};
use nsh_base::button;
use nsh_core::desktop::WindowKind;
use nsh_core::element::desktop::{OpenChange, WindowRef, open_window};
use nsh_core::geometry::percentage;
use nsh_core::keymap::When;
use nsh_core::prelude::*;

use crate::state::{AppStore, NavSection};
use crate::ui::{
    DEFAULT_FONT_PX, DEFAULT_UI_SCALE_PCT, MAX_FONT_PX, MAX_UI_SCALE_PCT, MIN_FONT_PX,
    MIN_UI_SCALE_PCT,
    controls::{BadgeTone, ButtonTone, ec_badge, ec_button, ec_input, ec_pill_tab, ec_theme_chip},
    fpx,
    icons::{IconKind, icon},
    set_current_font_px,
    theme::{ThemeId, radius},
};

/// Standalone native Settings window dimensions (matching EcclesiaPDF).
const STANDALONE_WIDTH: f32 = 980.0;
const STANDALONE_HEIGHT: f32 = 680.0;

/// Modal fallback dimensions when multi-window hosting is unavailable.
const MODAL_WIDTH: f32 = 940.0;
const MODAL_HEIGHT: f32 = 640.0;

/// Left settings sidebar width (`EcclesiaPDF` `SIDEBAR_WIDTH`).
const SIDEBAR_WIDTH: f32 = 248.0;

/// Active left accent bar width (`EcclesiaPDF` `ACCENT_BAR_WIDTH`).
const ACCENT_BAR_WIDTH: f32 = 3.0;

/// Top-level sections in the Settings sidebar, split into General and Advanced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SettingsSection {
    /// Runtime themes, overall UI scale, app font size, and all 7 bundled app icons.
    #[default]
    Appearance,
    /// Daily work capacity, 24h/12h clock format, week start, and default focus preset.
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
                "Choose a horological theme, adjust overall UI scale and app font size independently, or switch between all 7 bundled app icons."
            }
            Self::ScheduleAndClocks => {
                "Configure daily capacity limits, clock display format, week start day, and default focus timer cadence."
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
                "appearance theme paper snow dawn ink nord forge dracula material dark purple teal ui scale zoom font size text app icon chronometer obsidian titanium sandstone brass meridian hourglass"
            }
            Self::ScheduleAndClocks => {
                "schedule clock 24 hour 12 hour capacity daily budget week monday sunday focus preset pomodoro flowtime deep work"
            }
            Self::FocusAndAudio => {
                "focus audio soundscape ambient noise rain alpha chimes bell reduced motion animation"
            }
            Self::PrivacyAndSecurity => {
                "privacy security notification lock screen redact offline mode strict auto lock vault"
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
            .title("Settings — Ecclesia Time Planner")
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
                        .rounded(px(radius::CARD))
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
            settings_sidebar(store, active_section, search_query, close).into_element()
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
) -> impl IntoElement {
    let theme = store.theme;

    when(
        move || section.matches_query(&search_query.get()),
        move || {
            button()
                .accessibility_label(format!("Settings section {}", section.title()))
                .selected(move || active_section.get() == section)
                .on_press(move || active_section.set(section))
                .min_h(px(36.0))
                .px(px(10.0))
                .py(px(6.0))
                .relative()
                .flex_row()
                .items_center()
                .gap(px(9.0))
                .rounded(px(radius::CONTROL))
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
                .child(icon(section.icon_kind(), 15.0, move || {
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

/// EcclesiaPDF grouped card of hairline-divided setting rows.
fn settings_group_card(store: AppStore, title: &'static str, rows: Vec<AnyElement>) -> View {
    let theme = store.theme;
    let mut inner = view()
        .rounded(px(radius::WELL))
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

/// Standard EcclesiaPDF setting row: label + hint on the left, interactive control on the right.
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
        .py(px(13.0))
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
// 1. Appearance & Icon (Themes, Overall UI Scale, App Font Size, 7 App Icons)
// ============================================================================

fn appearance_section(store: AppStore) -> View {
    let theme = store.theme;

    // Theme row
    let theme_picker_row = view()
        .w_full()
        .p(px(16.0))
        .gap(px(12.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    view()
                        .gap(px(2.0))
                        .child(
                            text("Color Theme")
                                .text_size(move || fpx(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text("Warm tactile paper & dark horological palettes")
                                .text_size(move || fpx(12.0))
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(ec_badge(theme, BadgeTone::Accent, move || {
                    format!("Active: {}", theme.get().label())
                })),
        )
        .child(
            view().flex_row().flex_wrap().gap(px(8.0)).children(
                ThemeId::all()
                    .into_iter()
                    .map(move |candidate| ec_theme_chip(theme, candidate)),
            ),
        )
        .into_element();

    // Overall UI Scale row (80% - 140%)
    let ui_scale_control = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(ec_button(
            theme,
            ButtonTone::Secondary,
            "−5%",
            move || {
                store.ui_scale_pct.update(|pct| {
                    *pct = pct
                        .saturating_sub(5)
                        .clamp(MIN_UI_SCALE_PCT, MAX_UI_SCALE_PCT);
                });
                store.persist_settings();
            },
        ))
        .child(ec_badge(theme, BadgeTone::Accent, move || {
            format!("{}%", store.ui_scale_pct.get())
        }))
        .child(ec_button(theme, ButtonTone::Secondary, "+5%", move || {
            store.ui_scale_pct.update(|pct| {
                *pct = pct
                    .saturating_add(5)
                    .clamp(MIN_UI_SCALE_PCT, MAX_UI_SCALE_PCT);
            });
            store.persist_settings();
        }))
        .child(ec_pill_tab(
            theme,
            "85%",
            move || store.ui_scale_pct.get() == 85,
            move || {
                store.ui_scale_pct.set(85);
                store.persist_settings();
            },
        ))
        .child(ec_pill_tab(
            theme,
            "100%",
            move || store.ui_scale_pct.get() == DEFAULT_UI_SCALE_PCT,
            move || {
                store.ui_scale_pct.set(DEFAULT_UI_SCALE_PCT);
                store.persist_settings();
            },
        ))
        .child(ec_pill_tab(
            theme,
            "115%",
            move || store.ui_scale_pct.get() == 115,
            move || {
                store.ui_scale_pct.set(115);
                store.persist_settings();
            },
        ))
        .child(ec_pill_tab(
            theme,
            "125%",
            move || store.ui_scale_pct.get() == 125,
            move || {
                store.ui_scale_pct.set(125);
                store.persist_settings();
            },
        ));

    let ui_scale_row = setting_row(
        store,
        "Overall App UI Scale",
        "Zooms the entire interface layout, controls, icons, and dials proportionally (Ctrl+= / Ctrl+- / Ctrl+0).",
        ui_scale_control,
    );

    // Separate App Font Size row (11 pt - 22 pt)
    let font_size_control = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(ec_button(theme, ButtonTone::Secondary, "A−", move || {
            let next = store
                .font_size_px
                .get_untracked()
                .saturating_sub(1)
                .clamp(MIN_FONT_PX, MAX_FONT_PX);
            set_current_font_px(next);
            store.font_size_px.set(next);
            store.persist_settings();
        }))
        .child(ec_badge(theme, BadgeTone::Accent, move || {
            format!("{} pt", store.font_size_px.get())
        }))
        .child(ec_button(theme, ButtonTone::Secondary, "A+", move || {
            let next = store
                .font_size_px
                .get_untracked()
                .saturating_add(1)
                .clamp(MIN_FONT_PX, MAX_FONT_PX);
            set_current_font_px(next);
            store.font_size_px.set(next);
            store.persist_settings();
        }))
        .child(ec_pill_tab(
            theme,
            "12 pt",
            move || store.font_size_px.get() == 12,
            move || {
                set_current_font_px(12);
                store.font_size_px.set(12);
                store.persist_settings();
            },
        ))
        .child(ec_pill_tab(
            theme,
            "14 pt",
            move || store.font_size_px.get() == DEFAULT_FONT_PX,
            move || {
                set_current_font_px(DEFAULT_FONT_PX);
                store.font_size_px.set(DEFAULT_FONT_PX);
                store.persist_settings();
            },
        ))
        .child(ec_pill_tab(
            theme,
            "16 pt",
            move || store.font_size_px.get() == 16,
            move || {
                set_current_font_px(16);
                store.font_size_px.set(16);
                store.persist_settings();
            },
        ))
        .child(ec_pill_tab(
            theme,
            "18 pt",
            move || store.font_size_px.get() == 18,
            move || {
                set_current_font_px(18);
                store.font_size_px.set(18);
                store.persist_settings();
            },
        ));

    let font_size_row = setting_row(
        store,
        "App Font Size",
        "Adjusts text readability across every screen independently of overall UI scale.",
        font_size_control,
    );

    // 7-Icon App Icon Picker card (directly visible right under Appearance!)
    let app_icon_panel = view()
        .w_full()
        .p(px(16.0))
        .gap(px(14.0))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    view()
                        .gap(px(2.0))
                        .child(
                            text("Choose App Icon")
                                .text_size(move || fpx(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text("Saved locally on this device; updates live window, taskbar/dock, and launcher shortcuts.")
                                .text_size(move || fpx(12.0))
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(ec_badge(theme, BadgeTone::Accent, move || {
                    format!("Active: {}", store.app_icon.get().label())
                })),
        )
        .child(icon_group_grid(
            store,
            "Swiss Chronometers (5)",
            AppIconGroup::Chronometer,
        ))
        .child(icon_group_grid(
            store,
            "Hourglass Editions (2)",
            AppIconGroup::Hourglass,
        ))
        .child(dynamic(move || {
            let msg = store.app_icon_status.get().unwrap_or_else(|| {
                "Default: Swiss Chronometer (Warm Paper, Cobalt & Vermilion). Click any icon above to apply immediately.".to_owned()
            });
            view()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(radius::CONTROL))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .child(
                    text(msg)
                        .text_size(move || fpx(12.0))
                        .text_color(move || theme.get().palette().ink_70),
                )
        }))
        .into_element();

    view()
        .w_full()
        .gap(px(18.0))
        .child(settings_group_card(
            store,
            "Theme, UI Scale & Typography",
            vec![theme_picker_row, ui_scale_row, font_size_row],
        ))
        .child(settings_group_card(
            store,
            "App Icon (7 Bundled Horological Editions)",
            vec![app_icon_panel],
        ))
}

fn icon_group_grid(
    store: AppStore,
    heading: &'static str,
    group: AppIconGroup,
) -> impl IntoElement {
    let theme = store.theme;
    let items: Vec<AppIconId> = AppIconId::all()
        .into_iter()
        .filter(|id| id.group() == group)
        .collect();

    view()
        .gap(px(8.0))
        .child(
            text(heading)
                .text_size(move || fpx(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink_70),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(10.0))
                .children(items.into_iter().map(move |preset| {
                    button()
                        .accessibility_label(format!("App Icon {}", preset.label()))
                        .selected(move || store.app_icon.get() == preset)
                        .on_press(move || {
                            store.app_icon.set(preset);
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
                        })
                        .w(px(154.0))
                        .p(px(11.0))
                        .gap(px(8.0))
                        .items_center()
                        .rounded(px(radius::WELL))
                        .border_1()
                        .border_color(move || {
                            let p = theme.get().palette();
                            if store.app_icon.get() == preset {
                                p.accent
                            } else {
                                p.line
                            }
                        })
                        .bg(move || {
                            let p = theme.get().palette();
                            if store.app_icon.get() == preset {
                                p.accent_soft
                            } else {
                                p.well
                            }
                        })
                        .active(|s| s.opacity(0.84))
                        .focus_visible(move |s| {
                            s.outline(px(2.0))
                                .outline_color(move || theme.get().palette().accent)
                        })
                        .child(
                            image(preset.tile_data_uri())
                                .size(px(56.0))
                                .rounded(px(12.0)),
                        )
                        .child(
                            view()
                                .items_center()
                                .gap(px(2.0))
                                .child(
                                    text(preset.label())
                                        .text_size(move || fpx(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || {
                                            let p = theme.get().palette();
                                            if store.app_icon.get() == preset {
                                                p.accent
                                            } else {
                                                p.ink
                                            }
                                        }),
                                )
                                .child(
                                    text(preset.subtitle())
                                        .text_size(move || fpx(10.5))
                                        .text_color(move || theme.get().palette().ink_55),
                                ),
                        )
                })),
        )
}

// ============================================================================
// 2. Schedule & Clocks
// ============================================================================

fn schedule_clocks_section(store: AppStore) -> View {
    let theme = store.theme;

    let capacity_row = setting_row(
        store,
        "Daily Planned Capacity Budget",
        "Controls the workload warning threshold on Today's agenda and 24-hour day dial.",
        view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(ec_button(
                theme,
                ButtonTone::Secondary,
                "−30m",
                move || {
                    store
                        .daily_capacity_min
                        .update(|m| *m = m.saturating_sub(30).max(120));
                    store.persist_settings();
                },
            ))
            .child(ec_badge(theme, BadgeTone::Accent, move || {
                let mins = store.daily_capacity_min.get();
                format!("{}h {:02}m ({mins}m)", mins / 60, mins % 60)
            }))
            .child(ec_button(theme, ButtonTone::Secondary, "+30m", move || {
                store
                    .daily_capacity_min
                    .update(|m| *m = m.saturating_add(30).min(720));
                store.persist_settings();
            })),
    );

    let clock_format_row = setting_row(
        store,
        "Clock Display Format",
        "Switch between 24-hour horological notation and 12-hour AM/PM notation.",
        view()
            .flex_row()
            .gap(px(6.0))
            .child(ec_pill_tab(
                theme,
                "24-Hour (14:30)",
                move || store.use_24h_clock.get(),
                move || {
                    store.use_24h_clock.set(true);
                    store.persist_settings();
                },
            ))
            .child(ec_pill_tab(
                theme,
                "12-Hour (2:30 PM)",
                move || !store.use_24h_clock.get(),
                move || {
                    store.use_24h_clock.set(false);
                    store.persist_settings();
                },
            )),
    );

    let week_start_row = setting_row(
        store,
        "First Day of Week",
        "Used for calendar weeks, weekly reviews, and habit grace-day resets.",
        view()
            .flex_row()
            .gap(px(6.0))
            .child(ec_pill_tab(
                theme,
                "Monday (ISO)",
                move || store.week_starts_monday.get(),
                move || {
                    store.week_starts_monday.set(true);
                    store.persist_settings();
                },
            ))
            .child(ec_pill_tab(
                theme,
                "Sunday",
                move || !store.week_starts_monday.get(),
                move || {
                    store.week_starts_monday.set(false);
                    store.persist_settings();
                },
            )),
    );

    let focus_preset_row = setting_row(
        store,
        "Default Focus Cadence",
        "Sets the active timer mode in the Focus studio.",
        view()
            .flex_row()
            .flex_wrap()
            .gap(px(6.0))
            .children(FocusPreset::all().into_iter().map(move |preset| {
                ec_pill_tab(
                    theme,
                    preset.short_label(),
                    move || {
                        let timer = store.focus_timer.get();
                        matches!(timer.mode(), ecclesia_clocks::FocusMode::Pomodoro { .. })
                            && timer.preset() == preset
                    },
                    move || {
                        store
                            .focus_timer
                            .update(|timer| timer.select_preset(preset));
                    },
                )
            }))
            .child(ec_pill_tab(
                theme,
                "Flowtime",
                move || {
                    matches!(
                        store.focus_timer.get().mode(),
                        ecclesia_clocks::FocusMode::Flowtime { .. }
                    )
                },
                move || {
                    store.focus_timer.update(|timer| {
                        let _ = timer
                            .select_mode(ecclesia_clocks::FocusMode::Flowtime { break_divisor: 5 });
                    });
                },
            )),
    );

    view().w_full().gap(px(18.0)).child(settings_group_card(
        store,
        "Planning & Timekeeping",
        vec![
            capacity_row,
            clock_format_row,
            week_start_row,
            focus_preset_row,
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
        view()
            .flex_row()
            .flex_wrap()
            .gap(px(6.0))
            .child(ec_pill_tab(
                theme,
                "Deep Focus",
                move || store.soundscape_preset.with(|p| p.name() == "Deep Focus"),
                move || store.soundscape_preset.set(SoundscapePreset::deep_focus()),
            ))
            .child(ec_pill_tab(
                theme,
                "Rainy Study",
                move || store.soundscape_preset.with(|p| p.name() == "Rainy Study"),
                move || store.soundscape_preset.set(SoundscapePreset::rainy_study()),
            )),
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
        view()
            .flex_row()
            .flex_wrap()
            .gap(px(6.0))
            .child(ec_pill_tab(
                theme,
                "Full",
                move || store.notification_privacy.get() == NotificationPrivacy::Full,
                move || {
                    store.notification_privacy.set(NotificationPrivacy::Full);
                    store.persist_settings();
                },
            ))
            .child(ec_pill_tab(
                theme,
                "Redacted When Locked",
                move || store.notification_privacy.get() == NotificationPrivacy::RedactedWhenLocked,
                move || {
                    store
                        .notification_privacy
                        .set(NotificationPrivacy::RedactedWhenLocked);
                    store.persist_settings();
                },
            ))
            .child(ec_pill_tab(
                theme,
                "Always Private",
                move || store.notification_privacy.get() == NotificationPrivacy::AlwaysPrivate,
                move || {
                    store
                        .notification_privacy
                        .set(NotificationPrivacy::AlwaysPrivate);
                    store.persist_settings();
                },
            )),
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

    let autolock_row = setting_row(
        store,
        "Auto-Lock Vault Timeout",
        "Automatically engages the Zero-Knowledge Lock Curtain after inactivity.",
        view()
            .flex_row()
            .flex_wrap()
            .gap(px(6.0))
            .child(ec_pill_tab(
                theme,
                "Never",
                move || store.auto_lock_minutes.get().is_none(),
                move || {
                    store.auto_lock_minutes.set(None);
                    store.persist_settings();
                },
            ))
            .child(ec_pill_tab(
                theme,
                "5 min",
                move || store.auto_lock_minutes.get() == Some(5),
                move || {
                    store.auto_lock_minutes.set(Some(5));
                    store.persist_settings();
                },
            ))
            .child(ec_pill_tab(
                theme,
                "15 min",
                move || store.auto_lock_minutes.get() == Some(15),
                move || {
                    store.auto_lock_minutes.set(Some(15));
                    store.persist_settings();
                },
            ))
            .child(ec_pill_tab(
                theme,
                "30 min",
                move || store.auto_lock_minutes.get() == Some(30),
                move || {
                    store.auto_lock_minutes.set(Some(30));
                    store.persist_settings();
                },
            )),
    );

    let lock_now_row = setting_row(
        store,
        "Zero-Knowledge Vault Curtain",
        "Immediately hides active workspace views and redacts sensitive OS alerts.",
        ec_button(theme, ButtonTone::Danger, "Lock Vault Now", move || {
            store.vault_locked.set(true);
            close();
        }),
    );

    view().w_full().gap(px(18.0)).child(settings_group_card(
        store,
        "Zero-Knowledge Privacy & Lock",
        vec![privacy_row, offline_row, autolock_row, lock_now_row],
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
            "Jump to Planner Workspaces",
            "1 Today · 2 Tasks · 3 Focus · 4 Habits · 5 Analytics",
            "Ctrl / Cmd + 1 – 5",
        ),
        (
            "Jump to Clock & Time Workspaces",
            "6 Timers · 7 Alarm · 8 Stopwatch · 9 World Clock",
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
            "Toggle the Zero-Knowledge Lock Curtain immediately",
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
        "Restores 100% UI scale, 14 pt font size, Paper theme, default Swiss Chronometer icon, and 6h daily budget.",
        ec_button(
            theme,
            ButtonTone::Secondary,
            "Reset to Defaults",
            move || {
                store.theme.set(ThemeId::Paper);
                store.ui_scale_pct.set(DEFAULT_UI_SCALE_PCT);
                set_current_font_px(DEFAULT_FONT_PX);
                store.font_size_px.set(DEFAULT_FONT_PX);
                store.daily_capacity_min.set(360);
                store.use_24h_clock.set(true);
                store.week_starts_monday.set(true);
                store.strict_offline_mode.set(false);
                store.auto_lock_minutes.set(Some(15));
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
