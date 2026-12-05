//! Clocks workspace: World Clock & Timezone Overlap Scrubber, Horological Desk
//! Clock Mode, Alarms with 90-Minute Sleep Cycle Advisor & Wake-Up Dismissal
//! Mission Tester, and Days Until / Days Since Milestones (`DESIGN.md`).

use ecclesia_clocks::{
    alarm::{
        AlarmSpec, DEFAULT_FALL_ASLEEP_LATENCY_MINUTES, DismissalMission, MathDifficulty,
        MissionChallenge, MissionOutcome, MissionResponse, TimeOfDay, Weekday, WeekdaySet,
        suggest_bedtimes,
    },
    milestone::{CalendarDate, DayCountMode, Milestone, MilestoneDirection},
};
use ecclesia_temporal::{
    AbsoluteInstant, CivilDate, DstDirection, OverlapQuality, PinnedCity, WorkingBand,
    convert_instant, format_multi_tz_meeting_with_clock, format_utc_offset, is_valid_timezone,
    resolve_timezone_alias, upcoming_dst_transition, world_overlap_strip,
};
use ecclesia_time_core::NaiveDay;
use nsh_base::button;
use nsh_core::prelude::*;

use crate::state::{AppStore, WorldCityPin};
use crate::ui::{
    clock_faces::{flip_clock_display, swiss_analog_clock},
    controls::{
        BadgeTone, ButtonTone, ec_badge, ec_button, ec_card, ec_input, ec_pill_tab, ec_progress_bar,
    },
    format_clock_hm, format_clock_hms, format_hour_short,
    icons::{IconKind, icon},
    theme::{ThemeId, radius},
};

/// Milliseconds in one standard 24-hour calendar day.
const MILLIS_PER_DAY: i64 = 86_400_000;

/// Milliseconds in one hour.
const MILLIS_PER_HOUR: i64 = 3_600_000;

/// Default lookahead horizon (days) for upcoming DST transition alerts.
const DST_LOOKAHEAD_DAYS: u16 = 180;

/// Active sub-view inside the Clocks workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ClocksTab {
    #[default]
    WorldClock,
    DeskClock,
    Alarms,
    Milestones,
}

/// Visual clock face style in Desk Clock mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum DeskClockStyle {
    #[default]
    SwissAnalog,
    SplitFlap,
    MinimalTypographic,
}

/// Active dismissal mission test session held in local UI state.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ActiveMissionSession {
    alarm_label: String,
    mission: DismissalMission,
    challenge: MissionChallenge,
}

/// Feedback banner emitted after verifying a mission response.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MissionFeedback {
    dismissed: bool,
    message: String,
}

/// Renders the Clocks workspace starting directly on `initial_tab`.
pub(crate) fn clocks_view_with_tab(store: AppStore, initial_tab: ClocksTab) -> impl IntoElement {
    let theme = store.theme;
    let active_tab = signal(initial_tab);
    let desk_style = signal(DeskClockStyle::SwissAnalog);
    let desk_tz_index = signal(0_usize);
    let mission_seed = signal(1_u64);
    let active_mission: Signal<Option<ActiveMissionSession>> = signal(None);
    let mission_answer = signal(String::new());
    let mission_feedback: Signal<Option<MissionFeedback>> = signal(None);

    view()
        .w_full()
        .gap(px(24.0))
        .child(clocks_header(store))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(ec_pill_tab(
                    theme,
                    "World Clock",
                    move || active_tab.get() == ClocksTab::WorldClock,
                    move || active_tab.set(ClocksTab::WorldClock),
                ))
                .child(ec_pill_tab(
                    theme,
                    "Desk Clock",
                    move || active_tab.get() == ClocksTab::DeskClock,
                    move || active_tab.set(ClocksTab::DeskClock),
                ))
                .child(ec_pill_tab(
                    theme,
                    "Alarms & Missions",
                    move || active_tab.get() == ClocksTab::Alarms,
                    move || active_tab.set(ClocksTab::Alarms),
                ))
                .child(ec_pill_tab(
                    theme,
                    "Milestones",
                    move || active_tab.get() == ClocksTab::Milestones,
                    move || active_tab.set(ClocksTab::Milestones),
                )),
        )
        .child(dynamic(move || match active_tab.get() {
            ClocksTab::WorldClock => world_clock_section(store).into_element(),
            ClocksTab::DeskClock => {
                desk_clock_section(store, desk_style, desk_tz_index).into_element()
            }
            ClocksTab::Alarms => alarms_section(
                store,
                mission_seed,
                active_mission,
                mission_answer,
                mission_feedback,
            )
            .into_element(),
            ClocksTab::Milestones => milestones_section(store).into_element(),
        }))
}

fn clocks_header(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .child(
            view()
                .gap(px(4.0))
                .child(
                    text("Clocks")
                        .text_size(crate::ui::fpx(28.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(
                        "World timezones, horological desk faces, wake-up missions, and milestones",
                    )
                    .text_size(crate::ui::fpx(13.5))
                    .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(ec_badge(theme, BadgeTone::Neutral, move || {
            let (h, m, s) = utc_hms(store.clock_now.get());
            format!(
                "UTC {}",
                format_clock_hms(h, m, s, store.use_24h_clock.get())
            )
        }))
}

// ============================================================================
// Sub-view 1: World Clock & Overlap Scrubber
// ============================================================================

fn world_clock_section(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let city_list = computed(move || store.world_cities.get());
    let custom_city_input = signal(String::new());
    let city_error: Signal<Option<String>> = signal(None);

    let add_city_pin = move |city_name: String, tz_id: String| {
        let already = store
            .world_cities
            .with_untracked(|list| list.iter().any(|c| c.tz_id.eq_ignore_ascii_case(&tz_id)));
        if already {
            city_error.set(Some(format!("{city_name} ({tz_id}) is already pinned.")));
            return;
        }
        store.world_cities.update(|list| {
            list.push(WorldCityPin {
                city: city_name,
                tz_id,
            });
        });
        city_error.set(None);
    };

    let submit_custom_city = move |raw: &str| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let resolved_tz = if is_valid_timezone(trimmed) {
            Some(trimmed.to_owned())
        } else {
            resolve_timezone_alias(trimmed)
        };
        if let Some(tz_id) = resolved_tz {
            let display = tz_id.rsplit('/').next().unwrap_or(&tz_id).replace('_', " ");
            add_city_pin(display, tz_id);
            custom_city_input.set(String::new());
        } else {
            city_error.set(Some(format!(
                "Unknown timezone \"{trimmed}\". Try an IANA ID like Europe/Dublin or alias like PST, CET, IST."
            )));
        }
    };

    let quick_cities: [(&'static str, &'static str); 8] = [
        ("Dublin", "Europe/Dublin"),
        ("Los Angeles", "America/Los_Angeles"),
        ("Chicago", "America/Chicago"),
        ("Paris", "Europe/Paris"),
        ("Berlin", "Europe/Berlin"),
        ("Dubai", "Asia/Dubai"),
        ("Singapore", "Asia/Singapore"),
        ("Sydney", "Australia/Sydney"),
    ];

    view()
        .w_full()
        .gap(px(20.0))
        .child(
            ec_card(theme)
                .w_full()
                .gap(px(12.0))
                .child(
                    text("Add World Clock City")
                        .text_size(crate::ui::fpx(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(view().flex_1().min_w(px(220.0)).child(ec_input(
                            theme,
                            "IANA timezone or alias (e.g. Europe/Dublin, Asia/Kolkata, PST)...",
                            custom_city_input,
                            submit_custom_city,
                        )))
                        .child(ec_button(
                            theme,
                            ButtonTone::Primary,
                            "Add City",
                            move || {
                                let raw = custom_city_input.get_untracked();
                                submit_custom_city(&raw);
                            },
                        )),
                )
                .child(view().flex_row().flex_wrap().gap(px(6.0)).children(
                    quick_cities.into_iter().map(move |(city, tz)| {
                        ec_button(theme, ButtonTone::Secondary, city, move || {
                            add_city_pin(city.to_owned(), tz.to_owned());
                        })
                    }),
                ))
                .child(dynamic(move || {
                    let Some(err) = city_error.get() else {
                        return view().into_element();
                    };
                    text(err)
                        .text_size(crate::ui::fpx(12.0))
                        .text_color(move || theme.get().palette().danger)
                        .into_element()
                })),
        )
        .child(
            view()
                .w_full()
                .gap(px(12.0))
                .child(
                    text("Pinned Cities")
                        .text_size(crate::ui::fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(dynamic(move || {
                    let cities = city_list.get();
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(16.0))
                        .children(
                            cities
                                .into_iter()
                                .map(move |pin| world_city_card(store, pin)),
                        )
                })),
        )
        .child(overlap_scrubber_card(store))
}

fn world_city_card(store: AppStore, pin: WorldCityPin) -> impl IntoElement {
    let theme = store.theme;
    let tz_hm = pin.tz_id.clone();
    let tz_sec = pin.tz_id.clone();
    let tz_delta = pin.tz_id.clone();
    let tz_meta = pin.tz_id.clone();
    let tz_band_tone = pin.tz_id.clone();
    let tz_band_label = pin.tz_id.clone();
    let tz_dst = pin.tz_id.clone();
    let tz_dst_has_alert = pin.tz_id.clone();
    let tz_remove = pin.tz_id.clone();

    ec_card(theme)
        .flex_1()
        .min_w(px(260.0))
        .gap(px(12.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_start()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .gap(px(2.0))
                        .child(
                            text(pin.city)
                                .text_size(crate::ui::fpx(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(pin.tz_id)
                                .text_size(crate::ui::fpx(11.5))
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(reactive_badge(
                            theme,
                            move || {
                                let band = convert_instant(store.clock_now.get(), &tz_band_tone)
                                    .map(|r| r.working_band)
                                    .unwrap_or(WorkingBand::Sleep);
                                working_band_tone(band)
                            },
                            move || {
                                let band = convert_instant(store.clock_now.get(), &tz_band_label)
                                    .map(|r| r.working_band)
                                    .unwrap_or(WorkingBand::Sleep);
                                working_band_label(band).into()
                            },
                        ))
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Remove",
                            move || {
                                store
                                    .world_cities
                                    .update(|list| list.retain(|c| c.tz_id != tz_remove));
                            },
                        )),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    text(move || {
                        let use_24h = store.use_24h_clock.get();
                        convert_instant(store.clock_now.get(), &tz_hm)
                            .map(|r| format_clock_hm(r.local.hour, r.local.minute, use_24h))
                            .unwrap_or_else(|_| "--:--".to_owned())
                    })
                    .text_size(crate::ui::fpx(34.0))
                    .font_weight(FontWeight::BOLD)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(move || {
                        convert_instant(store.clock_now.get(), &tz_sec)
                            .map(|r| format!(":{:02}", r.local.second))
                            .unwrap_or_default()
                    })
                    .text_size(crate::ui::fpx(16.0))
                    .font_weight(FontWeight::MEDIUM)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink_55),
                )
                .child(
                    text(move || {
                        convert_instant(store.clock_now.get(), &tz_delta)
                            .map(|r| match r.day_delta {
                                d if d > 0 => format!("+{d}d"),
                                d if d < 0 => format!("{d}d"),
                                _ => String::new(),
                            })
                            .unwrap_or_default()
                    })
                    .text_size(crate::ui::fpx(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().accent),
                ),
        )
        .child(
            text(move || {
                convert_instant(store.clock_now.get(), &tz_meta)
                    .map(|r| {
                        let offset = format_utc_offset(r.utc_offset_seconds);
                        format!(
                            "{offset} · {} · {:04}-{:02}-{:02}",
                            r.abbreviation, r.local.year, r.local.month, r.local.day
                        )
                    })
                    .unwrap_or_else(|_| "Unknown timezone".to_owned())
            })
            .text_size(crate::ui::fpx(12.0))
            .font_weight(FontWeight::MEDIUM)
            .tabular_nums()
            .text_color(move || theme.get().palette().ink_70),
        )
        .child(
            view()
                .w_full()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(radius::CONTROL))
                .bg(move || {
                    let p = theme.get().palette();
                    let has_dst = upcoming_dst_transition(
                        store.clock_now.get(),
                        &tz_dst_has_alert,
                        DST_LOOKAHEAD_DAYS,
                    )
                    .ok()
                    .flatten()
                    .is_some();
                    if has_dst { p.accent_soft } else { p.well }
                })
                .child(
                    text(move || {
                        match upcoming_dst_transition(
                            store.clock_now.get(),
                            &tz_dst,
                            DST_LOOKAHEAD_DAYS,
                        ) {
                            Ok(Some(info)) => {
                                let dir = match info.direction {
                                    DstDirection::SpringForward => "Spring forward",
                                    DstDirection::FallBack => "Fall back",
                                    DstDirection::Unchanged => "Offset change",
                                };
                                let days = (info.seconds_until / 86_400).max(0);
                                let sign = if info.delta_minutes >= 0 { "+" } else { "" };
                                format!(
                                    "DST · {dir} ({sign}{}m) in {days}d · {:04}-{:02}-{:02} {}",
                                    info.delta_minutes,
                                    info.local_after.year,
                                    info.local_after.month,
                                    info.local_after.day,
                                    info.abbreviation_after,
                                )
                            }
                            Ok(None) => "No DST transition within 180 days".to_owned(),
                            Err(_) => "DST schedule unavailable".to_owned(),
                        }
                    })
                    .text_size(crate::ui::fpx(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink_70),
                ),
        )
}

fn overlap_scrubber_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let preset_hours: [u8; 4] = [8, 12, 14, 18];

    ec_card(theme)
        .w_full()
        .gap(px(16.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .gap(px(2.0))
                        .child(
                            text("Meeting Overlap Scrubber")
                                .text_size(crate::ui::fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text("Slide the UTC hour to inspect working-band alignment across all pinned cities")
                                .text_size(crate::ui::fpx(12.5))
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(ec_badge(theme, BadgeTone::Accent, move || {
                            format!(
                                "{} UTC",
                                format_clock_hm(
                                    store.scrubber_hour_utc.get() % 24,
                                    0,
                                    store.use_24h_clock.get()
                                )
                            )
                        }))
                        .child(reactive_badge(
                            theme,
                            move || overlap_quality_tone(current_overlap_quality(store)),
                            move || overlap_quality_label(current_overlap_quality(store)).into(),
                        )),
                ),
        )
        .child(dynamic(move || {
            let use_24h = store.use_24h_clock.get();
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(ec_button(theme, ButtonTone::Secondary, "-1h", move || {
                    store
                        .scrubber_hour_utc
                        .update(|h| *h = (*h + 23) % 24);
                }))
                .child(ec_button(theme, ButtonTone::Secondary, "+1h", move || {
                    store
                        .scrubber_hour_utc
                        .update(|h| *h = (*h + 1) % 24);
                }))
                .children(preset_hours.into_iter().map(move |hr| {
                    let label = format_clock_hm(hr, 0, use_24h);
                    ec_pill_tab(
                        theme,
                        label,
                        move || (store.scrubber_hour_utc.get() % 24) == hr,
                        move || store.scrubber_hour_utc.set(hr),
                    )
                }))
        }))
        .child(overlap_24h_strip(store))
        .child(
            view()
                .w_full()
                .p(px(14.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .gap(px(6.0))
                .child(
                    text("60-Minute Multi-Timezone Meeting Summary")
                        .text_size(crate::ui::fpx(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink_55),
                )
                .child(
                    text(move || {
                        let pinned = to_pinned_cities(store);
                        let instant = scrubbed_utc_instant(store);
                        format_multi_tz_meeting_with_clock(
                            instant,
                            60,
                            &pinned,
                            store.use_24h_clock.get(),
                        )
                        .unwrap_or_else(|_| "Add pinned cities to compute meeting overlap".to_owned())
                    })
                    .text_size(crate::ui::fpx(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink),
                ),
        )
}

fn overlap_24h_strip(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .gap(px(4.0))
        .children((0_u8..24_u8).map(move |hr| {
            button()
                .accessibility_label(format!("Select {hr:02}:00 UTC overlap slot"))
                .selected(move || (store.scrubber_hour_utc.get() % 24) == hr)
                .on_press(move || store.scrubber_hour_utc.set(hr))
                .w(px(36.0))
                .h(px(34.0))
                .items_center()
                .justify_center()
                .rounded(px(radius::CONTROL))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if (store.scrubber_hour_utc.get() % 24) == hr {
                        p.accent
                    } else {
                        p.line
                    }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    let selected = (store.scrubber_hour_utc.get() % 24) == hr;
                    if selected {
                        return p.accent;
                    }
                    match overlap_quality_for_hour(store, hr) {
                        OverlapQuality::Ideal => p.success_soft,
                        OverlapQuality::Stretch => p.accent_soft,
                        OverlapQuality::OffHours => p.well,
                    }
                })
                .active(|s| s.opacity(0.8))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(
                    text(move || format_hour_short(hr, store.use_24h_clock.get()))
                        .text_size(crate::ui::fpx(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .tabular_nums()
                        .text_color(move || {
                            let p = theme.get().palette();
                            if (store.scrubber_hour_utc.get() % 24) == hr {
                                p.on_accent
                            } else {
                                match overlap_quality_for_hour(store, hr) {
                                    OverlapQuality::Ideal => p.success,
                                    OverlapQuality::Stretch => p.accent,
                                    OverlapQuality::OffHours => p.ink_55,
                                }
                            }
                        }),
                )
        }))
}

// ============================================================================
// Sub-view 2: Desk Clock Mode
// ============================================================================

fn desk_clock_section(
    store: AppStore,
    style: Signal<DeskClockStyle>,
    tz_index: Signal<usize>,
) -> impl IntoElement {
    let theme = store.theme;
    let city_names = computed(move || {
        store
            .world_cities
            .with(|list| list.iter().map(|c| c.city.clone()).collect::<Vec<_>>())
    });

    let time_hms = move || -> (u8, u8, u8) {
        let now = store.clock_now.get();
        let idx = tz_index.get();
        if idx == 0 {
            return utc_hms(now);
        }
        let tz_opt = store
            .world_cities
            .with(|list| list.get(idx - 1).map(|c| c.tz_id.clone()));
        match tz_opt.and_then(|tz| convert_instant(now, &tz).ok()) {
            Some(reading) => (
                reading.local.hour,
                reading.local.minute,
                reading.local.second,
            ),
            None => utc_hms(now),
        }
    };

    view()
        .w_full()
        .gap(px(20.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(ec_pill_tab(
                            theme,
                            "Swiss Analog",
                            move || style.get() == DeskClockStyle::SwissAnalog,
                            move || style.set(DeskClockStyle::SwissAnalog),
                        ))
                        .child(ec_pill_tab(
                            theme,
                            "Split-Flap Flip",
                            move || style.get() == DeskClockStyle::SplitFlap,
                            move || style.set(DeskClockStyle::SplitFlap),
                        ))
                        .child(ec_pill_tab(
                            theme,
                            "Minimal Typographic",
                            move || style.get() == DeskClockStyle::MinimalTypographic,
                            move || style.set(DeskClockStyle::MinimalTypographic),
                        )),
                )
                .child(dynamic(move || {
                    let names = city_names.get();
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(desk_zone_chip(theme, "UTC".to_owned(), 0, tz_index))
                        .children(
                            names
                                .into_iter()
                                .enumerate()
                                .map(move |(i, name)| desk_zone_chip(theme, name, i + 1, tz_index)),
                        )
                })),
        )
        .child(
            ec_card(theme)
                .w_full()
                .py(px(40.0))
                .px(px(24.0))
                .items_center()
                .justify_center()
                .gap(px(22.0))
                .child(dynamic(move || match style.get() {
                    DeskClockStyle::SwissAnalog => view()
                        .items_center()
                        .gap(px(16.0))
                        .child(swiss_analog_clock(theme, time_hms, 236.0))
                        .child(
                            text(move || {
                                let (h, m, s) = time_hms();
                                format_clock_hms(h, m, s, store.use_24h_clock.get())
                            })
                            .text_size(crate::ui::fpx(22.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink),
                        )
                        .into_element(),
                    DeskClockStyle::SplitFlap => {
                        flip_clock_display(theme, time_hms, store.use_24h_clock).into_element()
                    }
                    DeskClockStyle::MinimalTypographic => text(move || {
                        let (h, m, s) = time_hms();
                        format_clock_hms(h, m, s, store.use_24h_clock.get())
                    })
                    .text_size(crate::ui::fpx(64.0))
                    .font_weight(FontWeight::BOLD)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink)
                    .into_element(),
                }))
                .child(
                    text(move || desk_clock_subtitle(store, tz_index.get()))
                        .text_size(crate::ui::fpx(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .tabular_nums()
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
}

fn desk_zone_chip(
    theme: Signal<ThemeId>,
    label: String,
    index: usize,
    active_index: Signal<usize>,
) -> impl IntoElement {
    let a11y = format!("Show desk clock in {label}");
    button()
        .accessibility_label(a11y)
        .selected(move || active_index.get() == index)
        .on_press(move || active_index.set(index))
        .h(px(30.0))
        .px(px(10.0))
        .items_center()
        .justify_center()
        .rounded(px(radius::PILL))
        .bg(move || {
            let p = theme.get().palette();
            if active_index.get() == index {
                p.accent_soft
            } else {
                p.well
            }
        })
        .active(|s| s.opacity(0.8))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(
            text(label)
                .text_size(crate::ui::fpx(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    let p = theme.get().palette();
                    if active_index.get() == index {
                        p.accent
                    } else {
                        p.ink_70
                    }
                }),
        )
}

// ============================================================================
// Sub-view 3: Alarms, Sleep Cycle Advisor & Dismissal Mission Tester
// ============================================================================

fn alarms_section(
    store: AppStore,
    mission_seed: Signal<u64>,
    active_mission: Signal<Option<ActiveMissionSession>>,
    mission_answer: Signal<String>,
    mission_feedback: Signal<Option<MissionFeedback>>,
) -> impl IntoElement {
    let theme = store.theme;
    let alarm_ids = computed(move || {
        store
            .alarms
            .with(|list| list.iter().map(|a| a.id).collect::<Vec<u64>>())
    });

    view()
        .w_full()
        .gap(px(20.0))
        .child(add_alarm_card(store))
        .child(sleep_cycle_advisor_card(store))
        .child(
            view()
                .w_full()
                .gap(px(12.0))
                .child(
                    text("Alarms")
                        .text_size(crate::ui::fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(dynamic(move || {
                    let ids = alarm_ids.get();
                    view()
                        .w_full()
                        .gap(px(12.0))
                        .children(ids.into_iter().map(move |alarm_id| {
                            alarm_card(
                                store,
                                alarm_id,
                                mission_seed,
                                active_mission,
                                mission_answer,
                                mission_feedback,
                            )
                        }))
                })),
        )
        .child(mission_tester_card(
            theme,
            mission_seed,
            active_mission,
            mission_answer,
            mission_feedback,
        ))
}

fn add_alarm_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let label_draft = signal(String::new());
    let hour = signal(7_u8);
    let minute = signal(0_u8);
    let repeat_mode = signal(0_u8); // 0 = Every day, 1 = Mon-Fri, 2 = One-shot
    let math_mission = signal(false);

    let add_alarm = move || {
        let id = store.alloc_id();
        let h = hour.get_untracked() % 24;
        let m = minute.get_untracked() % 60;
        let raw_label = label_draft.get_untracked();
        let label = if raw_label.trim().is_empty() {
            format!(
                "Alarm {}",
                format_clock_hm(h, m, store.use_24h_clock.get_untracked())
            )
        } else {
            raw_label.trim().to_owned()
        };
        let weekdays = match repeat_mode.get_untracked() {
            0 => WeekdaySet::EVERY_DAY,
            1 => WeekdaySet::WEEKDAYS,
            _ => WeekdaySet::EMPTY,
        };
        let mission = if math_mission.get_untracked() {
            DismissalMission::Math {
                difficulty: MathDifficulty::Medium,
            }
        } else {
            DismissalMission::Standard
        };
        let spec = AlarmSpec {
            id,
            label,
            time_of_day: TimeOfDay { hour: h, minute: m },
            repeat_weekdays: weekdays,
            skip_next_date: None,
            crescendo_secs: 20,
            snooze_minutes: 9,
            max_snoozes: 3,
            wake_check_minutes: None,
            mission,
            enabled: true,
        };
        store.alarms.update(|list| {
            list.push(spec);
            list.sort_by_key(|a| (a.time_of_day.hour, a.time_of_day.minute, a.id));
        });
        label_draft.set(String::new());
    };

    ec_card(theme)
        .w_full()
        .gap(px(12.0))
        .child(
            text("New Alarm")
                .text_size(crate::ui::fpx(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(view().flex_1().min_w(px(180.0)).child(ec_input(
                    theme,
                    "Alarm label (e.g. Morning Devotion, Standup)...",
                    label_draft,
                    move |_| add_alarm(),
                )))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "−1h",
                    move || {
                        hour.update(|h| *h = (*h + 23) % 24);
                    },
                ))
                .child(ec_button(theme, ButtonTone::Secondary, "+1h", move || {
                    hour.update(|h| *h = (*h + 1) % 24);
                }))
                .child(ec_badge(theme, BadgeTone::Accent, move || {
                    format_clock_hm(hour.get(), minute.get(), store.use_24h_clock.get())
                }))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "−5m",
                    move || {
                        minute.update(|m| *m = (*m + 55) % 60);
                    },
                ))
                .child(ec_button(theme, ButtonTone::Secondary, "+5m", move || {
                    minute.update(|m| *m = (*m + 5) % 60);
                }))
                .child(ec_button(theme, ButtonTone::Secondary, "+1m", move || {
                    minute.update(|m| *m = (*m + 1) % 60);
                })),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(ec_pill_tab(
                            theme,
                            "Every day",
                            move || repeat_mode.get() == 0,
                            move || repeat_mode.set(0),
                        ))
                        .child(ec_pill_tab(
                            theme,
                            "Mon–Fri",
                            move || repeat_mode.get() == 1,
                            move || repeat_mode.set(1),
                        ))
                        .child(ec_pill_tab(
                            theme,
                            "One-shot",
                            move || repeat_mode.get() == 2,
                            move || repeat_mode.set(2),
                        ))
                        .child(ec_pill_tab(
                            theme,
                            "Math Mission",
                            move || math_mission.get(),
                            move || math_mission.update(|v| *v = !*v),
                        )),
                )
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    "Add Alarm",
                    add_alarm,
                )),
        )
}

fn sleep_cycle_advisor_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let primary_wake = computed(move || {
        store.alarms.with(|list| {
            list.iter()
                .find(|a| a.enabled)
                .or_else(|| list.first())
                .map(|a| a.time_of_day)
                .unwrap_or_else(|| TimeOfDay {
                    hour: 6,
                    minute: 30,
                })
        })
    });

    ec_card(theme)
        .w_full()
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .gap(px(2.0))
                        .child(
                            text("90-Minute Sleep Cycle Advisor")
                                .text_size(crate::ui::fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(move || {
                                let wake = primary_wake.get();
                                let formatted = format_clock_hm(
                                    wake.hour,
                                    wake.minute,
                                    store.use_24h_clock.get(),
                                );
                                format!(
                                    "Recommended bedtimes for {formatted} wake alarm ({}m fall-asleep latency)",
                                    DEFAULT_FALL_ASLEEP_LATENCY_MINUTES,
                                )
                            })
                            .text_size(crate::ui::fpx(12.5))
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(ec_badge(theme, BadgeTone::Accent, move || {
                    let wake = primary_wake.get();
                    format!(
                        "Wake {}",
                        format_clock_hm(wake.hour, wake.minute, store.use_24h_clock.get())
                    )
                })),
        )
        .child(dynamic(move || {
            let use_24h = store.use_24h_clock.get();
            let suggestions =
                suggest_bedtimes(primary_wake.get(), DEFAULT_FALL_ASLEEP_LATENCY_MINUTES);
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .gap(px(12.0))
                .children(suggestions.into_iter().map(move |s| {
                    let (tone, quality) = match s.cycles {
                        6.. => (BadgeTone::Success, "Full Recovery"),
                        5 => (BadgeTone::Accent, "Balanced"),
                        _ => (BadgeTone::Neutral, "Minimum"),
                    };
                    let total_mins = s.sleep_duration.as_secs() / 60;
                    let hours = total_mins / 60;
                    let mins = total_mins % 60;
                    let day_note = if s.day_offset < 0 {
                        "Tonight"
                    } else {
                        "Early morning"
                    };
                    let bed_str = format_clock_hm(s.time.hour, s.time.minute, use_24h);
                    view()
                        .flex_1()
                        .min_w(px(180.0))
                        .p(px(14.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .gap(px(8.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    text(format!("{bed_str} · {} cycles", s.cycles))
                                        .text_size(crate::ui::fpx(16.0))
                                        .font_weight(FontWeight::BOLD)
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(ec_badge(theme, tone, quality)),
                        )
                        .child(
                            text(format!("{hours}h {mins:02}m sleep · {day_note}"))
                                .text_size(crate::ui::fpx(12.0))
                                .tabular_nums()
                                .text_color(move || theme.get().palette().ink_55),
                        )
                }))
        }))
}

fn alarm_card(
    store: AppStore,
    alarm_id: u64,
    mission_seed: Signal<u64>,
    active_mission: Signal<Option<ActiveMissionSession>>,
    mission_answer: Signal<String>,
    mission_feedback: Signal<Option<MissionFeedback>>,
) -> impl IntoElement {
    let theme = store.theme;
    let initial = store
        .alarms
        .with_untracked(|list| list.iter().find(|a| a.id == alarm_id).cloned());
    let has_math_mission = initial
        .as_ref()
        .is_some_and(|a| matches!(a.mission, DismissalMission::Math { .. }));
    let crescendo_secs = initial.as_ref().map_or(0, |a| a.crescendo_secs);
    let wake_check_minutes = initial.as_ref().and_then(|a| a.wake_check_minutes);

    let is_enabled = move || {
        store.alarms.with(|list| {
            list.iter()
                .find(|a| a.id == alarm_id)
                .is_some_and(|a| a.enabled)
        })
    };

    ec_card(theme)
        .w_full()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .child(
            view()
                .flex_1()
                .min_w(px(240.0))
                .gap(px(8.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(14.0))
                        .child(
                            text(move || {
                                let use_24h = store.use_24h_clock.get();
                                store.alarms.with(|list| {
                                    list.iter()
                                        .find(|a| a.id == alarm_id)
                                        .map(|a| {
                                            format_clock_hm(
                                                a.time_of_day.hour,
                                                a.time_of_day.minute,
                                                use_24h,
                                            )
                                        })
                                        .unwrap_or_else(|| "--:--".to_owned())
                                })
                            })
                            .text_size(crate::ui::fpx(30.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || {
                                let p = theme.get().palette();
                                if is_enabled() { p.ink } else { p.ink_55 }
                            }),
                        )
                        .child(
                            view()
                                .gap(px(2.0))
                                .child(
                                    text(move || {
                                        store.alarms.with(|list| {
                                            list.iter()
                                                .find(|a| a.id == alarm_id)
                                                .map(|a| a.label.clone())
                                                .unwrap_or_default()
                                        })
                                    })
                                    .text_size(crate::ui::fpx(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(move || {
                                        store.alarms.with(|list| {
                                            list.iter()
                                                .find(|a| a.id == alarm_id)
                                                .map(|a| format_weekdays(a.repeat_weekdays))
                                                .unwrap_or_default()
                                        })
                                    })
                                    .text_size(crate::ui::fpx(12.0))
                                    .text_color(move || theme.get().palette().ink_55),
                                ),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(ec_badge(
                            theme,
                            if has_math_mission {
                                BadgeTone::Accent
                            } else {
                                BadgeTone::Neutral
                            },
                            move || {
                                store.alarms.with(|list| {
                                    list.iter()
                                        .find(|a| a.id == alarm_id)
                                        .map(|a| format_mission_badge(&a.mission))
                                        .unwrap_or_else(|| "Standard".to_owned())
                                })
                            },
                        ))
                        .child((crescendo_secs > 0).then(|| {
                            ec_badge(
                                theme,
                                BadgeTone::Neutral,
                                format!("Crescendo {crescendo_secs}s"),
                            )
                        }))
                        .child(wake_check_minutes.map(|mins| {
                            ec_badge(theme, BadgeTone::Neutral, format!("Wake check {mins}m"))
                        }))
                        .child(reactive_badge(
                            theme,
                            move || {
                                if is_enabled() {
                                    BadgeTone::Success
                                } else {
                                    BadgeTone::Neutral
                                }
                            },
                            move || {
                                if is_enabled() {
                                    "Enabled".into()
                                } else {
                                    "Paused".into()
                                }
                            },
                        )),
                ),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(has_math_mission.then(|| {
                    ec_button(theme, ButtonTone::Primary, "Test Math Mission", move || {
                        launch_alarm_mission(
                            store,
                            alarm_id,
                            mission_seed,
                            active_mission,
                            mission_answer,
                            mission_feedback,
                        );
                    })
                }))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    move || {
                        if is_enabled() { "Disable" } else { "Enable" }
                    },
                    move || {
                        store.alarms.update(|list| {
                            if let Some(alarm) = list.iter_mut().find(|a| a.id == alarm_id) {
                                if alarm.enabled {
                                    alarm.disable();
                                } else {
                                    alarm.enable();
                                }
                            }
                        });
                    },
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Delete",
                    move || {
                        store
                            .alarms
                            .update(|list| list.retain(|a| a.id != alarm_id));
                    },
                )),
        )
}

fn launch_alarm_mission(
    store: AppStore,
    alarm_id: u64,
    mission_seed: Signal<u64>,
    active_mission: Signal<Option<ActiveMissionSession>>,
    mission_answer: Signal<String>,
    mission_feedback: Signal<Option<MissionFeedback>>,
) {
    let mut seed = 1_u64;
    mission_seed.update(|s| {
        seed = *s;
        *s = s.wrapping_add(1);
    });
    let spec = store.alarms.with_untracked(|list| {
        list.iter()
            .find(|a| a.id == alarm_id)
            .map(|a| (a.label.clone(), a.mission.clone()))
    });
    let (alarm_label, mission) = spec.unwrap_or_else(|| {
        (
            "Math Mission Drill".to_owned(),
            DismissalMission::Math {
                difficulty: MathDifficulty::Medium,
            },
        )
    });
    match mission.generate_challenge(seed) {
        Ok(challenge) => {
            mission_answer.set(String::new());
            mission_feedback.set(None);
            active_mission.set(Some(ActiveMissionSession {
                alarm_label,
                mission,
                challenge,
            }));
        }
        Err(err) => {
            mission_feedback.set(Some(MissionFeedback {
                dismissed: false,
                message: format!("Could not generate challenge: {err}"),
            }));
        }
    }
}

fn mission_tester_card(
    theme: Signal<ThemeId>,
    mission_seed: Signal<u64>,
    active_mission: Signal<Option<ActiveMissionSession>>,
    mission_answer: Signal<String>,
    mission_feedback: Signal<Option<MissionFeedback>>,
) -> impl IntoElement {
    let verify_current = move |raw: &str| {
        let Some(session) = active_mission.get_untracked() else {
            return;
        };
        let trimmed = raw.trim();
        let outcome = match &session.challenge {
            MissionChallenge::Standard => session.challenge.verify(&MissionResponse::Standard),
            MissionChallenge::Math { .. } => match trimmed.parse::<i64>() {
                Ok(answer) => session.challenge.verify(&MissionResponse::Math { answer }),
                Err(_) => MissionOutcome::Rejected {
                    reason: "enter a whole integer answer".to_owned(),
                },
            },
            MissionChallenge::TypingAffirmation { .. } => {
                session
                    .challenge
                    .verify(&MissionResponse::TypingAffirmation {
                        typed: trimmed.to_owned(),
                    })
            }
            MissionChallenge::QrBarcode { .. } => {
                session.challenge.verify(&MissionResponse::QrBarcode {
                    scanned_token: trimmed.to_owned(),
                })
            }
            _ => MissionOutcome::Rejected {
                reason: "mission requires device sensor input".to_owned(),
            },
        };
        match outcome {
            MissionOutcome::Dismissed => {
                mission_feedback.set(Some(MissionFeedback {
                    dismissed: true,
                    message: "Mission verified — alarm dismissed cleanly.".to_owned(),
                }));
            }
            MissionOutcome::Rejected { reason } => {
                mission_feedback.set(Some(MissionFeedback {
                    dismissed: false,
                    message: format!("Not dismissed: {reason}."),
                }));
            }
        }
    };

    let has_session = computed(move || active_mission.with(Option::is_some));

    ec_card(theme)
        .w_full()
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(icon(IconKind::Clock, 18.0, move || {
                            theme.get().palette().accent
                        }))
                        .child(
                            text("Wake-Up Dismissal Mission Tester")
                                .text_size(crate::ui::fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        ),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    active_mission.with(|opt| match opt {
                        Some(s) => s.alarm_label.clone(),
                        None => "Idle".to_owned(),
                    })
                })),
        )
        .child(dynamic(move || {
            if !has_session.get() {
                return view()
                    .w_full()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        text("Select \"Test Math Mission\" on an alarm to practice wake-up dismissal verification.")
                            .text_size(crate::ui::fpx(13.5))
                            .text_color(move || theme.get().palette().ink_55),
                    )
                    .child(ec_button(
                        theme,
                        ButtonTone::Secondary,
                        "Generate Practice Equation",
                        move || {
                            let mut seed = 1_u64;
                            mission_seed.update(|s| {
                                seed = *s;
                                *s = s.wrapping_add(1);
                            });
                            let practice = DismissalMission::Math {
                                difficulty: MathDifficulty::Medium,
                            };
                            if let Ok(challenge) = practice.generate_challenge(seed) {
                                mission_answer.set(String::new());
                                mission_feedback.set(None);
                                active_mission.set(Some(ActiveMissionSession {
                                    alarm_label: "Practice · Math Medium".to_owned(),
                                    mission: practice,
                                    challenge,
                                }));
                            }
                        },
                    ))
                    .into_element();
            }

            view()
                .w_full()
                .gap(px(12.0))
                .child(
                    view()
                        .w_full()
                        .p(px(16.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .gap(px(4.0))
                        .child(
                            text("Solve to dismiss")
                                .text_size(crate::ui::fpx(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink_55),
                        )
                        .child(
                            text(move || {
                                active_mission.with(|opt| match opt {
                                    Some(s) => format_challenge_prompt(&s.challenge),
                                    None => String::new(),
                                })
                            })
                            .text_size(crate::ui::fpx(24.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink),
                        ),
                )
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            view().flex_1().min_w(px(180.0)).child(ec_input(
                                theme,
                                "Enter answer and press Enter…",
                                mission_answer,
                                verify_current,
                            )),
                        )
                        .child(ec_button(
                            theme,
                            ButtonTone::Primary,
                            "Verify Dismissal",
                            move || {
                                let current = mission_answer.get_untracked();
                                verify_current(&current);
                            },
                        ))
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "New Equation",
                            move || {
                                let mut seed = 1_u64;
                                mission_seed.update(|s| {
                                    seed = *s;
                                    *s = s.wrapping_add(1);
                                });
                                let (label, mission) = active_mission.with_untracked(|opt| {
                                    opt.as_ref()
                                        .map(|s| (s.alarm_label.clone(), s.mission.clone()))
                                        .unwrap_or_else(|| {
                                            (
                                                "Math · Medium".to_owned(),
                                                DismissalMission::Math {
                                                    difficulty: MathDifficulty::Medium,
                                                },
                                            )
                                        })
                                });
                                if let Ok(challenge) = mission.generate_challenge(seed) {
                                    mission_answer.set(String::new());
                                    mission_feedback.set(None);
                                    active_mission.set(Some(ActiveMissionSession {
                                        alarm_label: label,
                                        mission,
                                        challenge,
                                    }));
                                }
                            },
                        ))
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Close",
                            move || {
                                active_mission.set(None);
                                mission_answer.set(String::new());
                                mission_feedback.set(None);
                            },
                        )),
                )
                .child(dynamic(move || {
                    let Some(fb) = mission_feedback.get() else {
                        return view().into_element();
                    };
                    let dismissed = fb.dismissed;
                    view()
                        .w_full()
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(radius::CONTROL))
                        .bg(move || {
                            let p = theme.get().palette();
                            if dismissed {
                                p.success_soft
                            } else {
                                p.danger_soft
                            }
                        })
                        .child(
                            text(fb.message)
                                .text_size(crate::ui::fpx(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if dismissed { p.success } else { p.danger }
                                }),
                        )
                        .into_element()
                }))
                .into_element()
        }))
}

// ============================================================================
// Sub-view 4: Milestones (Days Until / Days Since)
// ============================================================================

fn milestones_section(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let milestone_ids = computed(move || {
        store
            .milestones
            .with(|list| list.iter().map(|m| m.id()).collect::<Vec<u64>>())
    });
    let title_draft = signal(String::new());
    let date_draft = signal("2027-06-01".to_owned());
    let is_countup = signal(false);
    let ms_error: Signal<Option<String>> = signal(None);

    let add_milestone = move || {
        let title = title_draft.get_untracked().trim().to_owned();
        if title.is_empty() {
            ms_error.set(Some("Enter a milestone title.".to_owned()));
            return;
        }
        let date_str = date_draft.get_untracked();
        let parts: Vec<&str> = date_str.trim().split('-').collect();
        let parsed_date = if parts.len() == 3 {
            match (
                parts[0].parse::<i32>(),
                parts[1].parse::<u8>(),
                parts[2].parse::<u8>(),
            ) {
                (Ok(y), Ok(m), Ok(d)) => CalendarDate::try_new(y, m, d).ok(),
                _ => None,
            }
        } else {
            None
        };
        let Some(anchor_or_target) = parsed_date else {
            ms_error.set(Some(
                "Use date format YYYY-MM-DD (e.g. 2027-06-01).".to_owned(),
            ));
            return;
        };
        let id = store.alloc_id();
        let today = today_calendar_date(store);
        let created = if is_countup.get_untracked() {
            Milestone::try_countup(
                id,
                title,
                anchor_or_target,
                DayCountMode::CalendarDays,
                None,
            )
        } else {
            Milestone::try_countdown(
                id,
                title,
                today,
                anchor_or_target,
                DayCountMode::CalendarDays,
            )
        };
        match created {
            Ok(ms) => {
                store.milestones.update(|list| list.push(ms));
                title_draft.set(String::new());
                ms_error.set(None);
            }
            Err(err) => {
                ms_error.set(Some(format!("Could not create milestone: {err}")));
            }
        }
    };

    view()
        .w_full()
        .gap(px(14.0))
        .child(
            ec_card(theme)
                .w_full()
                .gap(px(10.0))
                .child(
                    text("New Milestone")
                        .text_size(crate::ui::fpx(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(view().flex_1().min_w(px(180.0)).child(ec_input(
                            theme,
                            "Milestone title (e.g. Book Launch, Anniversary)...",
                            title_draft,
                            move |_| add_milestone(),
                        )))
                        .child(view().w(px(136.0)).child(ec_input(
                            theme,
                            "YYYY-MM-DD",
                            date_draft,
                            move |_| add_milestone(),
                        )))
                        .child(ec_pill_tab(
                            theme,
                            "Days Until",
                            move || !is_countup.get(),
                            move || is_countup.set(false),
                        ))
                        .child(ec_pill_tab(
                            theme,
                            "Days Since",
                            move || is_countup.get(),
                            move || is_countup.set(true),
                        ))
                        .child(ec_button(
                            theme,
                            ButtonTone::Primary,
                            "Add Milestone",
                            add_milestone,
                        )),
                )
                .child(dynamic(move || {
                    let Some(err) = ms_error.get() else {
                        return view().into_element();
                    };
                    text(err)
                        .text_size(crate::ui::fpx(12.0))
                        .text_color(move || theme.get().palette().danger)
                        .into_element()
                })),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("Milestones")
                        .text_size(crate::ui::fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    format!("Reference {}", store.today.get())
                })),
        )
        .child(dynamic(move || {
            let ids = milestone_ids.get();
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .gap(px(16.0))
                .children(
                    ids.into_iter()
                        .map(move |milestone_id| milestone_card(store, milestone_id)),
                )
        }))
}

fn milestone_card(store: AppStore, milestone_id: u64) -> impl IntoElement {
    let theme = store.theme;
    let initial = store
        .milestones
        .with_untracked(|list| list.iter().find(|m| m.id() == milestone_id).cloned());
    let direction = initial
        .as_ref()
        .map_or(MilestoneDirection::CountDown, |m| m.direction());
    let mode = initial
        .as_ref()
        .map_or(DayCountMode::CalendarDays, |m| m.count_mode());

    let bar_tone = match direction {
        MilestoneDirection::CountDown => BadgeTone::Accent,
        MilestoneDirection::CountUp => BadgeTone::Success,
    };
    let dir_label = match direction {
        MilestoneDirection::CountDown => "Days Until",
        MilestoneDirection::CountUp => "Days Since",
    };
    let mode_label = match mode {
        DayCountMode::WorkdaysOnly => "Workdays only",
        DayCountMode::CalendarDays => "Calendar days",
    };

    let progress_fn = move || -> f32 {
        let today = today_calendar_date(store);
        store.milestones.with(|list| {
            list.iter()
                .find(|m| m.id() == milestone_id)
                .map_or(0.0, |m| m.progress(today))
        })
    };

    ec_card(theme)
        .flex_1()
        .min_w(px(300.0))
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_start()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .flex_1()
                        .gap(px(3.0))
                        .child(
                            text(move || {
                                store.milestones.with(|list| {
                                    list.iter()
                                        .find(|m| m.id() == milestone_id)
                                        .map(|m| m.title().to_owned())
                                        .unwrap_or_default()
                                })
                            })
                            .text_size(crate::ui::fpx(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(move || {
                                store.milestones.with(|list| {
                                    list.iter()
                                        .find(|m| m.id() == milestone_id)
                                        .map(|m| match m.direction() {
                                            MilestoneDirection::CountDown => {
                                                format!("{} → {}", m.start_date(), m.target_date())
                                            }
                                            MilestoneDirection::CountUp => {
                                                format!("Anchored {}", m.start_date())
                                            }
                                        })
                                        .unwrap_or_default()
                                })
                            })
                            .text_size(crate::ui::fpx(12.0))
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(ec_badge(theme, bar_tone, dir_label))
                        .child(ec_badge(theme, BadgeTone::Neutral, mode_label)),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            text(move || {
                                let today = today_calendar_date(store);
                                store.milestones.with(|list| {
                                    list.iter()
                                        .find(|m| m.id() == milestone_id)
                                        .map(|m| format!("{}", m.signed_days(today).abs()))
                                        .unwrap_or_else(|| "0".to_owned())
                                })
                            })
                            .text_size(crate::ui::fpx(32.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(move || {
                                let today = today_calendar_date(store);
                                store.milestones.with(|list| {
                                    list.iter()
                                        .find(|m| m.id() == milestone_id)
                                        .map(|m| {
                                            let signed = m.signed_days(today);
                                            let unit = match m.count_mode() {
                                                DayCountMode::WorkdaysOnly => "workdays",
                                                DayCountMode::CalendarDays => "days",
                                            };
                                            match m.direction() {
                                                MilestoneDirection::CountDown if signed >= 0 => {
                                                    format!("{unit} remaining")
                                                }
                                                MilestoneDirection::CountDown => {
                                                    format!("{unit} past target")
                                                }
                                                MilestoneDirection::CountUp if signed >= 0 => {
                                                    format!("{unit} elapsed")
                                                }
                                                MilestoneDirection::CountUp => {
                                                    format!("{unit} until start")
                                                }
                                            }
                                        })
                                        .unwrap_or_default()
                                })
                            })
                            .text_size(crate::ui::fpx(13.0))
                            .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(
                    text(move || format!("{:.0}%", progress_fn() * 100.0))
                        .text_size(crate::ui::fpx(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(move || theme.get().palette().ink_70),
                ),
        )
        .child(ec_progress_bar(theme, progress_fn, bar_tone))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    let count = store.milestones.with(|list| {
                        list.iter()
                            .find(|m| m.id() == milestone_id)
                            .map_or(0, |m| m.reset_history().len())
                    });
                    if count == 1 {
                        "1 reset".to_owned()
                    } else {
                        format!("{count} resets")
                    }
                }))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child((direction == MilestoneDirection::CountUp).then(|| {
                            ec_button(theme, ButtonTone::Secondary, "Reset Today", move || {
                                let today = today_calendar_date(store);
                                let now = store.clock_now.get_untracked();
                                store.milestones.update(|list| {
                                    if let Some(m) =
                                        list.iter_mut().find(|m| m.id() == milestone_id)
                                    {
                                        m.reset_on_date(today, now, "Manual reset");
                                    }
                                });
                            })
                        }))
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Delete",
                            move || {
                                store
                                    .milestones
                                    .update(|list| list.retain(|m| m.id() != milestone_id));
                            },
                        )),
                ),
        )
}

// ============================================================================
// Pure helpers & reactive badges
// ============================================================================

fn reactive_badge(
    theme: Signal<ThemeId>,
    tone: impl Fn() -> BadgeTone + 'static,
    label: impl Fn() -> SharedString + 'static,
) -> impl IntoElement {
    let tone_bg = std::rc::Rc::new(tone);
    let tone_fg = std::rc::Rc::clone(&tone_bg);

    view()
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(radius::PILL))
        .bg(move || {
            let p = theme.get().palette();
            match tone_bg() {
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
                    match tone_fg() {
                        BadgeTone::Neutral => p.ink_70,
                        BadgeTone::Accent => p.accent,
                        BadgeTone::Danger => p.danger,
                        BadgeTone::Success => p.success,
                    }
                }),
        )
}

fn naive_to_civil(day: NaiveDay) -> CivilDate {
    CivilDate::try_new(day.year, day.month, day.day)
        .unwrap_or_else(|_| CivilDate::from_epoch_days(day.to_epoch_days()))
}

fn today_calendar_date(store: AppStore) -> CalendarDate {
    let day = store.today.get();
    CalendarDate::try_new(day.year, day.month, day.day)
        .unwrap_or_else(|_| CalendarDate::from_utc_instant(store.clock_now.get()))
}

fn utc_hms(instant: AbsoluteInstant) -> (u8, u8, u8) {
    let total_secs = instant.utc_ms().div_euclid(1_000).rem_euclid(86_400);
    let h = (total_secs / 3_600) as u8;
    let m = ((total_secs % 3_600) / 60) as u8;
    let s = (total_secs % 60) as u8;
    (h, m, s)
}

fn to_pinned_cities(store: AppStore) -> Vec<PinnedCity> {
    store.world_cities.with(|list| {
        list.iter()
            .map(|c| PinnedCity::new(c.city.clone(), c.tz_id.clone()))
            .collect()
    })
}

fn scrubbed_utc_instant(store: AppStore) -> AbsoluteInstant {
    let base_date = naive_to_civil(store.today.get());
    let utc_hour = store.scrubber_hour_utc.get() % 24;
    AbsoluteInstant::from_utc_ms(
        base_date
            .to_epoch_days()
            .saturating_mul(MILLIS_PER_DAY)
            .saturating_add(i64::from(utc_hour) * MILLIS_PER_HOUR),
    )
}

fn current_overlap_quality(store: AppStore) -> OverlapQuality {
    let hr = store.scrubber_hour_utc.get() % 24;
    overlap_quality_for_hour(store, hr)
}

fn overlap_quality_for_hour(store: AppStore, utc_hour: u8) -> OverlapQuality {
    let pinned = to_pinned_cities(store);
    let base_date = naive_to_civil(store.today.get());
    world_overlap_strip(&pinned, base_date)
        .ok()
        .and_then(|strip| {
            strip
                .slices
                .get(usize::from(utc_hour % 24))
                .map(|s| s.quality)
        })
        .unwrap_or(OverlapQuality::OffHours)
}

fn working_band_tone(band: WorkingBand) -> BadgeTone {
    match band {
        WorkingBand::Business => BadgeTone::Success,
        WorkingBand::Evening => BadgeTone::Accent,
        WorkingBand::Sleep => BadgeTone::Neutral,
    }
}

fn working_band_label(band: WorkingBand) -> &'static str {
    match band {
        WorkingBand::Business => "Business",
        WorkingBand::Evening => "Evening",
        WorkingBand::Sleep => "Sleep",
    }
}

fn overlap_quality_tone(quality: OverlapQuality) -> BadgeTone {
    match quality {
        OverlapQuality::Ideal => BadgeTone::Success,
        OverlapQuality::Stretch => BadgeTone::Accent,
        OverlapQuality::OffHours => BadgeTone::Neutral,
    }
}

fn overlap_quality_label(quality: OverlapQuality) -> &'static str {
    match quality {
        OverlapQuality::Ideal => "Ideal Overlap",
        OverlapQuality::Stretch => "Stretch Window",
        OverlapQuality::OffHours => "Off-Hours",
    }
}

fn desk_clock_subtitle(store: AppStore, tz_index: usize) -> String {
    let now = store.clock_now.get();
    if tz_index == 0 {
        return convert_instant(now, "UTC")
            .map(|r| {
                format!(
                    "Coordinated Universal Time · {:04}-{:02}-{:02} · UTC+00:00",
                    r.local.year, r.local.month, r.local.day
                )
            })
            .unwrap_or_else(|_| "Coordinated Universal Time · UTC+00:00".to_owned());
    }
    let city = store
        .world_cities
        .with(|list| list.get(tz_index - 1).cloned());
    match city.and_then(|c| convert_instant(now, &c.tz_id).ok().map(|r| (c.city, r))) {
        Some((name, r)) => format!(
            "{name} · {:04}-{:02}-{:02} · {} ({})",
            r.local.year,
            r.local.month,
            r.local.day,
            format_utc_offset(r.utc_offset_seconds),
            r.abbreviation,
        ),
        None => "Coordinated Universal Time · UTC+00:00".to_owned(),
    }
}

fn format_mission_badge(mission: &DismissalMission) -> String {
    match mission {
        DismissalMission::Standard => "Standard".to_owned(),
        DismissalMission::Math { difficulty } => {
            let tier = match difficulty {
                MathDifficulty::Easy => "Easy",
                MathDifficulty::Medium => "Medium",
                MathDifficulty::Hard => "Hard",
            };
            format!("Math · {tier}")
        }
        DismissalMission::MemoryGrid { grid_size, .. } => {
            format!("Memory Grid · {grid_size}×{grid_size}")
        }
        DismissalMission::TypingAffirmation { .. } => "Affirmation".to_owned(),
        DismissalMission::ShakePhone { target_shakes } => format!("Shake · {target_shakes}×"),
        DismissalMission::QrBarcode { .. } => "QR / Barcode".to_owned(),
        _ => "Mission".to_owned(),
    }
}

fn format_challenge_prompt(challenge: &MissionChallenge) -> String {
    match challenge {
        MissionChallenge::Standard => "Tap Verify Dismissal to silence alarm".to_owned(),
        MissionChallenge::Math { prompt, .. } => prompt.clone(),
        MissionChallenge::MemoryGrid {
            grid_size,
            lit_indices,
        } => format!(
            "Recall {} lit cells on {grid_size}×{grid_size} grid",
            lit_indices.len()
        ),
        MissionChallenge::TypingAffirmation { expected_phrase } => {
            format!("Type: \"{expected_phrase}\"")
        }
        MissionChallenge::ShakePhone { target_shakes } => {
            format!("Shake device {target_shakes} times")
        }
        MissionChallenge::QrBarcode { expected_token } => {
            format!("Scan registered token: {expected_token}")
        }
        _ => "Complete active dismissal mission".to_owned(),
    }
}

fn format_weekdays(set: WeekdaySet) -> String {
    if set.is_empty() {
        return "One-shot".to_owned();
    }
    if set == WeekdaySet::EVERY_DAY {
        return "Every day".to_owned();
    }
    if set == WeekdaySet::WEEKDAYS {
        return "Mon – Fri".to_owned();
    }
    if set == WeekdaySet::WEEKENDS {
        return "Sat – Sun".to_owned();
    }
    let labels = [
        (Weekday::Mon, "Mon"),
        (Weekday::Tue, "Tue"),
        (Weekday::Wed, "Wed"),
        (Weekday::Thu, "Thu"),
        (Weekday::Fri, "Fri"),
        (Weekday::Sat, "Sat"),
        (Weekday::Sun, "Sun"),
    ];
    let mut parts = Vec::new();
    for (day, name) in labels {
        if set.contains(day) {
            parts.push(name);
        }
    }
    parts.join(", ")
}
