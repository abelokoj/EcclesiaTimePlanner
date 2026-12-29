//! Argus-inspired About page for Ecclesia Time Planner.
//!
//! Displays the live app identity, version and build details, one-click
//! release-notes ("What's new") and in-app update checking with live spinner,
//! sanitized diagnostic copy and local data folder reveal, and project /
//! repository link cards styled with `nsh-ui` tokens and Kubai Icons.

use ecclesia_time_platform::local_app_data_dir;
use nsh_base::button;
use nsh_core::prelude::*;
use nsh_ui::{BadgeVariant, Size, badge as ui_badge};

use crate::state::{AppStore, DialogKind};
use crate::ui::{
    controls::{
        count_pill, page_header, panel_card, primary_button, subtle_button, ui_divider, ui_spinner,
    },
    icons::{IconKind, icon},
    theme::{ThemeId, radius},
};
use crate::updater::{
    AppUpdateStatus, CURRENT_VERSION, DISCUSSIONS_URL, ISSUES_URL, RELEASES_PAGE_URL,
    REPOSITORY_URL, UPDATE_GITHUB_REPO,
};

/// Human-readable platform and architecture label (`Windows x64`, `macOS arm64`, etc.).
fn platform_label() -> &'static str {
    let os = if cfg!(target_os = "windows") {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else if cfg!(target_os = "linux") {
        "Linux"
    } else {
        std::env::consts::OS
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    match (os, arch) {
        ("Windows", "x64") => "Windows x64",
        ("Windows", "arm64") => "Windows arm64",
        ("macOS", "arm64") => "macOS arm64",
        ("macOS", "x64") => "macOS x64",
        ("Linux", "x64") => "Linux x64",
        ("Linux", "arm64") => "Linux arm64",
        _ => std::env::consts::OS,
    }
}

/// Builds a privacy-safe diagnostic summary (contains zero personal tasks, notes, or usernames).
fn diagnostic_summary(store: AppStore) -> String {
    let theme_label = store.theme.get_untracked().label();
    let icon_pack = store.icon_pack_style.get_untracked().label();
    let app_icon = store.settings.with_untracked(|s| s.app_icon.label());
    let auto_check = if store.settings.with_untracked(|s| s.auto_check_updates) {
        "Notify"
    } else {
        "Off"
    };
    format!(
        "Ecclesia Time Planner v{CURRENT_VERSION}\nPlatform: {}\nRuntime: Native Shell (NSH) 0.11.1 | nsh-ui 0.2.0\nTheme: {theme_label}\nIcon pack: {icon_pack}\nApp icon: {app_icon}\nAuto-check updates: {auto_check}\nUpdate source: {UPDATE_GITHUB_REPO}",
        platform_label()
    )
}

fn hero_app_icon(store: AppStore) -> impl IntoElement {
    view()
        .w(px(72.0))
        .h(px(72.0))
        .flex_shrink(0.0)
        .rounded(px(16.0))
        .border_curve(BorderCurve::Continuous)
        .overflow_hidden()
        .border_1()
        .border_color(move || store.theme.get().palette().line)
        .child(dynamic(move || {
            let (icon_id, date_style) = store
                .settings
                .with(|s| (s.app_icon, s.world_clock_date_style));
            let (month, day) = store.today_month_day();
            image(
                icon_id
                    .tile_data_uri_for_date(month, day, date_style)
                    .into_owned(),
            )
            .w(px(72.0))
            .h(px(72.0))
            .rounded(px(16.0))
            .object_fit(ResizeMode::Contain)
            .accessibility_elements_hidden(true)
        }))
}

fn diag_cell(
    theme: Signal<ThemeId>,
    label: &'static str,
    value: impl IntoReactive<SharedString>,
) -> impl IntoElement {
    view()
        .flex_1()
        .min_w(px(200.0))
        .p(px(12.0))
        .rounded(px(radius::CONTROL))
        .border_curve(BorderCurve::Continuous)
        .bg(move || theme.get().palette().base)
        .border_1()
        .border_color(move || theme.get().palette().line)
        .gap(px(4.0))
        .child(
            text(label)
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme.get().palette().muted),
        )
        .child(
            text(value)
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .tabular_nums()
                .text_color(move || theme.get().palette().ink),
        )
}

fn external_link_chip(
    store: AppStore,
    icon_kind: IconKind,
    label: &'static str,
    url: &'static str,
) -> impl IntoElement {
    let theme = store.theme;
    button()
        .accessibility_label(format!("Open {label} in browser"))
        .cursor(Cursor::Pointer)
        .on_press(move || store.open_update_release_page(Some(url)))
        .px(px(12.0))
        .py(px(7.0))
        .rounded(px(radius::CHIP))
        .border_curve(BorderCurve::Continuous)
        .bg(move || theme.get().palette().base)
        .border_1()
        .border_color(move || theme.get().palette().line)
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .transition_colors()
        .hover(move |s| {
            s.bg(move || theme.get().palette().well)
                .border_color(move || theme.get().palette().accent.opacity(0.5))
        })
        .active(|s| s.scale(0.98))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(icon(icon_kind, 14.0, move || theme.get().palette().muted))
        .child(
            text(label)
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme.get().palette().text),
        )
        .child(icon(IconKind::ArrowUpRight, 12.0, move || {
            theme.get().palette().muted
        }))
}

fn project_link_card(
    store: AppStore,
    icon_kind: IconKind,
    title: &'static str,
    subtitle: &'static str,
    primary_url: &'static str,
    quick_links: Vec<(IconKind, &'static str, &'static str)>,
) -> impl IntoElement {
    let theme = store.theme;
    let mut chips = view().w_full().flex_row().flex_wrap().gap(px(8.0));
    for (k, lbl, u) in quick_links {
        chips = chips.child(external_link_chip(store, k, lbl, u));
    }

    panel_card(theme)
        .flex_1()
        .min_w(px(300.0))
        .p(px(20.0))
        .gap(px(14.0))
        .child(
            // Subtle top accent bar matching Argus's link card visual anchor
            view()
                .w(px(32.0))
                .h(px(3.0))
                .rounded(px(radius::PILL))
                .bg(move || theme.get().palette().accent),
        )
        .child(
            button()
                .accessibility_label(format!("Open {title}"))
                .cursor(Cursor::Pointer)
                .on_press(move || store.open_update_release_page(Some(primary_url)))
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .rounded(px(radius::CONTROL))
                .transition_colors()
                .hover(move |s| s.opacity(0.88))
                .child(
                    view()
                        .w(px(40.0))
                        .h(px(40.0))
                        .flex_shrink(0.0)
                        .items_center()
                        .justify_center()
                        .rounded(px(radius::CONTROL))
                        .border_curve(BorderCurve::Continuous)
                        .bg(move || theme.get().palette().tint)
                        .child(icon(icon_kind, 20.0, move || theme.get().palette().accent)),
                )
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .gap(px(2.0))
                        .child(
                            text(title)
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(subtitle)
                                .text_size(px(12.5))
                                .text_color(move || theme.get().palette().muted),
                        ),
                )
                .child(icon(IconKind::ExternalLink, 15.0, move || {
                    theme.get().palette().muted
                })),
        )
        .child(chips)
}

/// Renders the Argus-inspired About workspace.
pub(crate) fn render(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let subtitle = text("Version, software updates, diagnostics, and project resources")
        .text_size(px(14.0))
        .text_color(move || theme.get().palette().muted)
        .into_element();

    // 1. Hero card (App mark + Identity & status + What's New / Check for Updates actions)
    let hero_actions = view()
        .flex_shrink(0.0)
        .gap(px(8.0))
        .min_w(px(184.0))
        .child(subtle_button(
            theme,
            Some(IconKind::Sparkles),
            "What's new",
            false,
            move || store.open_dialog(DialogKind::WhatsNew),
        ))
        .child(dynamic(move || match store.update_status.get() {
            AppUpdateStatus::Checking => {
                subtle_button(theme, None, "Checking...", false, move || {}).into_element()
            }
            AppUpdateStatus::Available(info) => primary_button(
                theme,
                Some(IconKind::Download),
                format!("Update v{}", info.version),
                move || store.open_dialog(DialogKind::UpdateRelease),
            )
            .into_element(),
            AppUpdateStatus::Downloading { info, .. } => subtle_button(
                theme,
                Some(IconKind::Download),
                format!("Downloading v{}...", info.version),
                false,
                move || store.open_dialog(DialogKind::UpdateRelease),
            )
            .into_element(),
            AppUpdateStatus::ReadyToInstall { info } => primary_button(
                theme,
                Some(IconKind::Check),
                format!("Install v{}", info.version),
                move || store.open_dialog(DialogKind::UpdateRelease),
            )
            .into_element(),
            _ => primary_button(
                theme,
                Some(IconKind::Download),
                "Check for updates",
                move || store.check_for_updates(),
            )
            .into_element(),
        }));

    let hero_card = panel_card(theme)
        .test_id("about-hero-card")
        .w_full()
        .p(px(24.0))
        .gap(px(16.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(20.0))
                .child(hero_app_icon(store))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(240.0))
                        .gap(px(5.0))
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    text("Ecclesia Time Planner")
                                        .text_size(px(22.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(count_pill(theme, format!("v{CURRENT_VERSION} | Stable"))),
                        )
                        .child(
                            text("Calm, offline-first daily planning, deep focus, and encrypted local time tracking.")
                                .text_size(px(13.5))
                                .text_color(move || theme.get().palette().text),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .pt(px(2.0))
                                .child(icon(IconKind::ShieldCheck, 14.0, move || {
                                    theme.get().palette().green
                                }))
                                .child(
                                    text("Encrypted local vault | Zero telemetry")
                                        .text_size(px(12.5))
                                        .text_color(move || theme.get().palette().muted),
                                ),
                        )
                        .child(
                            text("Copyright (c) 2026 Ecclesia Software Labs")
                                .text_size(px(12.0))
                                .text_color(move || theme.get().palette().muted),
                        ),
                )
                .child(hero_actions),
        )
        .child(dynamic(move || match store.update_status.get() {
            AppUpdateStatus::Checking => view()
                .w_full()
                .pt(px(8.0))
                .border_t_1()
                .border_color(move || theme.get().palette().line)
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(ui_spinner(Size::Sm, "Checking for software updates"))
                .child(
                    text("Checking GitHub Releases for a newer version...")
                        .text_size(px(12.5))
                        .text_color(move || theme.get().palette().muted),
                )
                .into_element(),
            AppUpdateStatus::UpToDate { version } => view()
                .w_full()
                .pt(px(8.0))
                .border_t_1()
                .border_color(move || theme.get().palette().line)
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(icon(IconKind::CircleCheck, 15.0, move || {
                    theme.get().palette().green
                }))
                .child(
                    text(format!("You are running the latest version (v{version})."))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().green),
                )
                .into_element(),
            AppUpdateStatus::ScheduledOnQuit { version } => view()
                .w_full()
                .pt(px(8.0))
                .border_t_1()
                .border_color(move || theme.get().palette().line)
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    text(format!(
                        "Update v{version} is staged and will install when you close the app."
                    ))
                    .text_size(px(12.5))
                    .text_color(move || theme.get().palette().text),
                )
                .child(primary_button(
                    theme,
                    Some(IconKind::Check),
                    "Install & relaunch",
                    move || store.install_update_and_relaunch(),
                ))
                .into_element(),
            _ => view().into_element(),
        }));

    // 2. Diagnostics & Local Data card (modeled on Argus's diagnostics section)
    let data_dir_str = local_app_data_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "Local app data folder".to_owned());
    let reveal_dir = local_app_data_dir();

    let diagnostics_card = panel_card(theme)
        .w_full()
        .p(px(20.0))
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
                            text("Build & Diagnostics")
                                .text_size(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text("Sanitized build metadata for issue reports (contains no personal workspace data).")
                                .text_size(px(12.5))
                                .text_color(move || theme.get().palette().muted),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(subtle_button(
                            theme,
                            Some(IconKind::Copy),
                            "Copy diagnostics",
                            true,
                            move || {
                                let summary = diagnostic_summary(store);
                                spawn(async move {
                                    let _ = set_clipboard_text(summary).await;
                                    store.notify("Diagnostics copied to clipboard", false);
                                });
                            },
                        ))
                        .child(subtle_button(
                            theme,
                            Some(IconKind::FolderOpen),
                            "Reveal data folder",
                            true,
                            move || {
                                if let Some(dir) = reveal_dir.clone() {
                                    spawn(async move {
                                        if let Err(err) = reveal_path(dir).await {
                                            store.notify(
                                                format!("Could not open folder: {err}"),
                                                false,
                                            );
                                        }
                                    });
                                }
                            },
                        )),
                ),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .gap(px(10.0))
                .child(diag_cell(theme, "Version", format!("v{CURRENT_VERSION}")))
                .child(diag_cell(theme, "Platform", platform_label()))
                .child(diag_cell(
                    theme,
                    "UI Framework",
                    "Native Shell 0.11.1 | nsh-ui 0.2.0",
                ))
                .child(diag_cell(theme, "Icon Pack", move || {
                    SharedString::from(store.icon_pack_style.get().label())
                })),
        )
        .child(
            view()
                .w_full()
                .p(px(10.0))
                .rounded(px(radius::CHIP))
                .bg(move || theme.get().palette().base)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    text("Data folder")
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().muted),
                )
                .child(
                    text(data_dir_str)
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(12.0))
                        .text_color(move || theme.get().palette().text),
                ),
        );

    // 3. Project & Source Repository Link Cards (modeled on Argus's paired link cards)
    let links_row = view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .gap(px(14.0))
        .child(project_link_card(
            store,
            IconKind::Globe2,
            "Project & Releases",
            "Release downloads, showcase walkthrough, and documentation",
            RELEASES_PAGE_URL,
            vec![
                (IconKind::Download, "Downloads", RELEASES_PAGE_URL),
                (IconKind::BookOpen, "Guide", REPOSITORY_URL),
            ],
        ))
        .child(project_link_card(
            store,
            IconKind::GitBranch,
            "Source Repository",
            UPDATE_GITHUB_REPO,
            REPOSITORY_URL,
            vec![
                (IconKind::CircleAlert, "Issues", ISSUES_URL),
                (IconKind::Sparkles, "Discussions", DISCUSSIONS_URL),
                (IconKind::Download, "Releases", RELEASES_PAGE_URL),
            ],
        ));

    // 4. Open-source stack & credits card
    let tech_items = [
        "Pure Rust (Edition 2024)",
        "Native Shell (NSH) 0.11.1",
        "nsh-ui 0.2.0",
        "Kubai Icons",
        "Argon2id + XChaCha20-Poly1305",
        "Offline World Atlas",
    ];
    let mut tech_row = view().w_full().flex_row().flex_wrap().gap(px(8.0));
    for item in tech_items {
        tech_row = tech_row.child(
            ui_badge()
                .variant(BadgeVariant::Outline)
                .child(text(item).text_size(px(12.0))),
        );
    }

    let credits_card = panel_card(theme)
        .w_full()
        .p(px(20.0))
        .gap(px(12.0))
        .child(
            text("Built With")
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(tech_row)
        .child(ui_divider())
        .child(
            text("All planner data stays encrypted on your device by default. Update checks run only when enabled in Settings or triggered manually.")
                .text_size(px(12.5))
                .text_color(move || theme.get().palette().muted),
        );

    view()
        .w_full()
        .child(page_header(theme, "About", Some(subtitle), view()))
        .child(
            view()
                .w_full()
                .max_w(px(840.0))
                .gap(px(16.0))
                .child(hero_card)
                .child(diagnostics_card)
                .child(links_row)
                .child(credits_card),
        )
}
