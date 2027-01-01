//! Settings workspace with 10-theme dual-tone palette switcher, 6-style live
//! Tickmark picker, grouped 21-icon App Icon picker, workspace preferences,
//! local encrypted backup actions, and keyboard shortcuts reference.

use std::f32::consts::{FRAC_PI_4, PI, TAU};

use ecclesia_time_platform::{AppIconGroup, AppIconId, WorldClockDateStyle};
use nsh_base::button;
use nsh_core::prelude::*;
use nsh_ui::{BadgeVariant, Size, ToggleVariant, badge, switch, toggle_group, toggle_group_item};

use crate::data::world_cities::{ExtendedAtlasStatus, PART0_PLACE_COUNT, format_place_count};
use crate::data::{
    FocusSceneId, SCENE_LOOP_INTERVALS, SceneCategory, SceneLoopScope, format_loop_interval,
};
use crate::state::{
    AppStore, ConfirmAction, DayVesselColorMode, DayVesselPreference, DayVesselStyle,
    DayVesselUnits, DialTrailStyle, DialogKind, FocusDialVariant, HabitBoxShape, HabitBoxStyle,
    ProjectFolderStyle, ScheduleRoadmapStyle, TICKMARK_SIZE_PRESETS, format_micros_suffix,
    sunday_of_iso,
};
use crate::ui::{
    controls::{
        inline_unit_input, kbd_badge, page_header, panel_card, primary_button, segmented_control,
        subtle_button, ui_progress, ui_spinner,
    },
    icons::{IconKind, IconPackStyle, TickmarkStyle, icon, icon_preview, tickmark_glyph},
    theme::{ThemeId, radius},
    vessels::{DayVesselData, paint_day_vessels},
};
use crate::updater::{
    AppUpdateStatus, CURRENT_VERSION, RELEASES_PAGE_URL, UPDATE_GITHUB_REPO, format_bytes,
};

/// Draws the circular dual-tone theme swatch (`20x20`, background half + accent half).
fn dual_tone_swatch(theme_id: ThemeId) -> CanvasView {
    let (a, b) = theme_id.swatch();
    canvas(move || {
        let cx = 10.0_f32;
        let cy = 10.0_f32;
        let r = 9.0_f32;
        let split = FRAC_PI_4;
        Painter::new()
            .fill_color(a)
            .begin_path()
            .arc(cx, cy, r, 0.0, TAU)
            .fill()
            .fill_color(b)
            .begin_path()
            .move_to(cx, cy)
            .arc(cx, cy, r, split, split + PI)
            .close_path()
            .fill()
            .stroke_color(black().opacity(0.22))
            .line_width(1.0)
            .begin_path()
            .arc(cx, cy, r, 0.0, TAU)
            .stroke()
    })
    .w(px(20.0))
    .h(px(20.0))
    .flex_shrink(0.0)
}

fn pref_row(
    theme: Signal<ThemeId>,
    label: &'static str,
    last: bool,
    control: impl IntoElement,
) -> impl IntoElement {
    let mut row = view()
        .w_full()
        .min_h(px(56.0))
        .py(px(8.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(14.0));
    if !last {
        row = row
            .border_b_1()
            .border_color(move || theme.get().palette().line);
    }
    row.child(
        text(label)
            .text_size(px(14.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(move || theme.get().palette().ink),
    )
    .child(control)
}

/// Renders the Settings workspace.
pub(crate) fn render(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let subtitle = text("Preferences for this workspace")
        .text_size(px(14.0))
        .text_color(move || theme.get().palette().muted)
        .into_element();

    // 1. 10-Theme Grid (2 rows of 5)
    let themes = ThemeId::all();
    let mut theme_grid = view().w_full().gap(px(8.0));
    for chunk in themes.chunks(5) {
        let mut row = view().w_full().flex_row().gap(px(8.0));
        for &candidate in chunk {
            let is_active = move || store.theme.get() == candidate;
            row = row.child(
                button()
                    .accessibility_label(format!("Theme {}", candidate.label()))
                    .selected(is_active)
                    .cursor(Cursor::Pointer)
                    .on_press(move || store.set_theme(candidate))
                    .flex_1()
                    .min_w(px(0.0))
                    .min_h(px(42.0))
                    .px(px(10.0))
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .rounded(px(radius::CONTROL))
                    .bg(move || {
                        let p = theme.get().palette();
                        if is_active() { p.tint } else { p.panel }
                    })
                    .border_1()
                    .border_color(move || {
                        let p = theme.get().palette();
                        if is_active() { p.accent } else { p.line }
                    })
                    .hover(move |s| s.bg(move || theme.get().palette().well))
                    .focus_visible(move |s| {
                        s.outline(px(2.0))
                            .outline_color(move || theme.get().palette().accent)
                    })
                    .child(dual_tone_swatch(candidate))
                    .child(
                        text(candidate.label())
                            .flex_1()
                            .min_w(px(0.0))
                            .truncate()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || theme.get().palette().ink),
                    )
                    .child(when(is_active, move || {
                        icon(IconKind::Check, 15.0, move || theme.get().palette().accent)
                    })),
            );
        }
        theme_grid = theme_grid.child(row);
    }

    // 1b. UI Icon Style Picker (Kubai Layered Default + Duotone / Line / Classic Line legacy option)
    let mut icon_style_row = view().w_full().flex_row().flex_wrap().gap(px(9.0));
    for pack in IconPackStyle::all() {
        let is_selected = move || store.icon_pack_style.get() == pack;
        icon_style_row = icon_style_row.child(
            button()
                .accessibility_label(format!("Icon style {}", pack.label()))
                .selected(is_selected)
                .on_press(move || store.set_icon_pack_style(pack))
                .flex_1()
                .min_w(px(175.0))
                .p(px(12.0))
                .gap(px(8.0))
                .rounded(px(radius::BLOCK))
                .border_curve(BorderCurve::Continuous)
                .bg(move || {
                    let p = theme.get().palette();
                    if is_selected() { p.tint } else { p.panel }
                })
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_selected() { p.accent } else { p.line }
                })
                .transition_colors()
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .active(|s| s.scale(0.98))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            text(pack.label())
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if is_selected() { p.accent } else { p.ink }
                                }),
                        )
                        .child(when(is_selected, move || {
                            icon(IconKind::Check, 14.0, move || theme.get().palette().accent)
                        })),
                )
                .child(
                    view()
                        .w_full()
                        .py(px(8.0))
                        .px(px(8.0))
                        .rounded(px(radius::CHIP))
                        .bg(move || theme.get().palette().base)
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(icon_preview(pack, IconKind::Sun, 25.0, move || {
                            theme.get().palette().accent
                        }))
                        .child(icon_preview(
                            pack,
                            IconKind::CalendarDays,
                            25.0,
                            move || theme.get().palette().ink,
                        ))
                        .child(icon_preview(pack, IconKind::Timer, 25.0, move || {
                            theme.get().palette().green
                        }))
                        .child(icon_preview(pack, IconKind::BellRing, 25.0, move || {
                            theme.get().palette().muted
                        })),
                )
                .child(
                    text(pack.subtitle())
                        .text_size(px(11.5))
                        .text_color(move || theme.get().palette().muted),
                ),
        );
    }

    let icon_style_section = view()
        .w_full()
        .pt(px(14.0))
        .gap(px(8.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("Icon style")
                        .text_size(px(14.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(move || SharedString::from(store.icon_pack_style.get().label()))
                        .text_size(px(12.0))
                        .text_color(move || theme.get().palette().muted),
                ),
        )
        .child(icon_style_row);

    // 2. 6-Style Tickmark Picker
    let mut tick_row = view().w_full().flex_row().gap(px(9.0));
    for style in TickmarkStyle::all() {
        let is_selected = move || store.tickmark_style.get() == style;
        tick_row = tick_row.child(
            button()
                .accessibility_label(format!("Tickmark style {}", style.label()))
                .selected(is_selected)
                .cursor(Cursor::Pointer)
                .on_press(move || store.set_tickmark_style(style))
                .flex_1()
                .min_w(px(0.0))
                .min_h(px(102.0))
                .relative()
                .px(px(8.0))
                .py(px(14.0))
                .items_center()
                .justify_center()
                .gap(px(9.0))
                .rounded(px(13.0))
                .bg(move || {
                    let p = theme.get().palette();
                    if is_selected() { p.tint } else { p.panel }
                })
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_selected() { p.accent } else { p.line }
                })
                .hover(move |s| s.bg(move || theme.get().palette().base))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                // Top-right radio dot
                .child(
                    view()
                        .absolute()
                        .top(px(8.0))
                        .right(px(8.0))
                        .w(px(14.0))
                        .h(px(14.0))
                        .items_center()
                        .justify_center()
                        .rounded(px(7.0))
                        .border_1()
                        .border_color(move || {
                            let p = theme.get().palette();
                            if is_selected() {
                                p.accent
                            } else {
                                p.muted.opacity(0.6)
                            }
                        })
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_selected() { p.accent } else { p.panel }
                        })
                        .child(when(is_selected, move || {
                            view()
                                .w(px(6.0))
                                .h(px(6.0))
                                .rounded(px(3.0))
                                .bg(move || theme.get().palette().panel)
                        })),
                )
                // High-contrast green circular tickmark preview badge (live size)
                .child(
                    view()
                        .w(px(38.0))
                        .h(px(38.0))
                        .items_center()
                        .justify_center()
                        .rounded(px(19.0))
                        .bg(move || theme.get().palette().green_fill)
                        .child(dynamic(move || {
                            let sz = f32::from(store.settings.with(|s| s.tickmark_size_px));
                            tickmark_glyph(move || style, sz, move || {
                                theme.get().palette().on_green
                            })
                        })),
                )
                .child(
                    text(style.label())
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_selected() { p.accent } else { p.text }
                        }),
                ),
        );
    }

    let tick_size_text = signal(
        store
            .settings
            .with_untracked(|s| s.tickmark_size_px.to_string()),
    );
    let mut tick_size_row = view().flex_row().flex_wrap().items_center().gap(px(6.0));
    for &px_sz in &TICKMARK_SIZE_PRESETS {
        let is_sel = move || store.settings.with(|s| s.tickmark_size_px == px_sz);
        let label_txt = if px_sz == 25 {
            format!("{px_sz}px (Default)")
        } else {
            format!("{px_sz}px")
        };
        tick_size_row = tick_size_row.child(
            button()
                .accessibility_label(format!("Tickmark size {px_sz}px"))
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    store.set_tickmark_size_px(px_sz);
                    tick_size_text.set(px_sz.to_string());
                })
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(radius::CHIP))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.accent } else { p.line }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.tint } else { p.panel }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(
                    text(label_txt)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.accent } else { p.text }
                        }),
                ),
        );
    }
    tick_size_row = tick_size_row.child(inline_unit_input(
        theme,
        "Custom tickmark size px",
        "px",
        34.0,
        tick_size_text,
        move || {
            let cur = store.settings.with(|s| s.tickmark_size_px);
            !TICKMARK_SIZE_PRESETS.contains(&cur)
        },
        move |raw| {
            tick_size_text.set(raw.to_owned());
            if let Ok(v) = raw.trim().parse::<u8>()
                && (12..=34).contains(&v)
            {
                store.set_tickmark_size_px(v);
            }
        },
        move |raw| {
            if let Ok(v) = raw.trim().parse::<u8>() {
                let clamped = v.clamp(12, 34);
                store.set_tickmark_size_px(clamped);
                tick_size_text.set(clamped.to_string());
            } else {
                let cur = store.settings.with_untracked(|s| s.tickmark_size_px);
                tick_size_text.set(cur.to_string());
            }
        },
    ));

    let mut habit_box_row = view().w_full().flex_row().gap(px(9.0));
    for box_style in HabitBoxStyle::all() {
        let is_sel = move || store.settings.with(|s| s.habit_box_style == box_style);
        let is_def = box_style == HabitBoxStyle::SoftColor;
        habit_box_row = habit_box_row.child(
            button()
                .accessibility_label(format!("Habit box style {}", box_style.label()))
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || store.set_habit_box_style(box_style))
                .flex_1()
                .min_w(px(0.0))
                .p(px(11.0))
                .gap(px(8.0))
                .rounded(px(radius::BLOCK))
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.tint } else { p.panel }
                })
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.accent } else { p.line }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    text(box_style.label())
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || {
                                            let p = theme.get().palette();
                                            if is_sel() { p.accent } else { p.ink }
                                        }),
                                )
                                .child(when(
                                    move || is_def,
                                    move || {
                                        view()
                                            .px(px(5.5))
                                            .py(px(1.5))
                                            .rounded(px(5.0))
                                            .bg(move || theme.get().palette().well)
                                            .child(
                                                text("Default")
                                                    .text_size(px(10.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(move || {
                                                        theme.get().palette().accent
                                                    }),
                                            )
                                    },
                                )),
                        )
                        .child(when(is_sel, move || {
                            icon(IconKind::Check, 14.0, move || theme.get().palette().accent)
                        })),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        // Unticked preview box
                        .child(
                            view()
                                .w(px(28.0))
                                .h(px(28.0))
                                .rounded(move || {
                                    px(store.settings.with(|s| s.habit_box_shape.radius_for(28.0)))
                                })
                                .border(px(2.0))
                                .border_color(move || {
                                    let p = theme.get().palette();
                                    let solid_open =
                                        store.settings.with(|s| s.task_circle_solid_open);
                                    match box_style {
                                        HabitBoxStyle::SoftColor => {
                                            if solid_open {
                                                p.green_fill
                                            } else {
                                                p.green_soft_border
                                            }
                                        }
                                        HabitBoxStyle::CleanOutline | HabitBoxStyle::ThemeFill => {
                                            p.box_border
                                        }
                                    }
                                })
                                .bg(move || {
                                    let p = theme.get().palette();
                                    let solid_open =
                                        store.settings.with(|s| s.task_circle_solid_open);
                                    match box_style {
                                        HabitBoxStyle::CleanOutline => p.panel.opacity(0.0),
                                        HabitBoxStyle::ThemeFill => p.well,
                                        HabitBoxStyle::SoftColor => {
                                            if solid_open {
                                                p.green_fill
                                            } else {
                                                p.green_soft
                                            }
                                        }
                                    }
                                }),
                        )
                        // Ticked preview box
                        .child(
                            view()
                                .w(px(28.0))
                                .h(px(28.0))
                                .items_center()
                                .justify_center()
                                .rounded(move || {
                                    px(store.settings.with(|s| s.habit_box_shape.radius_for(28.0)))
                                })
                                .border(px(2.0))
                                .border_color(move || theme.get().palette().green_fill)
                                .bg(move || {
                                    let p = theme.get().palette();
                                    if store.settings.with(|s| s.task_circle_solid_done) {
                                        p.green_fill
                                    } else {
                                        p.green_soft
                                    }
                                })
                                .child(dynamic(move || {
                                    let sz = (f32::from(
                                        store.settings.with(|s| s.tickmark_size_px),
                                    ) * 0.72)
                                        .clamp(13.0, 22.0);
                                    tickmark_glyph(
                                        move || store.tickmark_style.get(),
                                        sz,
                                        move || {
                                            let p = theme.get().palette();
                                            if store.settings.with(|s| s.task_circle_solid_done) {
                                                p.on_green
                                            } else {
                                                p.green_fill
                                            }
                                        },
                                    )
                                })),
                        ),
                )
                .child(
                    text(box_style.description())
                        .text_size(px(11.5))
                        .text_color(move || theme.get().palette().muted),
                ),
        );
    }

    let mut habit_shape_row = view().w_full().flex_row().gap(px(9.0));
    for box_shape in HabitBoxShape::all() {
        let is_sel = move || store.settings.with(|s| s.habit_box_shape == box_shape);
        let is_def = box_shape == HabitBoxShape::Circle;
        let preview_radius = box_shape.radius_for(28.0);
        habit_shape_row = habit_shape_row.child(
            button()
                .accessibility_label(format!("Habit box shape {}", box_shape.label()))
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || store.set_habit_box_shape(box_shape))
                .flex_1()
                .min_w(px(0.0))
                .p(px(11.0))
                .gap(px(8.0))
                .rounded(px(radius::BLOCK))
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.tint } else { p.panel }
                })
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.accent } else { p.line }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    text(box_shape.label())
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || {
                                            let p = theme.get().palette();
                                            if is_sel() { p.accent } else { p.ink }
                                        }),
                                )
                                .child(when(
                                    move || is_def,
                                    move || {
                                        view()
                                            .px(px(5.5))
                                            .py(px(1.5))
                                            .rounded(px(5.0))
                                            .bg(move || theme.get().palette().well)
                                            .child(
                                                text("Default")
                                                    .text_size(px(10.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(move || {
                                                        theme.get().palette().accent
                                                    }),
                                            )
                                    },
                                )),
                        )
                        .child(when(is_sel, move || {
                            icon(IconKind::Check, 14.0, move || theme.get().palette().accent)
                        })),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            view()
                                .w(px(28.0))
                                .h(px(28.0))
                                .rounded(px(preview_radius))
                                .border(px(2.0))
                                .border_color(move || {
                                    let p = theme.get().palette();
                                    let solid_open =
                                        store.settings.with(|s| s.task_circle_solid_open);
                                    match store.settings.with(|s| s.habit_box_style) {
                                        HabitBoxStyle::SoftColor => {
                                            if solid_open {
                                                p.green_fill
                                            } else {
                                                p.green_soft_border
                                            }
                                        }
                                        HabitBoxStyle::CleanOutline | HabitBoxStyle::ThemeFill => {
                                            p.box_border
                                        }
                                    }
                                })
                                .bg(move || {
                                    let p = theme.get().palette();
                                    let solid_open =
                                        store.settings.with(|s| s.task_circle_solid_open);
                                    match store.settings.with(|s| s.habit_box_style) {
                                        HabitBoxStyle::CleanOutline => p.panel.opacity(0.0),
                                        HabitBoxStyle::ThemeFill => p.well,
                                        HabitBoxStyle::SoftColor => {
                                            if solid_open {
                                                p.green_fill
                                            } else {
                                                p.green_soft
                                            }
                                        }
                                    }
                                }),
                        )
                        .child(
                            view()
                                .w(px(28.0))
                                .h(px(28.0))
                                .items_center()
                                .justify_center()
                                .rounded(px(preview_radius))
                                .border(px(2.0))
                                .border_color(move || theme.get().palette().green_fill)
                                .bg(move || {
                                    let p = theme.get().palette();
                                    if store.settings.with(|s| s.task_circle_solid_done) {
                                        p.green_fill
                                    } else {
                                        p.green_soft
                                    }
                                })
                                .child(dynamic(move || {
                                    let sz =
                                        (f32::from(store.settings.with(|s| s.tickmark_size_px))
                                            * 0.72)
                                            .clamp(12.0, 22.0);
                                    tickmark_glyph(
                                        move || store.tickmark_style.get(),
                                        sz,
                                        move || {
                                            let p = theme.get().palette();
                                            if store.settings.with(|s| s.task_circle_solid_done) {
                                                p.on_green
                                            } else {
                                                p.green_fill
                                            }
                                        },
                                    )
                                })),
                        ),
                )
                .child(
                    text(box_shape.description())
                        .text_size(px(11.5))
                        .text_color(move || theme.get().palette().muted),
                ),
        );
    }

    // Schedule roadmap connector style selector (4 options; Option 1 Medallion Rail is default)
    let mut roadmap_row = view().w_full().flex_row().flex_wrap().gap(px(10.0));
    for rm_style in ScheduleRoadmapStyle::all() {
        let is_active = move || {
            store
                .settings
                .with(|s| s.schedule_roadmap_style == rm_style)
        };
        let is_default = rm_style == ScheduleRoadmapStyle::MedallionRail;
        let mini_preview = match rm_style {
            ScheduleRoadmapStyle::MedallionRail => view()
                .h(px(28.0))
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .child(
                    view()
                        .w(px(16.0))
                        .h(px(16.0))
                        .rounded(px(radius::PILL))
                        .bg(move || theme.get().palette().green_fill),
                )
                .child(
                    view()
                        .w(px(14.0))
                        .h(px(2.5))
                        .rounded(px(radius::PILL))
                        .bg(move || theme.get().palette().accent),
                )
                .child(
                    view()
                        .w(px(16.0))
                        .h(px(16.0))
                        .rounded(px(radius::PILL))
                        .border(px(2.0))
                        .border_color(move || theme.get().palette().accent)
                        .bg(move || theme.get().palette().panel),
                )
                .into_element(),
            ScheduleRoadmapStyle::MetroSpine => view()
                .h(px(28.0))
                .flex_row()
                .items_center()
                .gap(px(0.0))
                .child(
                    view()
                        .w(px(16.0))
                        .h(px(16.0))
                        .rounded(px(5.0))
                        .bg(move || theme.get().palette().accent),
                )
                .child(
                    view()
                        .w(px(14.0))
                        .h(px(4.0))
                        .bg(move || theme.get().palette().accent.opacity(0.65)),
                )
                .child(
                    view()
                        .w(px(16.0))
                        .h(px(16.0))
                        .rounded(px(5.0))
                        .border(px(2.0))
                        .border_color(move || theme.get().palette().accent)
                        .bg(move || theme.get().palette().tint),
                )
                .into_element(),
            ScheduleRoadmapStyle::ProgressRibbon => view()
                .h(px(28.0))
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    view()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(6.0))
                        .bg(move || theme.get().palette().accent)
                        .child(
                            text("9:00")
                                .text_size(px(9.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(move || theme.get().palette().on),
                        ),
                )
                .child(
                    view()
                        .w(px(24.0))
                        .h(px(6.0))
                        .rounded(px(radius::PILL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .child(
                            view()
                                .w(px(14.0))
                                .h_full()
                                .rounded(px(radius::PILL))
                                .bg(move || theme.get().palette().green_fill),
                        ),
                )
                .into_element(),
            ScheduleRoadmapStyle::Minimal => view()
                .h(px(28.0))
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(
                    view()
                        .w(px(10.0))
                        .h(px(10.0))
                        .rounded(px(radius::PILL))
                        .bg(move || theme.get().palette().accent),
                )
                .child(
                    view()
                        .w(px(20.0))
                        .h(px(1.5))
                        .bg(move || theme.get().palette().muted.opacity(0.55)),
                )
                .child(
                    view()
                        .w(px(10.0))
                        .h(px(10.0))
                        .rounded(px(radius::PILL))
                        .bg(move || theme.get().palette().muted.opacity(0.6)),
                )
                .into_element(),
        };

        roadmap_row = roadmap_row.child(
            button()
                .accessibility_label(format!("Schedule roadmap {}", rm_style.label()))
                .selected(is_active)
                .cursor(Cursor::Pointer)
                .on_press(move || store.set_schedule_roadmap_style(rm_style))
                .flex_1()
                .min_w(px(180.0))
                .p(px(11.0))
                .gap(px(7.0))
                .rounded(px(radius::BLOCK))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_active() { p.accent } else { p.line }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if is_active() { p.tint } else { p.base }
                })
                .hover(move |s| {
                    s.bg(move || {
                        let p = theme.get().palette();
                        if is_active() { p.tint } else { p.well }
                    })
                })
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    text(rm_style.label())
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || {
                                            let p = theme.get().palette();
                                            if is_active() { p.accent } else { p.ink }
                                        }),
                                )
                                .child(is_default.then(|| {
                                    view()
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(radius::PILL))
                                        .bg(move || theme.get().palette().well)
                                        .child(
                                            text("Default")
                                                .text_size(px(10.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || theme.get().palette().muted),
                                        )
                                })),
                        )
                        .child(when(is_active, move || {
                            icon(IconKind::Check, 14.0, move || theme.get().palette().accent)
                        })),
                )
                .child(mini_preview)
                .child(
                    text(rm_style.description())
                        .text_size(px(11.5))
                        .text_color(move || theme.get().palette().muted),
                ),
        );
    }

    let tickmark_section = view()
        .w_full()
        .pt(px(16.0))
        .pb(px(20.0))
        .border_b_1()
        .border_color(move || theme.get().palette().line)
        .gap(px(12.0))
        .child(
            text("Tickmark style")
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(tick_row)
        .child(
            view()
                .w_full()
                .pt(px(4.0))
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    text("Tickmark size")
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(tick_size_row),
        )
        .child(
            text("Habit box style")
                .pt(px(4.0))
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(habit_box_row)
        .child(
            text("Habit box shape")
                .pt(px(4.0))
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(habit_shape_row)
        .child(
            text("Schedule roadmap")
                .pt(px(4.0))
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(roadmap_row)
        .child(
            text("Task circles & sidebar folders")
                .pt(px(8.0))
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(pref_row(
            theme,
            "Incomplete task circles",
            false,
            toggle_group()
                .variant(ToggleVariant::Outline)
                .size(Size::Sm)
                .value(move || {
                    Some(vec![SharedString::from(
                        if store.settings.with(|s| s.task_circle_solid_open) {
                            "solid"
                        } else {
                            "tinted"
                        },
                    )])
                })
                .on_change(move |vals: &Vec<SharedString>| {
                    if let Some(first) = vals.first() {
                        store.set_task_circle_solid_open(first.as_ref() == "solid");
                    }
                })
                .accessibility_label("Incomplete task circle style")
                .child(toggle_group_item().value("tinted").child("Tinted fill"))
                .child(toggle_group_item().value("solid").child("Solid fill")),
        ))
        .child(pref_row(
            theme,
            "Completed task circles",
            false,
            toggle_group()
                .variant(ToggleVariant::Outline)
                .size(Size::Sm)
                .value(move || {
                    Some(vec![SharedString::from(
                        if store.settings.with(|s| s.task_circle_solid_done) {
                            "solid"
                        } else {
                            "tinted"
                        },
                    )])
                })
                .on_change(move |vals: &Vec<SharedString>| {
                    if let Some(first) = vals.first() {
                        store.set_task_circle_solid_done(first.as_ref() == "solid");
                    }
                })
                .accessibility_label("Completed task circle style")
                .child(toggle_group_item().value("tinted").child("Tinted + tick"))
                .child(toggle_group_item().value("solid").child("Solid + tick")),
        ))
        .child(pref_row(
            theme,
            "Sidebar project folders",
            true,
            toggle_group()
                .variant(ToggleVariant::Outline)
                .size(Size::Sm)
                .value(move || {
                    Some(vec![SharedString::from(
                        store.settings.with(|s| s.project_folder_style.as_value()),
                    )])
                })
                .on_change(move |vals: &Vec<SharedString>| {
                    if let Some(first) = vals.first() {
                        store.set_project_folder_style(ProjectFolderStyle::from_value(
                            first.as_ref(),
                        ));
                    }
                })
                .accessibility_label("Sidebar project folder style")
                .child(
                    toggle_group_item()
                        .value("sculpted-rail")
                        .child("Sculpted Rail"),
                )
                .child(
                    toggle_group_item()
                        .value("folder-cards")
                        .child("Folder Cards"),
                ),
        ));

    // 2b. Day Vessels V2 (Weekly Auto-Rotation + 8-Bottle GPU Gallery + nsh-ui Controls)
    let mut vessel_gallery = view().w_full().gap(px(8.0));
    for (row_idx, chunk) in DayVesselStyle::ALL.chunks(4).enumerate() {
        let mut row = view().w_full().flex_row().gap(px(8.0));
        for (col_idx, &bottle) in chunk.iter().enumerate() {
            let color_idx = row_idx * 4 + col_idx;
            let is_pinned = move || {
                store
                    .settings
                    .with(|s| s.day_vessel_pref == DayVesselPreference::Style(bottle))
            };
            let is_weekly_active = move || {
                store.settings.with(|s| s.day_vessel_pref) == DayVesselPreference::AutoWeekly && {
                    let week_start = sunday_of_iso(&store.today.get());
                    DayVesselStyle::for_week_monday(&week_start) == bottle
                }
            };
            let thumb = canvas(move || {
                let dark = theme.get().is_dark();
                let sample = [DayVesselData {
                    weekday: "",
                    fraction: 0.72,
                    is_today: true,
                    is_past: false,
                }];
                paint_day_vessels(
                    bottle,
                    dark,
                    DayVesselColorMode::ByDay,
                    &sample,
                    0.0,
                    false,
                    68.0,
                    92.0,
                    true,
                    color_idx,
                )
            })
            .w(px(68.0))
            .h(px(92.0))
            .flex_shrink(0.0);

            row = row.child(
                button()
                    .accessibility_label(format!("Day vessel {}", bottle.label()))
                    .selected(move || is_pinned() || is_weekly_active())
                    .cursor(Cursor::Pointer)
                    .on_press(move || {
                        store.set_day_vessel_pref(DayVesselPreference::Style(bottle));
                    })
                    .flex_1()
                    .min_w(px(0.0))
                    .p(px(10.0))
                    .items_center()
                    .gap(px(6.0))
                    .rounded(px(radius::BLOCK))
                    .border_1()
                    .border_color(move || {
                        let p = theme.get().palette();
                        if is_pinned() {
                            p.accent
                        } else if is_weekly_active() {
                            p.accent.opacity(0.55)
                        } else {
                            p.line
                        }
                    })
                    .bg(move || {
                        let p = theme.get().palette();
                        if is_pinned() {
                            p.tint
                        } else if is_weekly_active() {
                            p.well
                        } else {
                            p.base
                        }
                    })
                    .hover(move |s| s.bg(move || theme.get().palette().well))
                    .focus_visible(move |s| {
                        s.outline(px(2.0))
                            .outline_color(move || theme.get().palette().accent)
                    })
                    .child(thumb)
                    .child(
                        text(bottle.label())
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .text_color(move || {
                                let p = theme.get().palette();
                                if is_pinned() { p.accent } else { p.ink }
                            }),
                    )
                    .child(when(is_weekly_active, move || {
                        badge().variant(BadgeVariant::Secondary).child("This week")
                    })),
            );
        }
        vessel_gallery = vessel_gallery.child(row);
    }

    let day_vessels_section = view()
        .w_full()
        .pt(px(16.0))
        .pb(px(20.0))
        .border_b_1()
        .border_color(move || theme.get().palette().line)
        .gap(px(12.0))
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
                        .gap(px(4.0))
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    text("Day vessels (Today week strip)")
                                        .text_size(px(15.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(dynamic(move || {
                                    if store.settings.with(|s| s.day_vessel_pref)
                                        == DayVesselPreference::AutoWeekly
                                    {
                                        let week_start = sunday_of_iso(&store.today.get());
                                        let active = DayVesselStyle::for_week_monday(&week_start);
                                        badge()
                                            .variant(BadgeVariant::Secondary)
                                            .child(format!("Weekly rotation | {}", active.label()))
                                            .into_element()
                                    } else {
                                        view().into_element()
                                    }
                                })),
                        )
                        .child(
                            text("Cycles through all 8 vessels weekly by default, or pin your favorite below.")
                                .text_size(px(12.0))
                                .text_color(move || theme.get().palette().muted),
                        ),
                )
                .child(
                    toggle_group()
                        .variant(ToggleVariant::Outline)
                        .size(Size::Sm)
                        .value(move || {
                            let mode = match store.settings.with(|s| s.day_vessel_pref) {
                                DayVesselPreference::AutoWeekly => "auto",
                                DayVesselPreference::Style(_) => "pinned",
                                DayVesselPreference::ClassicCards => "classic",
                            };
                            Some(vec![SharedString::from(mode)])
                        })
                        .on_change(move |vals: &Vec<SharedString>| {
                            if let Some(first) = vals.first() {
                                match first.as_ref() {
                                    "auto" => store
                                        .set_day_vessel_pref(DayVesselPreference::AutoWeekly),
                                    "classic" => store
                                        .set_day_vessel_pref(DayVesselPreference::ClassicCards),
                                    "pinned" => {
                                        let week_start = sunday_of_iso(&store.today.get_untracked());
                                        let cur = store
                                            .settings
                                            .with_untracked(|s| {
                                                s.day_vessel_pref.resolve(&week_start)
                                            })
                                            .unwrap_or(DayVesselStyle::Crystal);
                                        store.set_day_vessel_pref(DayVesselPreference::Style(cur));
                                    }
                                    _ => {}
                                }
                            }
                        })
                        .accessibility_label("Day vessel display mode")
                        .child(toggle_group_item().value("auto").child("Auto weekly"))
                        .child(toggle_group_item().value("pinned").child("Pinned"))
                        .child(toggle_group_item().value("classic").child("Classic")),
                ),
        )
        .child(vessel_gallery)
        .child(pref_row(
            theme,
            "Vessel liquid palette",
            false,
            toggle_group()
                .variant(ToggleVariant::Outline)
                .size(Size::Sm)
                .value(move || {
                    Some(vec![SharedString::from(
                        match store.settings.with(|s| s.day_vessel_color_mode) {
                            DayVesselColorMode::ByDay => "by-day",
                            DayVesselColorMode::ByStatus => "by-status",
                        },
                    )])
                })
                .on_change(move |vals: &Vec<SharedString>| {
                    if let Some(first) = vals.first() {
                        let next = if first.as_ref() == "by-status" {
                            DayVesselColorMode::ByStatus
                        } else {
                            DayVesselColorMode::ByDay
                        };
                        store.set_day_vessel_color_mode(next);
                    }
                })
                .accessibility_label("Day vessel liquid palette")
                .child(toggle_group_item().value("by-day").child("By day"))
                .child(toggle_group_item().value("by-status").child("By status")),
        ))
        .child(pref_row(
            theme,
            "Vessel progress readout",
            false,
            toggle_group()
                .variant(ToggleVariant::Outline)
                .size(Size::Sm)
                .value(move || {
                    Some(vec![SharedString::from(
                        match store.settings.with(|s| s.day_vessel_units) {
                            DayVesselUnits::Count => "count",
                            DayVesselUnits::Percent => "percent",
                        },
                    )])
                })
                .on_change(move |vals: &Vec<SharedString>| {
                    if let Some(first) = vals.first() {
                        let next = if first.as_ref() == "percent" {
                            DayVesselUnits::Percent
                        } else {
                            DayVesselUnits::Count
                        };
                        store.set_day_vessel_units(next);
                    }
                })
                .accessibility_label("Day vessel progress readout")
                .child(toggle_group_item().value("count").child("Count (3/4)"))
                .child(toggle_group_item().value("percent").child("Percent (75%)")),
        ))
        .child(pref_row(
            theme,
            "Animated liquid waves",
            true,
            switch()
                .checked(move || store.settings.with(|s| s.day_vessel_animated))
                .on_change(move |checked: &bool| store.set_day_vessel_animated(*checked))
                .size(Size::Sm)
                .accessibility_label("Animated liquid waves"),
        ));

    // 3. App Icon Picker (all 24 icons grouped cleanly, Ecclesia Editions first)
    let icon_groups = [
        AppIconGroup::EcclesiaEditions,
        AppIconGroup::BackgroundEditions,
        AppIconGroup::Chronometer,
        AppIconGroup::Hourglass,
        AppIconGroup::ClassicGloss,
    ];
    let mut icon_picker_col = view()
        .w_full()
        .pt(px(16.0))
        .pb(px(20.0))
        .border_b_1()
        .border_color(move || theme.get().palette().line)
        .gap(px(14.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("App icon")
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(move || store.settings.with(|s| s.app_icon.label()))
                        .text_size(px(12.5))
                        .text_color(move || theme.get().palette().muted),
                ),
        )
        .child(when(
            move || {
                store
                    .settings
                    .with(|s| s.app_icon == AppIconId::WorldClockNumbered)
            },
            move || {
                let mut wc_date_style_row = view().w_full().flex_row().gap(px(9.0));
                for date_style in WorldClockDateStyle::all() {
                    let is_sel = move || {
                        store
                            .settings
                            .with(|s| s.world_clock_date_style == date_style)
                    };
                    let is_def = date_style == WorldClockDateStyle::CrimsonIvory;
                    wc_date_style_row = wc_date_style_row.child(
                        button()
                            .accessibility_label(format!(
                                "World Clock date style {}",
                                date_style.label()
                            ))
                            .selected(is_sel)
                            .cursor(Cursor::Pointer)
                            .on_press(move || store.set_world_clock_date_style(date_style))
                            .flex_1()
                            .min_w(px(0.0))
                            .p(px(11.0))
                            .gap(px(8.0))
                            .rounded(px(radius::BLOCK))
                            .bg(move || {
                                let p = theme.get().palette();
                                if is_sel() { p.tint } else { p.panel }
                            })
                            .border_1()
                            .border_color(move || {
                                let p = theme.get().palette();
                                if is_sel() { p.accent } else { p.line }
                            })
                            .hover(move |s| s.bg(move || theme.get().palette().well))
                            .focus_visible(move |s| {
                                s.outline(px(2.0))
                                    .outline_color(move || theme.get().palette().accent)
                            })
                            .child(
                                view()
                                    .w_full()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                text(date_style.label())
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(move || {
                                                        let p = theme.get().palette();
                                                        if is_sel() { p.accent } else { p.ink }
                                                    }),
                                            )
                                            .child(when(
                                                move || is_def,
                                                move || {
                                                    view()
                                                        .px(px(5.5))
                                                        .py(px(1.5))
                                                        .rounded(px(5.0))
                                                        .bg(move || theme.get().palette().well)
                                                        .child(
                                                            text("Default")
                                                                .text_size(px(10.0))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(move || {
                                                                    theme.get().palette().accent
                                                                }),
                                                        )
                                                },
                                            )),
                                    )
                                    .child(when(is_sel, move || {
                                        icon(IconKind::Check, 14.0, move || {
                                            theme.get().palette().accent
                                        })
                                    })),
                            )
                            .child(
                                view()
                                    .w_full()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(dynamic(move || {
                                        let (month, day) = store.today_month_day();
                                        image(
                                            AppIconId::WorldClockNumbered
                                                .tile_data_uri_for_date(month, day, date_style)
                                                .into_owned(),
                                        )
                                        .w(px(46.0))
                                        .h(px(46.0))
                                        .flex_shrink(0.0)
                                        .rounded(px(10.0))
                                        .object_fit(ResizeMode::Contain)
                                    }))
                                    .child(
                                        text(date_style.description())
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .text_size(px(11.5))
                                            .text_color(move || theme.get().palette().muted),
                                    ),
                            ),
                    );
                }

                view()
                    .w_full()
                    .p(px(12.0))
                    .gap(px(10.0))
                    .rounded(px(radius::BLOCK))
                    .bg(move || theme.get().palette().well)
                    .border_1()
                    .border_color(move || theme.get().palette().line)
                    .child(
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                text("World Clock date display")
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme.get().palette().ink),
                            )
                            .child(
                                text(move || {
                                    store.settings.with(|s| s.world_clock_date_style.label())
                                })
                                .text_size(px(12.0))
                                .text_color(move || theme.get().palette().muted),
                            ),
                    )
                    .child(wc_date_style_row)
            },
        ));

    let all_icons = AppIconId::all();
    for group in icon_groups {
        let group_icons: Vec<AppIconId> = all_icons
            .iter()
            .copied()
            .filter(|id| id.group() == group)
            .collect();
        if group_icons.is_empty() {
            continue;
        }

        let mut group_grid = view().w_full().gap(px(8.0));
        for chunk in group_icons.chunks(3) {
            let mut row = view().w_full().flex_row().gap(px(8.0));
            for &icon_id in chunk {
                let is_sel = move || store.settings.with(|s| s.app_icon == icon_id);
                let is_def = icon_id.is_default();
                row = row.child(
                    button()
                        .accessibility_label(format!("App icon {}", icon_id.label()))
                        .selected(is_sel)
                        .cursor(Cursor::Pointer)
                        .on_press(move || store.set_app_icon(icon_id))
                        .flex_1()
                        .min_w(px(0.0))
                        .p(px(10.0))
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .rounded(px(radius::BLOCK))
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.tint } else { p.panel }
                        })
                        .border_1()
                        .border_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.accent } else { p.line }
                        })
                        .hover(move |s| s.bg(move || theme.get().palette().well))
                        .focus_visible(move |s| {
                            s.outline(px(2.0))
                                .outline_color(move || theme.get().palette().accent)
                        })
                        .child(if icon_id.is_dynamic_date_icon() {
                            dynamic(move || {
                                let (month, day) = store.today_month_day();
                                let date_style = store.settings.with(|s| s.world_clock_date_style);
                                image(
                                    icon_id
                                        .tile_data_uri_for_date(month, day, date_style)
                                        .into_owned(),
                                )
                                .w(px(40.0))
                                .h(px(40.0))
                                .flex_shrink(0.0)
                                .rounded(px(9.0))
                                .object_fit(ResizeMode::Contain)
                            })
                            .into_element()
                        } else {
                            image(icon_id.tile_data_uri())
                                .w(px(40.0))
                                .h(px(40.0))
                                .flex_shrink(0.0)
                                .rounded(px(9.0))
                                .object_fit(ResizeMode::Contain)
                                .into_element()
                        })
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .gap(px(2.0))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            text(icon_id.label())
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .truncate()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || theme.get().palette().ink),
                                        )
                                        .child(when(
                                            move || is_def,
                                            move || {
                                                view()
                                                    .px(px(6.0))
                                                    .py(px(1.5))
                                                    .rounded(px(6.0))
                                                    .bg(move || theme.get().palette().well)
                                                    .child(
                                                        text("Default")
                                                            .text_size(px(10.5))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(move || {
                                                                theme.get().palette().accent
                                                            }),
                                                    )
                                            },
                                        )),
                                )
                                .child(
                                    text(icon_id.subtitle())
                                        .text_size(px(11.0))
                                        .truncate()
                                        .text_color(move || theme.get().palette().muted),
                                ),
                        )
                        .child(when(is_sel, move || {
                            icon(IconKind::Check, 15.0, move || theme.get().palette().accent)
                        })),
                );
            }
            for _ in chunk.len()..3 {
                row = row.child(view().flex_1());
            }
            group_grid = group_grid.child(row);
        }

        icon_picker_col = icon_picker_col.child(
            view()
                .w_full()
                .gap(px(8.0))
                .child(
                    text(group.label())
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().muted),
                )
                .child(group_grid),
        );
    }

    icon_picker_col = icon_picker_col.child(dynamic(move || {
        let Some(status) = store.app_icon_status.get() else {
            return view().into_element();
        };
        view()
            .w_full()
            .px(px(12.0))
            .py(px(9.0))
            .rounded(px(radius::CONTROL))
            .bg(move || theme.get().palette().well)
            .child(
                text(status)
                    .text_size(px(12.5))
                    .text_color(move || theme.get().palette().text),
            )
            .into_element()
    }));

    // Categorized Focus & Home scenes gallery + automatic slideshow loop settings
    let scene_tab = signal(store.active_scene.get_untracked().category());

    let loop_secs_text = signal(
        store
            .settings
            .with_untracked(|s| s.scene_loop_secs.to_string()),
    );
    let mut loop_interval_row = view().flex_row().flex_wrap().items_center().gap(px(6.0));
    for &secs in SCENE_LOOP_INTERVALS {
        let is_sel = move || store.settings.with(|s| s.scene_loop_secs == secs);
        let chip_label = format_loop_interval(secs);
        loop_interval_row = loop_interval_row.child(
            button()
                .accessibility_label(format!("Scene loop interval {chip_label}"))
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    store.set_scene_loop_secs(secs);
                    loop_secs_text.set(secs.to_string());
                })
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(radius::CHIP))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.accent } else { p.line }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.tint } else { p.panel }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .child(
                    text(chip_label)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.accent } else { p.text }
                        }),
                ),
        );
    }
    loop_interval_row = loop_interval_row.child(inline_unit_input(
        theme,
        "Custom scene loop seconds",
        "s",
        42.0,
        loop_secs_text,
        move || {
            let cur = store.settings.with(|s| s.scene_loop_secs);
            !SCENE_LOOP_INTERVALS.contains(&cur)
        },
        move |raw| {
            loop_secs_text.set(raw.to_owned());
            if let Ok(v) = raw.trim().parse::<u16>()
                && v <= 3_600
            {
                store.set_scene_loop_secs(v);
            }
        },
        move |raw| {
            if let Ok(v) = raw.trim().parse::<u16>() {
                let clamped = v.min(3_600);
                store.set_scene_loop_secs(clamped);
                loop_secs_text.set(clamped.to_string());
            } else {
                let cur = store.settings.with_untracked(|s| s.scene_loop_secs);
                loop_secs_text.set(cur.to_string());
            }
        },
    ));

    let mut loop_scope_row = view().flex_row().flex_wrap().items_center().gap(px(6.0));
    for scope in SceneLoopScope::all() {
        let is_sel = move || store.settings.with(|s| s.scene_loop_scope == scope);
        loop_scope_row = loop_scope_row.child(
            button()
                .accessibility_label(format!("Scene loop category {}", scope.label()))
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || store.set_scene_loop_scope(scope))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(radius::CHIP))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.accent } else { p.line }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.tint } else { p.panel }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .child(
                    text(scope.label())
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.accent } else { p.text }
                        }),
                ),
        );
    }

    let mut category_tabs = view().flex_row().flex_wrap().items_center().gap(px(8.0));
    for cat in SceneCategory::all() {
        let is_sel = move || scene_tab.get() == cat;
        let count = FocusSceneId::for_category(cat).len();
        category_tabs = category_tabs.child(
            button()
                .accessibility_label(format!("Scene category {}", cat.label()))
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || scene_tab.set(cat))
                .px(px(12.0))
                .py(px(6.0))
                .rounded(px(radius::CHIP))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.accent } else { p.line }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.tint } else { p.panel }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .child(
                    text(format!("{} ({count})", cat.label()))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.accent } else { p.text }
                        }),
                ),
        );
    }

    let scenes_gallery = dynamic(move || {
        let cat = scene_tab.get();
        let list = FocusSceneId::for_category(cat);
        let mut grid = view().w_full().gap(px(10.0)).child(
            text(cat.subtitle())
                .text_size(px(12.0))
                .text_color(move || theme.get().palette().muted),
        );
        for chunk in list.chunks(3) {
            let mut row = view().w_full().flex_row().gap(px(10.0));
            for &scene_id in chunk {
                let is_sel = move || store.active_scene.get() == scene_id;
                let is_def = scene_id == FocusSceneId::MountainValley;
                let credit = scene_id.credit();
                row = row.child(
                    button()
                        .accessibility_label(format!("Focus scene {}", scene_id.label()))
                        .selected(is_sel)
                        .cursor(Cursor::Pointer)
                        .on_press(move || store.set_focus_scene(scene_id))
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .rounded(px(radius::BLOCK))
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.tint } else { p.panel }
                        })
                        .border_1()
                        .border_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.accent } else { p.line }
                        })
                        .hover(move |s| s.border_color(move || theme.get().palette().muted))
                        .focus_visible(move |s| {
                            s.outline(px(2.0))
                                .outline_color(move || theme.get().palette().accent)
                        })
                        .child(
                            view()
                                .w_full()
                                .h(px(96.0))
                                .relative()
                                .overflow_hidden()
                                .child(
                                    image(scene_id.data_uri())
                                        .w_full()
                                        .h_full()
                                        .object_fit(ResizeMode::Cover),
                                )
                                .child(when(is_sel, move || {
                                    view()
                                        .absolute()
                                        .top(px(6.0))
                                        .right(px(6.0))
                                        .w(px(22.0))
                                        .h(px(22.0))
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(radius::PILL))
                                        .bg(move || theme.get().palette().accent)
                                        .child(icon(IconKind::Check, 13.0, move || {
                                            theme.get().palette().on
                                        }))
                                })),
                        )
                        .child(
                            view()
                                .w_full()
                                .px(px(10.0))
                                .py(px(8.0))
                                .gap(px(2.0))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            text(scene_id.label())
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .truncate()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || theme.get().palette().ink),
                                        )
                                        .child(when(
                                            move || is_def,
                                            move || {
                                                view()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(5.0))
                                                    .bg(move || theme.get().palette().well)
                                                    .child(
                                                        text("Default")
                                                            .text_size(px(10.0))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(move || {
                                                                theme.get().palette().accent
                                                            }),
                                                    )
                                            },
                                        )),
                                )
                                .child(if let Some(cr) = credit {
                                    text(cr)
                                        .truncate()
                                        .text_size(px(10.5))
                                        .text_color(move || theme.get().palette().muted)
                                        .into_element()
                                } else {
                                    text("Original illustration")
                                        .truncate()
                                        .text_size(px(10.5))
                                        .text_color(move || theme.get().palette().muted)
                                        .into_element()
                                }),
                        ),
                );
            }
            for _ in chunk.len()..3 {
                row = row.child(view().flex_1());
            }
            grid = grid.child(row);
        }
        grid
    });

    let scenes_section = view()
        .w_full()
        .pt(px(20.0))
        .pb(px(16.0))
        .border_b_1()
        .border_color(move || theme.get().palette().line)
        .gap(px(12.0))
        .child(
            view()
                .gap(px(3.0))
                .child(
                    text("Home & focus scenes")
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text("Choose from 23 illustrated and photography scenes across categories, or loop them automatically on Today.")
                        .text_size(px(12.5))
                        .text_color(move || theme.get().palette().muted),
                ),
        )
        .child(
            view()
                .w_full()
                .p(px(12.0))
                .rounded(px(radius::BLOCK))
                .bg(move || theme.get().palette().well)
                .gap(px(10.0))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            text("Auto-swap loop on Today")
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(loop_interval_row),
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
                            text("Loop category")
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().muted),
                        )
                        .child(loop_scope_row),
                ),
        )
        .child(category_tabs)
        .child(scenes_gallery);

    let focus_min_text = signal(
        store
            .settings
            .with_untracked(|s| s.focus_minutes.to_string()),
    );
    let mut focus_min_row = view().flex_row().flex_wrap().items_center().gap(px(6.0));
    for &mins in &[15_u16, 25, 50] {
        let is_sel = move || store.settings.with(|s| s.focus_minutes == mins);
        focus_min_row = focus_min_row.child(
            button()
                .accessibility_label(format!("Default focus duration {mins}m"))
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    store.set_focus_minutes(mins);
                    focus_min_text.set(mins.to_string());
                })
                .px(px(9.0))
                .py(px(5.0))
                .rounded(px(radius::CHIP))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.accent } else { p.line }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.tint } else { p.panel }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .child(
                    text(format!("{mins}m"))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.accent } else { p.text }
                        }),
                ),
        );
    }
    focus_min_row = focus_min_row.child(inline_unit_input(
        theme,
        "Custom default focus minutes",
        "min",
        38.0,
        focus_min_text,
        move || !matches!(store.settings.with(|s| s.focus_minutes), 15 | 25 | 50),
        move |raw| {
            focus_min_text.set(raw.to_owned());
            if let Ok(v) = raw.trim().parse::<u16>()
                && (1..=240).contains(&v)
            {
                store.set_focus_minutes(v);
            }
        },
        move |raw| {
            if let Ok(v) = raw.trim().parse::<u16>() {
                let clamped = v.clamp(1, 240);
                store.set_focus_minutes(clamped);
                focus_min_text.set(clamped.to_string());
            } else {
                let cur = store.settings.with_untracked(|s| s.focus_minutes);
                focus_min_text.set(cur.to_string());
            }
        },
    ));

    let weekly_goal_text = signal(
        store
            .settings
            .with_untracked(|s| s.weekly_goal_hours.to_string()),
    );
    let mut weekly_goal_row = view().flex_row().flex_wrap().items_center().gap(px(6.0));
    for &hrs in &[20_u16, 30, 40] {
        let is_sel = move || store.settings.with(|s| s.weekly_goal_hours == hrs);
        weekly_goal_row = weekly_goal_row.child(
            button()
                .accessibility_label(format!("Weekly time goal {hrs}h"))
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    store.set_weekly_goal_hours(hrs);
                    weekly_goal_text.set(hrs.to_string());
                })
                .px(px(9.0))
                .py(px(5.0))
                .rounded(px(radius::CHIP))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.accent } else { p.line }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.tint } else { p.panel }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .child(
                    text(format!("{hrs}h"))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.accent } else { p.text }
                        }),
                ),
        );
    }
    weekly_goal_row = weekly_goal_row.child(inline_unit_input(
        theme,
        "Custom weekly goal hours",
        "hr",
        38.0,
        weekly_goal_text,
        move || !matches!(store.settings.with(|s| s.weekly_goal_hours), 20 | 30 | 40),
        move |raw| {
            weekly_goal_text.set(raw.to_owned());
            if let Ok(v) = raw.trim().parse::<u16>()
                && (1..=168).contains(&v)
            {
                store.set_weekly_goal_hours(v);
            }
        },
        move |raw| {
            if let Ok(v) = raw.trim().parse::<u16>() {
                let clamped = v.clamp(1, 168);
                store.set_weekly_goal_hours(clamped);
                weekly_goal_text.set(clamped.to_string());
            } else {
                let cur = store.settings.with_untracked(|s| s.weekly_goal_hours);
                weekly_goal_text.set(cur.to_string());
            }
        },
    ));

    // 4. Preference rows
    let prefs_section = view()
        .w_full()
        .child(pref_row(
            theme,
            "Clock format",
            false,
            segmented_control(
                theme,
                vec![(false, "12 hour"), (true, "24 hour")],
                move || store.settings.with(|s| s.h24),
                move |h24| store.set_h24(h24),
            ),
        ))
        .child(pref_row(
            theme,
            "Alert sound",
            false,
            subtle_button(
                theme,
                None,
                move || {
                    if store.settings.with(|s| s.sound_enabled) {
                        "On"
                    } else {
                        "Off"
                    }
                },
                true,
                move || store.toggle_sound(),
            ),
        ))
        .child(pref_row(
            theme,
            "Default focus duration",
            false,
            focus_min_row,
        ))
        .child(pref_row(theme, "Weekly time goal", true, weekly_goal_row));

    // 4b. Focus dial & counter precision controls
    let mut trail_cards = view().w_full().flex_row().gap(px(8.0));
    for style in DialTrailStyle::all() {
        let is_sel = move || store.settings.with(|s| s.dial_trail_style == style);
        let is_def = style == DialTrailStyle::SolidTrail;
        trail_cards = trail_cards.child(
            button()
                .accessibility_label(format!("Dial trail {}", style.label()))
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || store.set_dial_trail_style(style))
                .flex_1()
                .min_w(px(0.0))
                .p(px(11.0))
                .gap(px(5.0))
                .rounded(px(radius::BLOCK))
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.tint } else { p.panel }
                })
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.accent } else { p.line }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    text(style.label())
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || {
                                            let p = theme.get().palette();
                                            if is_sel() { p.accent } else { p.ink }
                                        }),
                                )
                                .child(when(
                                    move || is_def,
                                    move || {
                                        view()
                                            .px(px(5.5))
                                            .py(px(1.5))
                                            .rounded(px(5.0))
                                            .bg(move || theme.get().palette().well)
                                            .child(
                                                text("Default")
                                                    .text_size(px(10.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(move || {
                                                        theme.get().palette().accent
                                                    }),
                                            )
                                    },
                                )),
                        )
                        .child(when(is_sel, move || {
                            icon(IconKind::Check, 14.0, move || theme.get().palette().accent)
                        })),
                )
                .child(
                    text(style.description())
                        .text_size(px(11.5))
                        .text_color(move || theme.get().palette().muted),
                ),
        );
    }

    let micro_digits_text = signal(
        store
            .settings
            .with_untracked(|s| s.microsecond_digits.to_string()),
    );
    let mut micro_pills = view().flex_row().flex_wrap().items_center().gap(px(5.0));
    for digits in 0_u8..=6_u8 {
        let is_sel = move || store.settings.with(|s| s.microsecond_digits == digits);
        let chip_label = if digits == 0 {
            "0 (Off)".to_owned()
        } else {
            digits.to_string()
        };
        micro_pills = micro_pills.child(
            button()
                .accessibility_label(format!("Microsecond digits {digits}"))
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    store.set_microsecond_digits(digits);
                    micro_digits_text.set(digits.to_string());
                })
                .min_w(px(34.0))
                .px(px(10.0))
                .py(px(5.0))
                .items_center()
                .justify_center()
                .rounded(px(radius::CHIP))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.accent } else { p.line }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.tint } else { p.panel }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(
                    text(chip_label)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.accent } else { p.text }
                        }),
                ),
        );
    }
    micro_pills = micro_pills.child(inline_unit_input(
        theme,
        "Custom microsecond digits",
        "digits",
        24.0,
        micro_digits_text,
        || false,
        move |raw| {
            micro_digits_text.set(raw.to_owned());
            if let Ok(v) = raw.trim().parse::<u8>()
                && v <= 6
            {
                store.set_microsecond_digits(v);
            }
        },
        move |raw| {
            if let Ok(v) = raw.trim().parse::<u8>() {
                let clamped = v.min(6);
                store.set_microsecond_digits(clamped);
                micro_digits_text.set(clamped.to_string());
            } else {
                let cur = store.settings.with_untracked(|s| s.microsecond_digits);
                micro_digits_text.set(cur.to_string());
            }
        },
    ));
    micro_pills = micro_pills.child(
        view()
            .ml(px(6.0))
            .px(px(9.0))
            .py(px(4.5))
            .rounded(px(6.0))
            .bg(move || theme.get().palette().well)
            .border_1()
            .border_color(move || theme.get().palette().line)
            .child(
                text(move || {
                    let d = store.settings.with(|s| s.microsecond_digits);
                    format!("25:00{}", format_micros_suffix(1_500_000_000, d))
                })
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .tabular_nums()
                .text_color(move || theme.get().palette().ink),
            ),
    );

    let dial_section = view()
        .w_full()
        .pt(px(20.0))
        .pb(px(12.0))
        .border_t_1()
        .border_b_1()
        .border_color(move || theme.get().palette().line)
        .gap(px(6.0))
        .child(
            text("Focus dial & counters")
                .mb(px(4.0))
                .text_size(px(18.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(pref_row(
            theme,
            "Clock dial style",
            false,
            segmented_control(
                theme,
                FocusDialVariant::all()
                    .into_iter()
                    .map(|variant| (variant, variant.label()))
                    .collect(),
                move || store.settings.with(|s| s.dial_variant),
                move |variant| store.set_dial_variant(variant),
            ),
        ))
        .child(
            view()
                .w_full()
                .py(px(10.0))
                .border_b_1()
                .border_color(move || theme.get().palette().line)
                .gap(px(10.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text("Dial progress trail")
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(move || store.settings.with(|s| s.dial_trail_style.label()))
                                .text_size(px(12.5))
                                .text_color(move || theme.get().palette().muted),
                        ),
                )
                .child(trail_cards),
        )
        .child(pref_row(
            theme,
            "Hour & minute hands",
            false,
            segmented_control(
                theme,
                vec![(false, "Hidden"), (true, "Shown")],
                move || store.settings.with(|s| s.show_dial_hands),
                move |show| {
                    if show != store.settings.with_untracked(|s| s.show_dial_hands) {
                        store.toggle_dial_hands();
                    }
                },
            ),
        ))
        .child(pref_row(theme, "Microsecond digits", true, micro_pills));

    // 5. Local workspace section
    let workspace_section = view()
        .w_full()
        .pt(px(20.0))
        .gap(px(14.0))
        .child(
            text("Local workspace")
                .text_size(px(18.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(
            text("Changes are encrypted and stored locally on this device. Save a passphrase-protected copy anytime, or open a saved file to restore your workspace.")
                .text_size(px(13.0))
                .text_color(move || theme.get().palette().muted),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(10.0))
                .child(primary_button(
                    theme,
                    Some(IconKind::LockKeyhole),
                    "Save encrypted copy",
                    move || store.open_dialog(DialogKind::ExportEncrypted),
                ))
                .child(subtle_button(
                    theme,
                    Some(IconKind::FolderOpen),
                    "Open copy",
                    false,
                    move || store.open_dialog(DialogKind::ImportEncrypted),
                ))
                .child(subtle_button(
                    theme,
                    None,
                    "Clear sample data",
                    false,
                    move || {
                        store.open_dialog(DialogKind::Confirm {
                            title: "Replace this workspace?".to_owned(),
                            message: "All preinstalled and current tasks, reminders, habits, timers, and logs will be cleared."
                                .to_owned(),
                            ok_label: "Continue".to_owned(),
                            action: ConfirmAction::ClearSampleData,
                        });
                    },
                ))
                .child(subtle_button(
                    theme,
                    None,
                    "Restore demo",
                    false,
                    move || {
                        store.open_dialog(DialogKind::Confirm {
                            title: "Replace this workspace?".to_owned(),
                            message: "Current tasks, timers, and logs will be replaced with demo data."
                                .to_owned(),
                            ok_label: "Continue".to_owned(),
                            action: ConfirmAction::RestoreDemoData,
                        });
                    },
                )),
        )
        .child(
            view()
                .w_full()
                .gap(px(8.0))
                .child(
                    text("Clear individual sections")
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().muted),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(subtle_button(
                            theme,
                            Some(IconKind::Trash2),
                            "Clear tasks",
                            true,
                            move || {
                                store.open_dialog(DialogKind::Confirm {
                                    title: "Clear all tasks?".to_owned(),
                                    message: "All tasks will be removed. You can undo right after."
                                        .to_owned(),
                                    ok_label: "Clear tasks".to_owned(),
                                    action: ConfirmAction::ClearTasks,
                                });
                            },
                        ))
                        .child(subtle_button(
                            theme,
                            Some(IconKind::Trash2),
                            "Clear reminders",
                            true,
                            move || {
                                store.open_dialog(DialogKind::Confirm {
                                    title: "Clear all reminders?".to_owned(),
                                    message: "All reminders will be removed. You can undo right after."
                                        .to_owned(),
                                    ok_label: "Clear reminders".to_owned(),
                                    action: ConfirmAction::ClearReminders,
                                });
                            },
                        ))
                        .child(subtle_button(
                            theme,
                            Some(IconKind::Trash2),
                            "Clear habits",
                            true,
                            move || {
                                store.open_dialog(DialogKind::Confirm {
                                    title: "Clear all habits?".to_owned(),
                                    message: "All habits and streaks will be removed. You can undo right after."
                                        .to_owned(),
                                    ok_label: "Clear habits".to_owned(),
                                    action: ConfirmAction::ClearHabits,
                                });
                            },
                        ))
                        .child(subtle_button(
                            theme,
                            Some(IconKind::Trash2),
                            "Clear time logs",
                            true,
                            move || {
                                store.open_dialog(DialogKind::Confirm {
                                    title: "Clear all time logs?".to_owned(),
                                    message: "All logged time entries and running counters will be removed. You can undo right after."
                                        .to_owned(),
                                    ok_label: "Clear time logs".to_owned(),
                                    action: ConfirmAction::ClearLogs,
                                });
                            },
                        ))
                        .child(subtle_button(
                            theme,
                            Some(IconKind::Trash2),
                            "Clear timers",
                            true,
                            move || {
                                store.open_dialog(DialogKind::Confirm {
                                    title: "Clear all timers?".to_owned(),
                                    message: "All countdown timers will be removed. You can undo right after."
                                        .to_owned(),
                                    ok_label: "Clear timers".to_owned(),
                                    action: ConfirmAction::ClearTimers,
                                });
                            },
                        )),
                ),
        )
        .child(
            text("No cloud sync or telemetry runs automatically. Keep the planner open for in-app reminder alerts. Time log exports are plain CSV files.")
                .text_size(px(12.5))
                .text_color(move || theme.get().palette().muted),
        )
        .child(
            view()
                .w_full()
                .pt(px(14.0))
                .border_t_1()
                .border_color(move || theme.get().palette().line)
                .gap(px(8.0))
                .child(
                    text("Extended world cities atlas")
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(dynamic(move || match store.extended_atlas.get() {
                    ExtendedAtlasStatus::NotInstalled => view()
                        .w_full()
                        .gap(px(10.0))
                        .child(
                            text(format!(
                                "{} cities and towns are built in offline. Download the optional extended pack (82.7 MB, SHA-256 verified) to search 5,091,658 additional towns, villages, and neighborhoods.",
                                format_place_count(PART0_PLACE_COUNT)
                            ))
                            .text_size(px(12.5))
                            .text_color(move || theme.get().palette().muted),
                        )
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(subtle_button(
                                    theme,
                                    Some(IconKind::Download),
                                    "Download extended atlas (82.7 MB)",
                                    true,
                                    move || store.start_download_part1_atlas(),
                                ))
                                .child(subtle_button(
                                    theme,
                                    Some(IconKind::FolderOpen),
                                    "Load local .ecatlas file",
                                    true,
                                    move || store.import_part1_atlas_from_dialog(),
                                )),
                        )
                        .into_element(),
                    ExtendedAtlasStatus::Downloading { percent, detail } => view()
                        .w_full()
                        .gap(px(6.0))
                        .child(
                            text(format!("{detail} ({percent}%)"))
                                .text_size(px(12.5))
                                .text_color(move || theme.get().palette().accent),
                        )
                        .into_element(),
                    ExtendedAtlasStatus::Installed { path, places } => view()
                        .w_full()
                        .gap(px(8.0))
                        .child(
                            text(format!(
                                "Installed: {places} places searchable offline ({})",
                                path.display()
                            ))
                            .text_size(px(12.5))
                            .text_color(move || theme.get().palette().green),
                        )
                        .child(
                            view().flex_row().child(subtle_button(
                                theme,
                                Some(IconKind::Trash2),
                                "Remove extended atlas",
                                true,
                                move || store.remove_extended_atlas(),
                            )),
                        )
                        .into_element(),
                    ExtendedAtlasStatus::Error(msg) => view()
                        .w_full()
                        .gap(px(8.0))
                        .child(
                            text(msg)
                                .text_size(px(12.5))
                                .text_color(move || theme.get().palette().danger),
                        )
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(8.0))
                                .child(subtle_button(
                                    theme,
                                    Some(IconKind::Download),
                                    "Retry download",
                                    true,
                                    move || store.start_download_part1_atlas(),
                                ))
                                .child(subtle_button(
                                    theme,
                                    Some(IconKind::FolderOpen),
                                    "Load local .ecatlas file",
                                    true,
                                    move || store.import_part1_atlas_from_dialog(),
                                )),
                        )
                        .into_element(),
                })),
        );

    // 6. Software updates (opt-in notifications + manual Check for updates via NSH Updater)
    let updates_section = view()
        .w_full()
        .pt(px(24.0))
        .border_t_1()
        .border_color(move || theme.get().palette().line)
        .gap(px(10.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            text("Software updates")
                                .text_size(px(18.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            view()
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded(px(radius::PILL))
                                .bg(move || theme.get().palette().well)
                                .border_1()
                                .border_color(move || theme.get().palette().line)
                                .child(
                                    text(format!("v{CURRENT_VERSION}"))
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || theme.get().palette().text),
                                ),
                        ),
                )
                .child(
                    text(format!("Source: {UPDATE_GITHUB_REPO}"))
                        .text_size(px(12.0))
                        .text_color(move || theme.get().palette().muted),
                ),
        )
        .child(pref_row(
            theme,
            "Notify me when new updates are available (off by default)",
            false,
            segmented_control(
                theme,
                vec![(false, "Off"), (true, "Notify")],
                move || store.settings.with(|s| s.auto_check_updates),
                move |enabled| store.set_auto_check_updates(enabled),
            ),
        ))
        .child(dynamic(move || match store.update_status.get() {
            AppUpdateStatus::Idle => view()
                .w_full()
                .pt(px(4.0))
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    text("No update check runs unless enabled above or triggered here.")
                        .text_size(px(12.5))
                        .text_color(move || theme.get().palette().muted),
                )
                .child(primary_button(
                    theme,
                    Some(IconKind::Download),
                    "Check for updates",
                    move || store.check_for_updates(),
                ))
                .into_element(),
            AppUpdateStatus::Checking => view()
                .w_full()
                .pt(px(4.0))
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(ui_spinner(
                            nsh_ui::Size::Sm,
                            "Checking for software updates",
                        ))
                        .child(
                            text("Checking GitHub Releases for a newer version...")
                                .text_size(px(12.5))
                                .text_color(move || theme.get().palette().text),
                        ),
                )
                .child(subtle_button(theme, None, "Checking...", true, move || {}))
                .into_element(),
            AppUpdateStatus::UpToDate { version } => view()
                .w_full()
                .pt(px(4.0))
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    text(format!("You are up to date (v{version})."))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().green),
                )
                .child(subtle_button(
                    theme,
                    Some(IconKind::Download),
                    "Check for updates",
                    true,
                    move || store.check_for_updates(),
                ))
                .into_element(),
            AppUpdateStatus::Available(info) => {
                let ver = info.version.clone();
                let notes = info.notes.clone().unwrap_or_default();
                let has_notes = !notes.trim().is_empty();
                let notes_preview: String = notes.lines().take(4).collect::<Vec<_>>().join("\n");
                let size_str = info
                    .size
                    .map(|b| format!(" | {}", format_bytes(b)))
                    .unwrap_or_default();
                let can_install = info.can_install;
                let info_dl = info.clone();
                let release_url = info.url.clone();
                view()
                    .w_full()
                    .p(px(14.0))
                    .rounded(px(radius::BLOCK))
                    .bg(move || theme.get().palette().tint)
                    .border_1()
                    .border_color(move || theme.get().palette().accent.opacity(0.35))
                    .gap(px(8.0))
                    .child(
                        text(format!("Update v{ver} is available{size_str}"))
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().ink),
                    )
                    .child(when(
                        move || has_notes,
                        move || {
                            text(notes_preview.clone())
                                .text_size(px(12.5))
                                .text_color(move || theme.get().palette().text)
                        },
                    ))
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(if can_install {
                                primary_button(
                                    theme,
                                    Some(IconKind::Download),
                                    "Download update",
                                    move || store.download_available_update(info_dl.clone()),
                                )
                                .into_element()
                            } else {
                                let url_open = release_url.clone();
                                primary_button(
                                    theme,
                                    Some(IconKind::Download),
                                    "Download from GitHub",
                                    move || store.open_update_release_page(Some(&url_open)),
                                )
                                .into_element()
                            })
                            .child(subtle_button(
                                theme,
                                None,
                                "Open release page",
                                true,
                                move || store.open_update_release_page(Some(RELEASES_PAGE_URL)),
                            )),
                    )
                    .into_element()
            }
            AppUpdateStatus::Downloading {
                info,
                received,
                total,
            } => {
                let ratio = total
                    .filter(|&t| t > 0)
                    .map_or(0.0, |t| ((received as f32) / (t as f32)).clamp(0.0, 1.0));
                let progress_text = match total {
                    Some(t) if t > 0 => format!(
                        "Downloading v{}: {} of {} ({:.0}%)",
                        info.version,
                        format_bytes(received),
                        format_bytes(t),
                        ratio * 100.0
                    ),
                    _ => format!("Downloading v{}: {}", info.version, format_bytes(received)),
                };
                view()
                    .w_full()
                    .p(px(14.0))
                    .rounded(px(radius::BLOCK))
                    .bg(move || theme.get().palette().well)
                    .border_1()
                    .border_color(move || theme.get().palette().line)
                    .gap(px(8.0))
                    .child(
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                text(progress_text)
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(move || theme.get().palette().ink),
                            )
                            .child(subtle_button(theme, None, "Cancel", true, move || {
                                store.cancel_update_download();
                            })),
                    )
                    .child(ui_progress(ratio, "Software update download progress"))
                    .into_element()
            }
            AppUpdateStatus::ReadyToInstall { info } => {
                let ver = info.version.clone();
                let ver_quit = ver.clone();
                view()
                    .w_full()
                    .p(px(14.0))
                    .rounded(px(radius::BLOCK))
                    .bg(move || theme.get().palette().tint)
                    .border_1()
                    .border_color(move || theme.get().palette().green.opacity(0.45))
                    .gap(px(8.0))
                    .child(
                        text(format!("Update v{ver} is verified and ready to install"))
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().ink),
                    )
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(primary_button(
                                theme,
                                Some(IconKind::Check),
                                "Install & relaunch",
                                move || store.install_update_and_relaunch(),
                            ))
                            .child(subtle_button(
                                theme,
                                None,
                                "Install on quit",
                                true,
                                move || store.install_update_on_quit(ver_quit.clone()),
                            )),
                    )
                    .into_element()
            }
            AppUpdateStatus::ScheduledOnQuit { version } => view()
                .w_full()
                .p(px(12.0))
                .rounded(px(radius::BLOCK))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    text(format!(
                        "Update v{version} will install when you close the app."
                    ))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || theme.get().palette().ink),
                )
                .child(primary_button(
                    theme,
                    Some(IconKind::Check),
                    "Install & relaunch now",
                    move || store.install_update_and_relaunch(),
                ))
                .into_element(),
            AppUpdateStatus::Error(msg) => view()
                .w_full()
                .pt(px(4.0))
                .gap(px(8.0))
                .child(
                    text(msg)
                        .text_size(px(12.5))
                        .text_color(move || theme.get().palette().accent),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(primary_button(
                            theme,
                            Some(IconKind::Download),
                            "Check for updates",
                            move || store.check_for_updates(),
                        ))
                        .child(subtle_button(
                            theme,
                            None,
                            "Open GitHub Releases",
                            true,
                            move || store.open_update_release_page(Some(RELEASES_PAGE_URL)),
                        )),
                )
                .into_element(),
        }));

    // 7. Keyboard shortcuts table
    let shortcuts = [
        ("Ctrl + K", "Search tasks and commands"),
        ("N", "New task"),
        ("T", "Today"),
        ("F", "Focus"),
        ("Ctrl + B", "Toggle sidebar"),
        ("Esc", "Close dialog or leave immersive view"),
    ];
    let mut keyboard_section = view().w_full().pt(px(24.0)).gap(px(4.0)).child(
        text("Keyboard")
            .mb(px(8.0))
            .text_size(px(18.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(move || theme.get().palette().ink),
    );
    for (idx, (key_label, desc)) in shortcuts.iter().enumerate() {
        let last = idx + 1 == shortcuts.len();
        keyboard_section =
            keyboard_section.child(pref_row(theme, desc, last, kbd_badge(key_label)));
    }

    let settings_card = panel_card(theme)
        .w_full()
        .max_w(px(920.0))
        .p(px(25.0))
        .gap(px(10.0))
        .child(
            text("Appearance")
                .mb(px(8.0))
                .text_size(px(18.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(theme_grid)
        .child(icon_style_section)
        .child(tickmark_section)
        .child(day_vessels_section)
        .child(icon_picker_col)
        .child(scenes_section)
        .child(prefs_section)
        .child(dial_section)
        .child(workspace_section)
        .child(updates_section)
        .child(keyboard_section);

    view()
        .w_full()
        .child(page_header(theme, "Settings", Some(subtitle), view()))
        .child(settings_card)
}
