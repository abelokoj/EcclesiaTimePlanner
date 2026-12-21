//! World Clock workspace with offline city finder, interactive Natural Earth
//! Canvas atlas with live NOAA solar day/night terminator shading, and
//! 2-column analog + digital World Clock cards.

use std::f64::consts::{PI, TAU};

use ecclesia_temporal::{AbsoluteInstant, CivilDate, convert_instant};
use nsh_base::{button, input};
use nsh_core::{
    MouseEvent, WheelEvent,
    canvas::{FillRule, LineJoin},
    geometry::Bounds,
    prelude::*,
};

use crate::data::world_cities::{
    ExtendedAtlasStatus, PART0_PLACE_COUNT, PART1_PLACE_COUNT, available_place_count,
    format_place_count, search_world_cities,
};
use crate::data::world_map::{LAND_POLYGONS, MAP_HEIGHT, MAP_WIDTH};
use crate::state::{
    AppStore, WorldCity, format_live_clock, format_zone_gap, format_zone_time,
    local_utc_offset_secs,
};
use crate::ui::{
    controls::{empty_state, icon_button, page_header, panel_card, primary_button, subtle_button},
    dial::live_analog_clock_face,
    icons::{IconKind, icon},
    theme::{ThemePalette, radius},
};

fn format_utc_offset(secs: i32) -> String {
    let mins = secs / 60;
    if mins == 0 {
        return "UTC".to_owned();
    }
    let sign = if mins > 0 { "+" } else { "-" };
    let abs_m = mins.unsigned_abs();
    format!("UTC{sign}{:02}:{:02}", abs_m / 60, abs_m % 60)
}

fn location_xy(lat: f32, lon: f32) -> (f32, f32) {
    ((180.0 + lon) / MAP_WIDTH, (86.0 - lat) / MAP_HEIGHT)
}

fn clamp_map(v: f32, lo: f32, hi: f32) -> f32 {
    v.clamp(lo, hi)
}

/// Greedy non-overlapping callout box placement for city markers on the world atlas.
fn place_pin_box(
    sx: f32,
    sy: f32,
    pw: f32,
    ph: f32,
    map_w: f32,
    map_h: f32,
    placed: &[(f32, f32, f32, f32)],
) -> (f32, f32) {
    let pad = 8.0_f32;
    let gap = 12.0_f32;
    let candidates = [
        (sx - pw * 0.5, sy - ph - gap),
        (sx - pw * 0.5, sy + gap),
        (sx + gap, sy - ph * 0.5),
        (sx - pw - gap, sy - ph * 0.5),
        (sx + gap, sy - ph - gap * 0.5),
        (sx - pw - gap, sy - ph - gap * 0.5),
        (sx + gap, sy + gap * 0.5),
        (sx - pw - gap, sy + gap * 0.5),
    ];
    let overlaps = |x: f32, y: f32| -> bool {
        placed.iter().any(|&(ox, oy, ow, oh)| {
            x < ox + ow + 4.0 && x + pw + 4.0 > ox && y < oy + oh + 4.0 && y + ph + 4.0 > oy
        })
    };

    for (cx, cy) in candidates {
        let x = cx.clamp(pad, (map_w - pw - pad).max(pad));
        let y = cy.clamp(pad, (map_h - ph - pad).max(pad));
        if !overlaps(x, y) {
            return (x, y);
        }
    }
    (
        (sx - pw * 0.5).clamp(pad, (map_w - pw - pad).max(pad)),
        (if sy > ph + gap + pad {
            sy - ph - gap
        } else {
            sy + gap
        })
        .clamp(pad, (map_h - ph - pad).max(pad)),
    )
}

/// Computes the NOAA approximate solar terminator polygon in `0..360 x 0..152` atlas space.
fn draw_solar_night_shade(mut painter: Painter, now_ms: i64, palette: ThemePalette) -> Painter {
    let instant = AbsoluteInstant::from_utc_ms(now_ms);
    let Ok(utc_reading) = convert_instant(instant, "UTC") else {
        return painter;
    };
    let utc = utc_reading.local;
    let (Ok(start_of_year), Ok(next_year), Ok(cur_date)) = (
        CivilDate::try_new(utc.year, 1, 1),
        CivilDate::try_new(utc.year + 1, 1, 1),
        CivilDate::try_new(utc.year, utc.month, utc.day),
    ) else {
        return painter;
    };

    let year_ms = (start_of_year.days_until(next_year).max(1) as f64) * 86_400_000.0;
    let elapsed_ms = (start_of_year.days_until(cur_date) as f64) * 86_400_000.0
        + f64::from(utc.hour) * 3_600_000.0
        + f64::from(utc.minute) * 60_000.0
        + f64::from(utc.second) * 1_000.0;

    let rad = PI / 180.0;
    let angle = TAU * (elapsed_ms - 43_200_000.0) / year_ms;
    let co = |k: f64| (k * angle).cos();
    let si = |k: f64| (k * angle).sin();
    let eq = 229.18
        * (0.000_075 + 0.001_868 * co(1.0)
            - 0.032_077 * si(1.0)
            - 0.014_615 * co(2.0)
            - 0.040_849 * si(2.0));
    let decl = 0.006_918 - 0.399_912 * co(1.0) + 0.070_257 * si(1.0) - 0.006_758 * co(2.0)
        + 0.000_907 * si(2.0)
        - 0.002_697 * co(3.0)
        + 0.001_48 * si(3.0);
    let tan_decl = if decl.abs() < 1e-9 { 1e-9 } else { decl.tan() };
    let offset = (f64::from(utc.hour) * 60.0 + f64::from(utc.minute) + eq) / 4.0;
    let night_y = if decl > 0.0 { MAP_HEIGHT } else { 0.0 };

    let alpha = if palette.is_dark { 0.46 } else { 0.22 };
    painter = painter
        .fill_color(palette.night.opacity(alpha))
        .begin_path()
        .move_to(0.0, night_y);
    for deg in 0..=360_u16 {
        let x = f32::from(deg);
        let lat = (-((offset + f64::from(deg)) * rad).cos() / tan_decl).atan() / rad;
        let y = (86.0 - lat as f32).clamp(0.0, MAP_HEIGHT);
        painter = painter.line_to(x, y);
    }
    painter.line_to(MAP_WIDTH, night_y).close_path().fill()
}

fn render_world_card(store: AppStore, city: WorldCity) -> impl IntoElement {
    let theme = store.theme;
    let city_id_active = city.id.clone();
    let city_id_click = city.id.clone();
    let city_id_del = city.id.clone();
    let city_name_label = city.name.clone();
    let city_del_label = format!("Remove {}", city.name);
    let city_locate_label = format!("Show {} on map", city.name);
    let zone_analog = city.zone.clone();
    let zone_date = city.zone.clone();
    let zone_time = city.zone.clone();
    let zone_gap = city.zone.clone();
    let lat = city.lat;
    let lon = city.lon;

    let is_active = move || store.map_active_city.get().as_deref() == Some(city_id_active.as_str());

    view()
        .flex_1()
        .min_w(px(0.0))
        .p(px(10.0))
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .rounded(px(radius::PANEL))
        .bg(move || theme.get().palette().panel)
        .border_1()
        .border_color(move || {
            let p = theme.get().palette();
            if is_active() { p.accent } else { p.line }
        })
        .child(
            button()
                .accessibility_label(city_locate_label)
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    store.map_active_city.set(Some(city_id_click.clone()));
                    let zoom = store.map_zoom.get_untracked();
                    let (nx, ny) = location_xy(lat, lon);
                    let (px_cur, py_cur) = store.map_pan.get_untracked();
                    let vx = nx * zoom + px_cur;
                    let vy = ny * zoom + py_cur;
                    if !(0.08..=0.92).contains(&vx) || !(0.12..=0.88).contains(&vy) {
                        let new_px = clamp_map(0.5 - nx * zoom, 1.0 - zoom, 0.0);
                        let new_py = clamp_map(0.5 - ny * zoom, 1.0 - zoom, 0.0);
                        store.map_pan.set((new_px, new_py));
                    }
                })
                .flex_1()
                .min_w(px(0.0))
                .px(px(10.0))
                .py(px(8.0))
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .rounded(px(radius::BLOCK))
                .hover(move |s| s.bg(move || theme.get().palette().well.opacity(0.6)))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(live_analog_clock_face(theme, 66.0, move || {
                    let now = store.now_ms.get();
                    let h24 = store.settings.with(|s| s.h24);
                    format_zone_time(&zone_analog, now, h24).2
                }))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .gap(px(2.0))
                        .child(
                            text(city_name_label)
                                .text_size(px(16.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(city.region)
                                .text_size(px(12.5))
                                .truncate()
                                .text_color(move || theme.get().palette().muted),
                        )
                        .child(
                            text(move || {
                                let now = store.now_ms.get();
                                let h24 = store.settings.with(|s| s.h24);
                                format_zone_time(&zone_date, now, h24).1
                            })
                            .text_size(px(12.0))
                            .text_color(move || theme.get().palette().muted),
                        ),
                )
                .child(
                    view()
                        .items_end()
                        .flex_shrink(0.0)
                        .gap(px(3.0))
                        .child(
                            text(move || {
                                let now = store.now_ms.get();
                                let h24 = store.settings.with(|s| s.h24);
                                format_zone_time(&zone_time, now, h24).0
                            })
                            .text_size(px(24.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(move || {
                                let now = store.now_ms.get();
                                let h24 = store.settings.with(|s| s.h24);
                                let offset = format_zone_time(&zone_gap, now, h24).3;
                                let local_off = local_utc_offset_secs(now);
                                format_zone_gap(offset, local_off)
                            })
                            .text_size(px(12.5))
                            .text_color(move || theme.get().palette().muted),
                        ),
                ),
        )
        .child(view().self_start().child(icon_button(
            theme,
            IconKind::X,
            15.0,
            city_del_label,
            false,
            move || store.remove_world_city(&city_id_del),
        )))
}

/// Renders the World Clock workspace.
pub(crate) fn render(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let query = signal(String::new());
    let query_limit = signal(12_usize);
    let atlas_size = signal((780.0_f32, 340.0_f32));
    let drag_anchor: Signal<Option<(f32, f32, f32, f32)>> = signal(None);

    let subtitle = view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            text("Local time")
                .text_size(px(14.0))
                .text_color(move || theme.get().palette().muted),
        )
        .child(
            text(move || {
                let now = store.now_ms.get();
                let h24 = store.settings.with(|s| s.h24);
                format_live_clock(now, h24)
            })
            .text_size(px(14.0))
            .font_weight(FontWeight::SEMIBOLD)
            .tabular_nums()
            .text_color(move || theme.get().palette().ink),
        )
        .child(
            text(move || format_utc_offset(local_utc_offset_secs(store.now_ms.get())))
                .text_size(px(13.0))
                .tabular_nums()
                .text_color(move || theme.get().palette().muted),
        )
        .into_element();

    let city_finder = view()
        .w(px(320.0))
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .px(px(12.0))
        .min_h(px(42.0))
        .rounded(px(13.0))
        .bg(move || theme.get().palette().panel)
        .border_1()
        .border_color(move || theme.get().palette().line)
        .child(icon(IconKind::Search, 17.0, move || {
            theme.get().palette().muted
        }))
        .child(
            input()
                .flex_1()
                .min_w(px(0.0))
                .label("Search and add a city")
                .placeholder("Search and add a city")
                .placeholder_color(move || theme.get().palette().muted)
                .caret_color(move || theme.get().palette().accent)
                .text_size(px(13.5))
                .text_color(move || theme.get().palette().ink)
                .value(move || query.get())
                .on_change(move |raw: &str| {
                    query.set(raw.to_owned());
                    query_limit.set(12);
                })
                .on_submit(move |raw: &str| {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        return;
                    }
                    let res = search_world_cities(trimmed, 1);
                    if let Some(first) = res.items.into_iter().next() {
                        store.add_world_city(WorldCity {
                            id: first.id,
                            name: first.name,
                            region: first.region,
                            zone: first.zone,
                            lat: first.lat,
                            lon: first.lon,
                        });
                        query.set(String::new());
                        query_limit.set(12);
                    }
                }),
        )
        .child(when(
            move || !query.with(String::is_empty),
            move || {
                icon_button(
                    theme,
                    IconKind::X,
                    14.0,
                    "Clear city search",
                    false,
                    move || {
                        query.set(String::new());
                        query_limit.set(12);
                    },
                )
            },
        ));

    // Offline city search results dropdown card (rendered only while actively searching)
    let search_results = when(
        move || !query.with(|q| q.trim().is_empty()),
        move || {
            panel_card(theme)
                .w_full()
                .mb(px(14.0))
                .p(px(8.0))
                .gap(px(4.0))
                .child(dynamic(move || {
                    let q = query.get();
                    let limit = query_limit.get();
                    let atlas_status = store.extended_atlas.get();
                    let trimmed = q.trim();
                    let res = search_world_cities(trimmed, limit);
                    let total_matches = res.total;
                    let has_more = res.has_more;
                    let hits = res.items;
                    let pinned = store.world_cities.get();

                    if hits.is_empty() {
                        let not_installed = matches!(
                            atlas_status,
                            ExtendedAtlasStatus::NotInstalled | ExtendedAtlasStatus::Error(_)
                        );
                        let msg = if not_installed {
                            "No matches in 81,943 built-in cities. Download the extended 5.1M-place atlas for smaller towns and neighborhoods."
                        } else {
                            "No places found. Try a shorter name or a different spelling."
                        };
                        let mut box_el = view().w_full().p(px(12.0)).gap(px(10.0)).child(
                            text(msg)
                                .text_size(px(13.5))
                                .text_color(move || theme.get().palette().muted),
                        );
                        if not_installed {
                            box_el = box_el.child(
                                view()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(primary_button(
                                        theme,
                                        Some(IconKind::Download),
                                        "Download extended atlas (82.7 MB)",
                                        move || store.start_download_part1_atlas(),
                                    ))
                                    .child(subtle_button(
                                        theme,
                                        Some(IconKind::FolderOpen),
                                        "Load local file",
                                        true,
                                        move || store.import_part1_atlas_from_dialog(),
                                    )),
                            );
                        }
                        return box_el.into_element();
                    }

                    let mut list = view().w_full().gap(px(2.0));
                    for rec in hits {
                        let already = pinned.iter().any(|c| {
                            c.id == rec.id
                                || (c.zone == rec.zone && c.name.eq_ignore_ascii_case(&rec.name))
                        });
                        let zone_for_clock = rec.zone.clone();
                        let city_name = rec.name.clone();
                        let city_region = rec.region.clone();
                        let label = if rec.region.is_empty() {
                            format!("Add {}", rec.name)
                        } else {
                            format!("Add {}, {}", rec.name, rec.region)
                        };
                        let city_to_add = WorldCity {
                            id: rec.id,
                            name: rec.name,
                            region: rec.region,
                            zone: rec.zone,
                            lat: rec.lat,
                            lon: rec.lon,
                        };

                        list = list.child(
                            button()
                                .accessibility_label(label)
                                .cursor(Cursor::Pointer)
                                .on_press(move || {
                                    store.add_world_city(city_to_add.clone());
                                    query.set(String::new());
                                    query_limit.set(12);
                                })
                                .w_full()
                                .px(px(12.0))
                                .py(px(9.0))
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .rounded(px(radius::CONTROL))
                                .transition_colors()
                                .hover(move |s| s.bg(move || theme.get().palette().well))
                                .focus_visible(move |s| {
                                    s.outline(px(2.0))
                                        .outline_color(move || theme.get().palette().accent)
                                })
                                .child(icon(IconKind::MapPin, 16.0, move || {
                                    theme.get().palette().muted
                                }))
                                .child(
                                    view()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .gap(px(1.0))
                                        .child(
                                            text(city_name)
                                                .text_size(px(14.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || theme.get().palette().ink),
                                        )
                                        .child(
                                            text(city_region)
                                                .text_size(px(12.0))
                                                .truncate()
                                                .text_color(move || theme.get().palette().muted),
                                        ),
                                )
                                .child(
                                    text(move || {
                                        let now = store.now_ms.get();
                                        let h24 = store.settings.with(|s| s.h24);
                                        format_zone_time(&zone_for_clock, now, h24).0
                                    })
                                    .text_size(px(13.0))
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().text),
                                )
                                .child(
                                    view()
                                        .w(px(26.0))
                                        .h(px(26.0))
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(radius::PILL))
                                        .bg(move || {
                                            let p = theme.get().palette();
                                            if already {
                                                p.panel.opacity(0.0)
                                            } else {
                                                p.tint
                                            }
                                        })
                                        .child(icon(
                                            if already {
                                                IconKind::Check
                                            } else {
                                                IconKind::Plus
                                            },
                                            15.0,
                                            move || {
                                                let p = theme.get().palette();
                                                if already { p.green } else { p.accent }
                                            },
                                        )),
                                ),
                        );
                    }
                    if has_more {
                        list = list.child(
                            button()
                                .accessibility_label("Show more cities")
                                .cursor(Cursor::Pointer)
                                .on_press(move || query_limit.update(|n| *n = n.saturating_add(20)))
                                .w_full()
                                .py(px(8.0))
                                .items_center()
                                .justify_center()
                                .rounded(px(radius::CONTROL))
                                .hover(move |s| s.bg(move || theme.get().palette().well))
                                .child(
                                    text(format!("Show more ({total_matches} matches)"))
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().accent),
                                ),
                        );
                    }
                    list.into_element()
                }))
                .child(
                    view()
                        .pt(px(8.0))
                        .px(px(10.0))
                        .border_t_1()
                        .border_color(move || theme.get().palette().line)
                        .child(dynamic(move || match store.extended_atlas.get() {
                            ExtendedAtlasStatus::NotInstalled => view()
                                .w_full()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    text(format!(
                                        "{} cities offline | +{} smaller towns optional",
                                        format_place_count(PART0_PLACE_COUNT),
                                        format_place_count(PART1_PLACE_COUNT)
                                    ))
                                    .text_size(px(12.0))
                                    .text_color(move || theme.get().palette().muted),
                                )
                                .child(subtle_button(
                                    theme,
                                    Some(IconKind::Download),
                                    "Download 5.1M more places",
                                    true,
                                    move || store.start_download_part1_atlas(),
                                ))
                                .into_element(),
                            ExtendedAtlasStatus::Downloading { percent, detail } => view()
                                .w_full()
                                .gap(px(6.0))
                                .child(
                                    text(detail)
                                        .text_size(px(12.0))
                                        .text_color(move || theme.get().palette().text),
                                )
                                .child(
                                    view()
                                        .w_full()
                                        .h(px(6.0))
                                        .rounded(px(3.0))
                                        .bg(move || theme.get().palette().well)
                                        .overflow_hidden()
                                        .child(
                                            view()
                                                .h_full()
                                                .w(px(f32::from(percent) * 3.2))
                                                .bg(move || theme.get().palette().accent),
                                        ),
                                )
                                .into_element(),
                            ExtendedAtlasStatus::Installed { places, .. } => view()
                                .w_full()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(icon(IconKind::CircleCheck, 14.0, move || {
                                    theme.get().palette().green
                                }))
                                .child(
                                    text(format!("{places} places available offline"))
                                        .text_size(px(12.0))
                                        .text_color(move || theme.get().palette().muted),
                                )
                                .into_element(),
                            ExtendedAtlasStatus::Error(msg) => view()
                                .w_full()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    text(msg)
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .text_size(px(12.0))
                                        .text_color(move || theme.get().palette().danger),
                                )
                                .child(subtle_button(
                                    theme,
                                    Some(IconKind::Download),
                                    "Retry download",
                                    true,
                                    move || store.start_download_part1_atlas(),
                                ))
                                .into_element(),
                        })),
                )
        },
    );

    // Interactive Natural Earth World Atlas Canvas
    let atlas_canvas = canvas(move || {
        let p = theme.get().palette();
        let (w, h) = atlas_size.get();
        let zoom = store.map_zoom.get().clamp(1.0, 12.0);
        let (pan_x, pan_y) = store.map_pan.get();
        let day_night = store.map_day_night.get();
        let now_ms = store.now_ms.get();

        let mut painter = Painter::new()
            .fill_color(p.ocean)
            .fill_rect(0.0, 0.0, w, h)
            .save()
            .translate(pan_x * w, pan_y * h)
            .scale((w / MAP_WIDTH) * zoom, (h / MAP_HEIGHT) * zoom);

        // Landmass coastline polygons (batched into a single path for 60 FPS)
        painter = painter
            .fill_color(p.land)
            .stroke_color(p.coast)
            .line_width(0.24 / zoom.sqrt())
            .line_join(LineJoin::Round)
            .begin_path();
        for ring in LAND_POLYGONS {
            if let Some(&(x0, y0)) = ring.first() {
                painter = painter.move_to(x0, y0);
                for &(x, y) in &ring[1..] {
                    painter = painter.line_to(x, y);
                }
                painter = painter.close_path();
            }
        }
        painter = painter.fill_with(FillRule::EvenOdd).stroke();

        // Graticule grid lines (15-degree meridian & parallel spacing)
        painter = painter
            .stroke_color(p.grid.opacity(0.32))
            .line_width(0.18 / zoom.sqrt())
            .begin_path();
        for col in 1..24_u16 {
            let x = f32::from(col) * 15.0;
            painter = painter.move_to(x, 0.0).line_to(x, MAP_HEIGHT);
        }
        for row in 0..10_u16 {
            let y = 11.0 + f32::from(row) * 15.0;
            painter = painter.move_to(0.0, y).line_to(MAP_WIDTH, y);
        }
        painter = painter.stroke();

        // Equator dashed line at y = 86.0
        painter = painter
            .stroke_color(p.grid.opacity(0.48))
            .line_width(0.28 / zoom.sqrt())
            .line_dash(&[px(2.0), px(2.0)])
            .begin_path()
            .move_to(0.0, 86.0)
            .line_to(MAP_WIDTH, 86.0)
            .stroke()
            .line_dash(&[]);

        // Live NOAA solar day/night terminator shading
        if day_night {
            painter = draw_solar_night_shade(painter, now_ms, p);
        }

        painter.restore()
    })
    .w_full()
    .h_full();

    // Pinned city markers overlay
    let pin_layer = dynamic(move || {
        let (w, h) = atlas_size.get();
        let zoom = store.map_zoom.get().clamp(1.0, 12.0);
        let (pan_x, pan_y) = store.map_pan.get();
        let cities = store.world_cities.get();
        let active_id = store.map_active_city.get();

        let mut layer = view().absolute().inset_0();
        let mut placed_boxes: Vec<(f32, f32, f32, f32)> = Vec::new();
        for city in cities {
            let (nx, ny) = location_xy(city.lat, city.lon);
            let sx = w * (nx * zoom + pan_x);
            let sy = h * (ny * zoom + pan_y);
            if sx < 6.0 || sx > w - 6.0 || sy < 6.0 || sy > h - 6.0 {
                continue;
            }
            let active = active_id.as_deref() == Some(city.id.as_str());
            let cid = city.id.clone();
            let zone_for_pin = city.zone.clone();
            let est_w = ((city.name.len().max(11) as f32) * 7.2 + 22.0).clamp(96.0, 162.0);
            let est_h = 40.0_f32;
            let (pill_left, pill_top) = place_pin_box(sx, sy, est_w, est_h, w, h, &placed_boxes);
            placed_boxes.push((pill_left, pill_top, est_w, est_h));

            layer = layer
                // Dot marker
                .child(
                    view()
                        .absolute()
                        .left(px(sx - 6.0))
                        .top(px(sy - 6.0))
                        .w(px(12.0))
                        .h(px(12.0))
                        .rounded(px(6.0))
                        .bg(move || theme.get().palette().accent)
                        .border_2()
                        .border_color(white()),
                )
                // Clickable callout pill
                .child(
                    button()
                        .accessibility_label(format!("Go to {} clock", city.name))
                        .cursor(Cursor::Pointer)
                        .on_press(move || store.map_active_city.set(Some(cid.clone())))
                        .absolute()
                        .left(px(pill_left))
                        .top(px(pill_top))
                        .px(px(9.0))
                        .py(px(4.0))
                        .items_center()
                        .rounded(px(9.0))
                        .bg(move || {
                            let p = theme.get().palette();
                            if active { p.accent } else { p.panel }
                        })
                        .border_1()
                        .border_color(move || {
                            let p = theme.get().palette();
                            if active { p.accent } else { p.line }
                        })
                        .shadow_sm()
                        .child(
                            text(city.name)
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if active { p.on } else { p.ink }
                                }),
                        )
                        .child(
                            text(move || {
                                let now = store.now_ms.get();
                                let h24 = store.settings.with(|s| s.h24);
                                format_zone_time(&zone_for_pin, now, h24).0
                            })
                            .text_size(px(10.5))
                            .tabular_nums()
                            .text_color(move || {
                                let p = theme.get().palette();
                                if active { p.on } else { p.muted }
                            }),
                        ),
                );
        }
        layer
    });

    let apply_zoom = move |factor: Option<f32>| {
        let old = store.map_zoom.get_untracked().clamp(1.0, 12.0);
        let next = match factor {
            Some(f) => clamp_map(old * f, 1.0, 12.0),
            None => 1.0,
        };
        let (old_px, old_py) = store.map_pan.get_untracked();
        let active_city = store.map_active_city.get_untracked().and_then(|aid| {
            store
                .world_cities
                .with_untracked(|list| list.iter().find(|c| c.id == aid).cloned())
        });
        let (cx, cy) = active_city.map_or_else(
            || ((0.5 - old_px) / old, (0.5 - old_py) / old),
            |c| location_xy(c.lat, c.lon),
        );
        let new_px = clamp_map(0.5 - cx * next, 1.0 - next, 0.0);
        let new_py = clamp_map(0.5 - cy * next, 1.0 - next, 0.0);
        store.map_zoom.set(next);
        store.map_pan.set((new_px, new_py));
    };

    let map_controls = view()
        .absolute()
        .top(px(14.0))
        .right(px(14.0))
        .p(px(3.0))
        .gap(px(2.0))
        .rounded(px(11.0))
        .bg(move || theme.get().palette().panel)
        .border_1()
        .border_color(move || theme.get().palette().line)
        .shadow_sm()
        .child(icon_button(
            theme,
            IconKind::Plus,
            15.0,
            "Zoom in",
            false,
            move || apply_zoom(Some(1.75)),
        ))
        .child(icon_button(
            theme,
            IconKind::Minus,
            15.0,
            "Zoom out",
            false,
            move || apply_zoom(Some(1.0 / 1.75)),
        ))
        .child(icon_button(
            theme,
            IconKind::Scan,
            15.0,
            "Show whole world",
            false,
            move || apply_zoom(None),
        ));

    let light_toggle = button()
        .accessibility_label("Toggle day and night shading")
        .selected(move || store.map_day_night.get())
        .cursor(Cursor::Pointer)
        .on_press(move || store.map_day_night.update(|v| *v = !*v))
        .absolute()
        .left(px(14.0))
        .bottom(px(14.0))
        .px(px(13.0))
        .py(px(8.0))
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .rounded(px(11.0))
        .bg(move || theme.get().palette().panel)
        .border_1()
        .border_color(move || {
            let p = theme.get().palette();
            if store.map_day_night.get() {
                p.accent.opacity(0.65)
            } else {
                p.line
            }
        })
        .shadow_sm()
        .hover(move |s| s.bg(move || theme.get().palette().well))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(icon(IconKind::SunMoon, 16.0, move || {
            let p = theme.get().palette();
            if store.map_day_night.get() {
                p.accent
            } else {
                p.muted
            }
        }))
        .child(
            text("Day and night")
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme.get().palette().text),
        );

    let atlas_card = view()
        .w_full()
        .h(px(340.0))
        .relative()
        .overflow_hidden()
        .rounded(px(radius::PANEL))
        .bg(move || theme.get().palette().ocean)
        .border_1()
        .border_color(move || theme.get().palette().line)
        .on_layout(move |bounds: &Bounds<Points>| {
            let w = bounds.size.width.0.max(200.0);
            let h = bounds.size.height.0.max(160.0);
            let (cur_w, cur_h) = atlas_size.get_untracked();
            if (cur_w - w).abs() > 1.0 || (cur_h - h).abs() > 1.0 {
                atlas_size.set((w, h));
            }
        })
        .on_mouse_move(move |ev: &MouseEvent| {
            let zoom = store.map_zoom.get_untracked().clamp(1.0, 12.0);
            if ev.pressed_button.is_none() || zoom <= 1.01 {
                if drag_anchor.get_untracked().is_some() {
                    drag_anchor.set(None);
                }
                return;
            }
            let (w, h) = atlas_size.get_untracked();
            if w <= 1.0 || h <= 1.0 {
                return;
            }
            if let Some((start_x, start_y, base_px, base_py)) = drag_anchor.get_untracked() {
                let dx = (ev.position.x.0 - start_x) / w;
                let dy = (ev.position.y.0 - start_y) / h;
                let next_px = clamp_map(base_px + dx, 1.0 - zoom, 0.0);
                let next_py = clamp_map(base_py + dy, 1.0 - zoom, 0.0);
                store.map_pan.set((next_px, next_py));
            } else {
                let (cur_px, cur_py) = store.map_pan.get_untracked();
                drag_anchor.set(Some((ev.position.x.0, ev.position.y.0, cur_px, cur_py)));
            }
        })
        .on_mouse_up(move |_: &MouseEvent| {
            drag_anchor.set(None);
        })
        .on_mouse_leave(move |_: &MouseEvent| {
            drag_anchor.set(None);
        })
        .on_wheel(move |ev: &WheelEvent| {
            let (_, dy) = ev.delta.xy();
            if dy.abs() < 0.01 {
                return;
            }
            let factor = if dy < 0.0 { 1.25_f32 } else { 1.0 / 1.25_f32 };
            let old = store.map_zoom.get_untracked().clamp(1.0, 12.0);
            let next = clamp_map(old * factor, 1.0, 12.0);
            if (next - old).abs() < 0.001 {
                return;
            }
            let (w, h) = atlas_size.get_untracked();
            let (old_px, old_py) = store.map_pan.get_untracked();
            let mx = (ev.position.x.0 / w.max(1.0)).clamp(0.0, 1.0);
            let my = (ev.position.y.0 / h.max(1.0)).clamp(0.0, 1.0);
            let cx = (mx - old_px) / old;
            let cy = (my - old_py) / old;
            let new_px = clamp_map(mx - cx * next, 1.0 - next, 0.0);
            let new_py = clamp_map(my - cy * next, 1.0 - next, 0.0);
            store.map_zoom.set(next);
            store.map_pan.set((new_px, new_py));
        })
        .child(atlas_canvas)
        .child(pin_layer)
        .child(map_controls)
        .child(light_toggle);

    // 2-column shelf of World Clock cards
    let clock_shelf = dynamic(move || {
        let cities = store.world_cities.get();
        if cities.is_empty() {
            return panel_card(theme)
                .w_full()
                .mt(px(18.0))
                .child(empty_state(
                    theme,
                    store.tickmark_style,
                    "Add a city",
                    "Search above to place your first clock on the map.",
                ))
                .into_element();
        }

        let mut grid = view().w_full().mt(px(18.0)).gap(px(14.0));
        let mut iter = cities.into_iter();
        while let Some(first) = iter.next() {
            let second = iter.next();
            let mut row = view()
                .w_full()
                .flex_row()
                .gap(px(14.0))
                .child(render_world_card(store, first));
            if let Some(c2) = second {
                row = row.child(render_world_card(store, c2));
            } else {
                row = row.child(view().flex_1());
            }
            grid = grid.child(row);
        }
        grid.into_element()
    });

    let footer = view()
        .w_full()
        .mt(px(14.0))
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(dynamic(move || match store.extended_atlas.get() {
            ExtendedAtlasStatus::NotInstalled => view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    text(format!(
                        "{} cities offline",
                        format_place_count(available_place_count())
                    ))
                    .text_size(px(11.5))
                    .text_color(move || theme.get().palette().muted),
                )
                .child(subtle_button(
                    theme,
                    Some(IconKind::Download),
                    "Download 5.1M more places",
                    true,
                    move || store.start_download_part1_atlas(),
                ))
                .into_element(),
            ExtendedAtlasStatus::Downloading { percent, detail } => {
                text(format!("{detail} ({percent}%)"))
                    .text_size(px(11.5))
                    .text_color(move || theme.get().palette().accent)
                    .into_element()
            }
            ExtendedAtlasStatus::Installed { places, .. } => text(format!(
                "{} places offline (extended atlas installed)",
                format_place_count(places)
            ))
            .text_size(px(11.5))
            .text_color(move || theme.get().palette().green)
            .into_element(),
            ExtendedAtlasStatus::Error(msg) => view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    text(msg)
                        .text_size(px(11.5))
                        .text_color(move || theme.get().palette().danger),
                )
                .child(subtle_button(
                    theme,
                    Some(IconKind::Download),
                    "Retry",
                    true,
                    move || store.start_download_part1_atlas(),
                ))
                .into_element(),
        }))
        .child(
            text("Places adapted from GeoNames (CC BY 4.0) | Map from Natural Earth")
                .text_size(px(11.5))
                .text_color(move || theme.get().palette().muted),
        );

    view()
        .w_full()
        .child(page_header(
            theme,
            "World clock",
            Some(subtitle),
            city_finder,
        ))
        .child(search_results)
        .child(atlas_card)
        .child(clock_shelf)
        .child(footer)
}
