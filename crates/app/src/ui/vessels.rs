//! Native GPU vector renderer for Day Vessels V2 (8 laboratory glassware styles).
//!
//! Renders optical borosilicate tubes, walnut racks, titanium docks, cork vials,
//! graduated beakers, conical flasks, round flasks, and measuring cylinders with
//! live wave surfaces, rising micro-bubbles, caustics, printed weekday bands, and
//! smart completion/elapsed sealing lids directly on NSH's GPU [`Painter`].

use std::f32::consts::{PI, TAU};

use nsh_core::canvas::{
    CanvasGradient, CanvasTextAlign, CanvasTextBaseline, FillRule, LineCap, LineJoin, Path,
    svg_path,
};
use nsh_core::prelude::*;

use crate::state::{DayVesselColorMode, DayVesselStyle};
use crate::ui::theme::rgb_alpha;

/// Native logical width per vessel slot in the V2 glassware coordinate system.
const VESSEL_SLOT_W: f32 = 140.0;
/// Native logical height of the V2 glassware stage.
const VESSEL_STAGE_H: f32 = 272.0;

/// Per-day state rendered into one glass vessel slot.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DayVesselData {
    pub(crate) weekday: &'static str,
    pub(crate) fraction: f32,
    pub(crate) is_today: bool,
    pub(crate) is_past: bool,
}

#[derive(Clone, Copy)]
struct VesselProfile {
    w: f32,
    lip: f32,
    top: f32,
    base: f32,
    ceiling: f32,
    floor: f32,
    tick_lo: f32,
    tick_hi: f32,
    outline: &'static str,
    inner: &'static str,
    left: &'static str,
    shine: &'static str,
}

#[derive(Clone, Copy)]
struct LiquidStops {
    c0: u32,
    c1: u32,
    c2: u32,
    c3: u32,
    c4: u32,
    c5: u32,
}

const LIQUID_PALETTES: [LiquidStops; 7] = [
    // Mint
    LiquidStops {
        c0: 0x003D39,
        c1: 0x00634D,
        c2: 0x00AA76,
        c3: 0x19E199,
        c4: 0x8BFFD1,
        c5: 0xCBFFF0,
    },
    // Blue
    LiquidStops {
        c0: 0x001F83,
        c1: 0x003DC8,
        c2: 0x0571F4,
        c3: 0x2DA6FF,
        c4: 0x93DFFF,
        c5: 0xDDF9FF,
    },
    // Iris
    LiquidStops {
        c0: 0x35068B,
        c1: 0x5420BC,
        c2: 0x8645ED,
        c3: 0xAD76FF,
        c4: 0xDEB3FF,
        c5: 0xF4E7FF,
    },
    // Rose
    LiquidStops {
        c0: 0x7F052F,
        c1: 0xBD0B48,
        c2: 0xF42364,
        c3: 0xFF5988,
        c4: 0xFFACC0,
        c5: 0xFFEBEC,
    },
    // Orange
    LiquidStops {
        c0: 0x872600,
        c1: 0xCB4001,
        c2: 0xFC6904,
        c3: 0xFFAB19,
        c4: 0xFFDA60,
        c5: 0xFFF6D9,
    },
    // Cyan
    LiquidStops {
        c0: 0x003965,
        c1: 0x006293,
        c2: 0x04ADC6,
        c3: 0x22DBE4,
        c4: 0x96F7FC,
        c5: 0xDBFFFF,
    },
    // Indigo
    LiquidStops {
        c0: 0x1C1B80,
        c1: 0x3837CA,
        c2: 0x5856FC,
        c3: 0x7893FF,
        c4: 0xB1CBFF,
        c5: 0xE6F0FF,
    },
];

fn profile(style: DayVesselStyle) -> VesselProfile {
    match style {
        DayVesselStyle::Crystal => VesselProfile {
            w: 36.0,
            lip: 36.0,
            top: 18.0,
            base: 245.0,
            ceiling: 37.0,
            floor: 240.7,
            tick_lo: 50.0,
            tick_hi: 177.0,
            outline: "M-36 18V209a36 36 0 0 0 72 0V18Z",
            inner: "M-31.7 22V209a31.7 31.7 0 0 0 63.4 0V22Z",
            left: "M-35 26V209a35 35 0 0 0 70 0V26",
            shine: "M-29 32V208Q-29 224 -14 238Q-24 220 -24 207V32Z",
        },
        DayVesselStyle::Walnut => VesselProfile {
            w: 32.0,
            lip: 32.0,
            top: 18.0,
            base: 241.0,
            ceiling: 37.0,
            floor: 236.7,
            tick_lo: 50.0,
            tick_hi: 177.0,
            outline: "M-32 18V209a32 32 0 0 0 64 0V18Z",
            inner: "M-27.7 22V209a27.7 27.7 0 0 0 55.4 0V22Z",
            left: "M-31 26V209a31 31 0 0 0 62 0V26",
            shine: "M-25 32V208Q-25 224 -14 234Q-20 220 -20 207V32Z",
        },
        DayVesselStyle::Metal => VesselProfile {
            w: 34.0,
            lip: 34.0,
            top: 18.0,
            base: 243.0,
            ceiling: 53.0,
            floor: 238.7,
            tick_lo: 65.0,
            tick_hi: 177.0,
            outline: "M-34 18V209a34 34 0 0 0 68 0V18Z",
            inner: "M-29.7 22V209a29.7 29.7 0 0 0 59.4 0V22Z",
            left: "M-33 26V209a33 33 0 0 0 66 0V26",
            shine: "M-27 32V208Q-27 224 -14 236Q-22 220 -22 207V32Z",
        },
        DayVesselStyle::Vial => VesselProfile {
            w: 48.0,
            lip: 27.0,
            top: 48.0,
            base: 243.0,
            ceiling: 80.0,
            floor: 235.0,
            tick_lo: 97.0,
            tick_hi: 166.0,
            outline: "M-27 48V60C-27 70 -48 68 -48 94V223Q-48 243 -31 244Q0 248 31 244Q48 243 48 223V94C48 68 27 70 27 60V48Z",
            inner: "M-23 50V61C-23 75 -43.5 72 -43.5 96V221Q-43.5 234 -31 235Q0 240 31 235Q43.5 234 43.5 221V96C43.5 72 23 75 23 61V50Z",
            left: "M-26 51V60C-26 71 -47 69 -47 94V223Q-47 242 -31 243Q0 247 31 243Q47 242 47 223V94C47 69 26 71 26 60V51",
            shine: "M-18 54Q-16 67 -29 74Q-42 80 -41 100V220Q-41 228 -34 230L-34 97Q-34 79 -23 75Q-11 68 -12 53Z",
        },
        DayVesselStyle::Beaker => VesselProfile {
            w: 55.0,
            lip: 55.0,
            top: 64.0,
            base: 242.0,
            ceiling: 87.0,
            floor: 235.0,
            tick_lo: 99.0,
            tick_hi: 203.0,
            outline: "M-65 63Q-55 74 -55 85V224Q-55 241 -43 242Q0 249 43 242Q55 241 55 224V64Z",
            inner: "M-51 67V221Q-51 234 -42 235Q0 241 42 235Q51 234 51 221V67Z",
            left: "M-64 63Q-54 74 -54 85V224Q-54 240 -43 241Q0 248 43 241Q54 240 54 224V67",
            shine: "M-50 73Q-48 77 -48 91V220Q-48 231 -40 233V88Q-40 79 -43 73Z",
        },
        DayVesselStyle::Cone => VesselProfile {
            w: 61.0,
            lip: 22.0,
            top: 26.0,
            base: 242.0,
            ceiling: 88.0,
            floor: 233.0,
            tick_lo: 107.0,
            tick_hi: 198.0,
            outline: "M-22 26V74C-22 87 -46 155 -60 207Q-68 235 -49 241Q0 252 49 241Q68 235 60 207C46 155 22 87 22 74V26Z",
            inner: "M-18 33V74C-18 87 -42 155 -56 208Q-62 230 -46 234Q0 244 46 234Q62 230 56 208C42 155 18 87 18 74V33Z",
            left: "M-21 26V74C-21 87 -45 155 -59 207Q-67 234 -49 240Q0 251 49 240Q67 234 59 207C45 155 21 87 21 74V26",
            shine: "M-16 36V75C-17 100 -45 167 -54 212Q-56 224 -52 228C-41 169 -11 105 -12 75V36Z",
        },
        DayVesselStyle::Round => VesselProfile {
            w: 61.0,
            lip: 20.0,
            top: 22.0,
            base: 243.0,
            ceiling: 105.0,
            floor: 238.0,
            tick_lo: 36.0,
            tick_hi: 82.0,
            outline: "M-20 22V89C-20 114 -61 115 -61 177Q-61 239 -24 243Q0 248 24 243Q61 239 61 177C61 115 20 114 20 89V22Z",
            inner: "M-16 26V89C-16 119 -57 118 -57 177Q-57 232 -23 236Q0 241 23 236Q57 232 57 177C57 118 16 119 16 89V26Z",
            left: "M-19 25V89C-19 116 -60 115 -60 177Q-60 238 -24 242Q0 247 24 242Q60 238 60 177C60 115 19 116 19 89V25",
            shine: "M-14 32V89C-14 121 -54 119 -54 177Q-54 210 -38 223C-56 142 -10 142 -10 89V32Z",
        },
        DayVesselStyle::Measure => VesselProfile {
            w: 30.0,
            lip: 30.0,
            top: 16.0,
            base: 224.0,
            ceiling: 38.0,
            floor: 219.0,
            tick_lo: 43.0,
            tick_hi: 190.0,
            outline: "M-39 15Q-30 22 -30 32V223Q0 232 30 223V16Z",
            inner: "M-26 20V218Q0 225 26 218V20Z",
            left: "M-38 15Q-29 22 -29 32V222Q0 231 29 222V16",
            shine: "M-26 26Q-23 38 -24 49V214L-19 216V27Z",
        },
    }
}

fn inner_half_width(style: DayVesselStyle, y: f32) -> f32 {
    match style {
        DayVesselStyle::Crystal | DayVesselStyle::Walnut | DayVesselStyle::Metal => {
            let r = profile(style).w - 4.3;
            if y < 209.0 {
                r
            } else {
                (r * r - (y - 209.0).powi(2)).max(0.0).sqrt()
            }
        }
        DayVesselStyle::Vial => (23.0 + (y - 63.0).max(0.0) * 0.83).min(43.5),
        DayVesselStyle::Beaker => 51.0,
        DayVesselStyle::Cone => (18.0 + (y - 79.0).max(0.0) * 0.296).min(57.0),
        DayVesselStyle::Round => {
            if y < 177.0 {
                let mut lo = 0.0_f32;
                let mut hi = 1.0_f32;
                for _ in 0..12 {
                    let t = (lo + hi) * 0.5;
                    let b = 1.0 - t;
                    let cy = 89.0 * b.powi(3)
                        + 3.0 * 119.0 * b * b * t
                        + 3.0 * 118.0 * b * t * t
                        + 177.0 * t.powi(3);
                    if cy < y {
                        lo = t;
                    } else {
                        hi = t;
                    }
                }
                16.0 + 41.0 * hi * hi * (3.0 - 2.0 * hi)
            } else {
                let u = (1.0 - ((y - 177.0) / 59.0)).max(0.0).sqrt();
                57.0 - 34.0 * (1.0 - u).powi(2)
            }
        }
        DayVesselStyle::Measure => 26.0,
    }
}

fn col(hex: u32, alpha: f32) -> Hsla {
    rgb_alpha(hex, alpha).to_hsla()
}

fn lin_grad(x0: f32, y0: f32, x1: f32, y1: f32, stops: &[(f32, u32, f32)]) -> CanvasGradient {
    let mut g = CanvasGradient::linear(point(px(x0), px(y0)), point(px(x1), px(y1)));
    for &(pos, hex, a) in stops {
        g = g.add_color_stop(Percentage(pos), col(hex, a));
    }
    g
}

fn rad_grad(cx: f32, cy: f32, r: f32, stops: &[(f32, u32, f32)]) -> CanvasGradient {
    let mut g = CanvasGradient::radial(
        point(px(cx), px(cy)),
        px(0.0),
        point(px(cx), px(cy)),
        px(r.max(0.5)),
    );
    for &(pos, hex, a) in stops {
        g = g.add_color_stop(Percentage(pos), col(hex, a));
    }
    g
}

fn fill_ellipse(p: Painter, cx: f32, cy: f32, rx: f32, ry: f32) -> Painter {
    if rx <= 0.1 || ry <= 0.1 {
        return p;
    }
    p.begin_path()
        .ellipse(
            point(px(cx), px(cy)),
            size(px(rx), px(ry)),
            Radians(0.0),
            Radians(0.0),
            Radians(TAU),
            false,
        )
        .fill()
}

fn stroke_ellipse(p: Painter, cx: f32, cy: f32, rx: f32, ry: f32) -> Painter {
    if rx <= 0.1 || ry <= 0.1 {
        return p;
    }
    p.begin_path()
        .ellipse(
            point(px(cx), px(cy)),
            size(px(rx), px(ry)),
            Radians(0.0),
            Radians(0.0),
            Radians(TAU),
            false,
        )
        .stroke()
}

fn fill_round_rect(p: Painter, x: f32, y: f32, w: f32, h: f32, r: f32) -> Painter {
    p.begin_path()
        .round_rect(bounds(point(px(x), px(y)), size(px(w), px(h))), px(r))
        .fill()
}

fn glass_wall_grad(w: f32, dark: bool) -> CanvasGradient {
    if dark {
        lin_grad(
            -w,
            0.0,
            w,
            0.0,
            &[
                (0.00, 0x071017, 0.95),
                (0.02, 0xADC8DE, 0.92),
                (0.06, 0x8BA4B8, 0.60),
                (0.15, 0x9BB1C6, 0.44),
                (0.26, 0xE5F8FF, 0.08),
                (0.50, 0x0C1D32, 0.14),
                (0.84, 0xACDCFF, 0.28),
                (0.95, 0x5E7990, 0.66),
                (0.99, 0xA5C9E4, 0.90),
                (1.00, 0x06090D, 0.95),
            ],
        )
    } else {
        lin_grad(
            -w,
            0.0,
            w,
            0.0,
            &[
                (0.00, 0x435B6C, 0.80),
                (0.03, 0xFAFFFF, 0.95),
                (0.08, 0xE5F3FA, 0.62),
                (0.14, 0xF6FBFF, 0.80),
                (0.24, 0xECFAFF, 0.22),
                (0.50, 0xBBCDDD, 0.11),
                (0.82, 0xFFFFFF, 0.52),
                (0.94, 0x618296, 0.66),
                (0.97, 0xFBFFFF, 0.92),
                (1.00, 0x375066, 0.85),
            ],
        )
    }
}

fn rim_grad(w: f32, dark: bool) -> CanvasGradient {
    if dark {
        lin_grad(
            -w,
            0.0,
            w,
            0.0,
            &[
                (0.00, 0x395467, 1.0),
                (0.14, 0xB6D6EE, 1.0),
                (0.24, 0xF6FCFF, 1.0),
                (0.45, 0x304B61, 1.0),
                (0.78, 0xF2FAFF, 1.0),
                (1.00, 0x405C73, 1.0),
            ],
        )
    } else {
        lin_grad(
            -w,
            0.0,
            w,
            0.0,
            &[
                (0.00, 0x5D7788, 1.0),
                (0.16, 0xFFFFFF, 1.0),
                (0.43, 0xC7D7DF, 1.0),
                (0.84, 0xFFFFFF, 1.0),
                (1.00, 0x46687F, 1.0),
            ],
        )
    }
}

fn liquid_palette(
    idx: usize,
    frac: f32,
    is_today: bool,
    mode: DayVesselColorMode,
    thumb_idx: usize,
    thumb: bool,
) -> LiquidStops {
    if thumb {
        return LIQUID_PALETTES[thumb_idx % LIQUID_PALETTES.len()];
    }
    match mode {
        DayVesselColorMode::ByDay => LIQUID_PALETTES[idx % LIQUID_PALETTES.len()],
        DayVesselColorMode::ByStatus => {
            if frac >= 0.9999 {
                LIQUID_PALETTES[0] // Mint
            } else if is_today {
                LIQUID_PALETTES[4] // Orange
            } else {
                LIQUID_PALETTES[1] // Blue
            }
        }
    }
}

fn draw_rack_back(
    mut p: Painter,
    style: DayVesselStyle,
    count: usize,
    dark: bool,
    thumb: bool,
) -> Painter {
    let total_w = VESSEL_SLOT_W * count as f32;
    let steel = col(if dark { 0xBED4E8 } else { 0x547283 }, 1.0);
    let hollow = lin_grad(
        0.0,
        205.0,
        0.0,
        235.0,
        if dark {
            &[
                (0.0, 0x080D14, 1.0),
                (0.6, 0x1B262E, 1.0),
                (1.0, 0xA8C7DA, 1.0),
            ]
        } else {
            &[
                (0.0, 0x6A879A, 1.0),
                (0.6, 0xE2EDF4, 1.0),
                (1.0, 0xFFFFFF, 1.0),
            ]
        },
    );

    match style {
        DayVesselStyle::Metal => {
            let topcoat = lin_grad(
                0.0,
                205.0,
                total_w,
                205.0,
                &[
                    (0.0, 0x303D4B, 1.0),
                    (0.12, 0xA2B4C1, 1.0),
                    (0.35, 0x708491, 1.0),
                    (0.85, 0x42525F, 1.0),
                    (1.0, 0x323F4C, 1.0),
                ],
            );
            p = p.fill_style(col(0x000000, if dark { 0.55 } else { 0.28 }));
            p = fill_ellipse(p, total_w * 0.5, 254.0, total_w * 0.50, 11.0);
            p = p.fill_style(col(0x14212A, 1.0));
            p = fill_round_rect(p, 20.0, 244.0, total_w - 40.0, 12.0, 4.0);
            p = p
                .fill_style(topcoat)
                .stroke_color(col(0x566773, 1.0))
                .line_width(1.3)
                .begin_path()
                .move_to(7.0, 226.0)
                .line_to(22.0, 205.0)
                .line_to(total_w - 22.0, 205.0)
                .line_to(total_w - 7.0, 226.0)
                .close_path()
                .fill()
                .stroke();
            for i in 0..count {
                let cx = 70.0 + VESSEL_SLOT_W * i as f32;
                p = p.fill_style(steel);
                p = fill_ellipse(p, cx, 216.0, 43.0, 8.0);
                p = p.fill_style(col(0x121E26, 1.0));
                p = fill_ellipse(p, cx, 216.0, 38.0, 6.4);
            }
            p
        }
        DayVesselStyle::Crystal | DayVesselStyle::Walnut => {
            let oak = style == DayVesselStyle::Walnut;
            let y = if oak { 234.0 } else { 231.0 };
            let w = profile(style).w;
            p = p.fill_style(col(0x000000, if dark { 0.50 } else { 0.24 }));
            p = fill_ellipse(p, total_w * 0.5, 252.0, total_w * 0.50, 13.0);

            let deck = if oak {
                lin_grad(
                    0.0,
                    y - 20.0,
                    total_w,
                    y - 20.0,
                    &[
                        (0.0, 0x693519, 1.0),
                        (0.25, 0xBD8961, 1.0),
                        (0.55, 0xD89862, 1.0),
                        (1.0, 0x6B3C1C, 1.0),
                    ],
                )
            } else {
                lin_grad(
                    0.0,
                    y - 20.0,
                    0.0,
                    y,
                    if dark {
                        &[
                            (0.0, 0x121D28, 1.0),
                            (0.7, 0x576E7B, 1.0),
                            (1.0, 0xC2E6F1, 1.0),
                        ]
                    } else {
                        &[
                            (0.0, 0x7695A6, 1.0),
                            (0.65, 0xE3EDF3, 1.0),
                            (1.0, 0xFAFFFF, 1.0),
                        ]
                    },
                )
            };
            p = p
                .fill_style(deck)
                .stroke_color(if oak {
                    col(0x764324, 0.55)
                } else {
                    steel.opacity(0.40)
                })
                .line_width(1.0)
                .begin_path()
                .move_to(21.0, y - 20.0)
                .line_to(total_w - 21.0, y - 20.0)
                .line_to(total_w - 5.0, y)
                .line_to(5.0, y)
                .close_path()
                .fill()
                .stroke();

            if oak && !thumb {
                let brass = lin_grad(
                    0.0,
                    60.0,
                    20.0,
                    60.0,
                    &[
                        (0.0, 0x7C4118, 1.0),
                        (0.35, 0xFFDDA1, 1.0),
                        (0.65, 0xD38C31, 1.0),
                        (1.0, 0x6A370C, 1.0),
                    ],
                );
                let wood_bar = lin_grad(
                    0.0,
                    58.0,
                    0.0,
                    75.0,
                    &[
                        (0.0, 0x592A18, 1.0),
                        (0.25, 0xBD7A44, 1.0),
                        (0.70, 0x8E4928, 1.0),
                        (1.0, 0x552917, 1.0),
                    ],
                );
                for x in [20.0_f32, total_w - 20.0] {
                    p = p.fill_style(brass.clone());
                    p = fill_round_rect(p, x - 6.5, 62.0, 13.0, 157.0, 4.0);
                    p = fill_round_rect(p, x - 8.5, 201.0, 17.0, 18.0, 3.0);
                }
                p = p.fill_style(wood_bar);
                p = fill_round_rect(p, 6.0, 58.0, total_w - 12.0, 16.0, 4.0);
            }

            for i in 0..count {
                let cx = 70.0 + VESSEL_SLOT_W * i as f32;
                p = p.fill_style(if oak {
                    col(0x4F2817, 0.72)
                } else {
                    steel.opacity(0.65)
                });
                p = fill_ellipse(p, cx, y - 8.0, w + 7.0, 8.7);
                p = if oak {
                    p.fill_style(col(0x2B1710, 0.94))
                } else {
                    p.fill_style(hollow.clone())
                };
                p = fill_ellipse(p, cx, y - 9.0, w + 4.0, 7.6);
            }
            p
        }
        _ => p,
    }
}

fn draw_rack_front(
    mut p: Painter,
    style: DayVesselStyle,
    count: usize,
    dark: bool,
    thumb: bool,
) -> Painter {
    let total_w = VESSEL_SLOT_W * count as f32;
    match style {
        DayVesselStyle::Metal => {
            let metal = lin_grad(
                6.0,
                225.0,
                total_w - 6.0,
                225.0,
                &[
                    (0.00, 0x202C36, 1.0),
                    (0.08, 0x78838C, 1.0),
                    (0.34, 0x3F4A54, 1.0),
                    (0.62, 0x243140, 1.0),
                    (0.84, 0x4C5F70, 1.0),
                    (1.00, 0x151E24, 1.0),
                ],
            );
            p = p.fill_style(metal);
            p = fill_round_rect(p, 6.0, 225.0, total_w - 12.0, 28.0, 5.0);
            p = p.fill_style(col(0xEAF8FF, 0.82));
            p = fill_round_rect(p, 8.0, 225.0, total_w - 16.0, 1.7, 1.0);
            for i in 0..count {
                let cx = 70.0 + VESSEL_SLOT_W * i as f32;
                p = p.fill_style(col(0x07131D, 1.0));
                p = fill_round_rect(p, cx - 14.0, 235.0, 28.0, 6.0, 3.0);
                p = p.fill_style(col(0x899BA9, 1.0));
                p = fill_round_rect(p, cx - 12.5, 236.4, 25.0, 2.8, 1.4);
            }
            p
        }
        DayVesselStyle::Crystal | DayVesselStyle::Walnut => {
            let oak = style == DayVesselStyle::Walnut;
            let y = if oak { 234.0 } else { 231.0 };
            let w = profile(style).w;
            if oak && !thumb {
                let brass = lin_grad(
                    0.0,
                    65.0,
                    total_w,
                    65.0,
                    &[
                        (0.0, 0x8C4B1B, 1.0),
                        (0.25, 0xFFDDA1, 1.0),
                        (0.55, 0xD59443, 1.0),
                        (0.85, 0xFFF2B1, 1.0),
                        (1.0, 0x6A370C, 1.0),
                    ],
                );
                for i in 0..count {
                    let cx = 70.0 + VESSEL_SLOT_W * i as f32;
                    p = p
                        .fill_style(brass.clone())
                        .stroke_color(col(0x744419, 0.75))
                        .line_width(0.8)
                        .begin_path()
                        .move_to(cx - w - 4.0, 65.0)
                        .quadratic_curve_to(
                            point(px(cx), px(80.0)),
                            point(px(cx + w + 4.0), px(65.0)),
                        )
                        .line_to(cx + w + 4.0, 72.0)
                        .quadratic_curve_to(
                            point(px(cx), px(87.0)),
                            point(px(cx - w - 4.0), px(72.0)),
                        )
                        .close_path()
                        .fill()
                        .stroke();
                }
            }
            let front_fill = if oak {
                lin_grad(
                    0.0,
                    y - 1.0,
                    0.0,
                    y + 23.0,
                    &[
                        (0.00, 0x592A18, 1.0),
                        (0.18, 0xBD7A44, 1.0),
                        (0.50, 0x8E4928, 1.0),
                        (0.85, 0x753E23, 1.0),
                        (1.00, 0x552917, 1.0),
                    ],
                )
            } else if dark {
                lin_grad(
                    0.0,
                    y - 1.0,
                    0.0,
                    y + 23.0,
                    &[
                        (0.00, 0x253845, 0.85),
                        (0.12, 0xA8C4D5, 0.90),
                        (0.50, 0x5C7883, 0.42),
                        (0.90, 0xB8D5E7, 0.65),
                        (1.00, 0x354356, 0.90),
                    ],
                )
            } else {
                lin_grad(
                    0.0,
                    y - 1.0,
                    0.0,
                    y + 23.0,
                    &[
                        (0.00, 0x87A3B7, 0.88),
                        (0.10, 0xFFFFFF, 0.90),
                        (0.55, 0xD4E6EE, 0.66),
                        (0.92, 0xF9FCFF, 0.96),
                        (1.00, 0x7796AB, 0.84),
                    ],
                )
            };
            p = p.fill_style(front_fill);
            p = fill_round_rect(p, 4.0, y - 1.0, total_w - 8.0, 24.0, 4.0);
            p = p.fill_style(col(if oak { 0xFFDFA4 } else { 0xFFFFFF }, 0.85));
            p = fill_round_rect(p, 6.0, y, total_w - 12.0, 1.8, 1.0);
            if oak {
                for x in [20.0_f32, total_w - 20.0] {
                    p = p.fill_style(col(0x52270D, 1.0));
                    p = fill_ellipse(p, x, y + 11.0, 4.7, 4.7);
                    p = p.fill_style(col(0xFFDE95, 1.0));
                    p = fill_ellipse(p, x, y + 11.0, 3.6, 3.6);
                }
            }
            p
        }
        _ => p,
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_liquid(
    mut p: Painter,
    style: DayVesselStyle,
    shape: VesselProfile,
    inner_path: &Path,
    idx: usize,
    frac: f32,
    pal: LiquidStops,
    time_secs: f32,
    animated: bool,
) -> Painter {
    let f = frac.clamp(0.0, 1.0);
    if f <= 0.002 {
        return p;
    }

    let y = shape.floor - (shape.floor - shape.ceiling) * f;
    let half = inner_half_width(style, y).max(2.0);
    let h = (shape.floor - y).max(1.0);
    let amp = if animated {
        (h * 0.16).min(3.0 + half * 0.075).min(6.0)
    } else {
        0.0
    };
    let seed = idx as f32 * 2.39;
    let phase = (2.75 + 0.22 * seed.sin()) * time_secs + seed;
    let side = if idx % 3 == 2 { -1.0 } else { 1.0 };
    let depth = (h * 0.18).min(half * 0.11).min(5.2);
    let span = (shape.w + 3.0).min(half + 10.0);
    let wavelength = (half * 2.0).max(22.0);
    let samples = 18_usize;

    let mut rear_pts = Vec::with_capacity(samples + 1);
    let mut front_pts = Vec::with_capacity(samples + 1);
    for j in 0..=samples {
        let u = (2.0 * j as f32 / samples as f32) - 1.0;
        let x = span * u;
        let z = (x / half).clamp(-1.0, 1.0);
        let round = (1.0 - z * z).max(0.0).sqrt();
        let theta = 5.6 * (x / wavelength) - side * phase;
        let chop = (7.2 * (x / wavelength) + side * (2.1 * time_secs + seed * 0.7)).sin();
        let wave = amp * (0.72 * theta.sin() + 0.28 * chop);
        let rear_wave = amp * 0.55 * (2.8 * z + phase * 0.8 + 1.0).sin();
        let sky_y = y + (wave - 1.4).min(0.45 * wave + rear_wave) - depth * round * 0.75;
        let edge_y = y + wave + depth * round * 0.62;
        rear_pts.push((x, sky_y));
        front_pts.push((x, edge_y));
    }

    let body_grad = lin_grad(
        -shape.w,
        0.0,
        shape.w,
        0.0,
        &[
            (0.00, pal.c0, 1.0),
            (0.06, pal.c1, 1.0),
            (0.16, pal.c2, 1.0),
            (0.28, pal.c3, 1.0),
            (0.52, pal.c2, 1.0),
            (0.68, pal.c3, 1.0),
            (0.84, pal.c2, 1.0),
            (0.95, pal.c1, 1.0),
            (1.00, pal.c0, 1.0),
        ],
    );
    let depth_grad = lin_grad(
        0.0,
        y,
        0.0,
        shape.floor,
        &[
            (0.00, pal.c4, 0.58),
            (0.16, pal.c3, 0.06),
            (0.46, pal.c1, 0.16),
            (0.82, pal.c0, 0.42),
            (0.96, pal.c2, 0.26),
            (1.00, pal.c4, 0.72),
        ],
    );
    let surface_grad = lin_grad(
        0.0,
        y - 8.0,
        0.0,
        y + 10.0,
        &[
            (0.00, pal.c4, 0.92),
            (0.40, pal.c3, 0.88),
            (0.85, pal.c4, 0.92),
            (1.00, pal.c5, 0.95),
        ],
    );
    let caustic_grad = rad_grad(
        shape.w * 0.08,
        shape.floor - 4.0,
        shape.w * 0.85,
        &[
            (0.00, pal.c5, 0.88),
            (0.24, pal.c4, 0.75),
            (0.56, pal.c3, 0.55),
            (1.00, pal.c3, 0.0),
        ],
    );

    p = p.save().clip_path(inner_path, FillRule::NonZero);

    // Rear meniscus surface
    p = p.fill_style(surface_grad).begin_path();
    p = p.move_to(rear_pts[0].0, rear_pts[0].1);
    for &(rx, ry) in &rear_pts[1..] {
        p = p.line_to(rx, ry);
    }
    p = p
        .line_to(72.0, rear_pts[samples].1)
        .line_to(72.0, 253.0)
        .line_to(-72.0, 253.0)
        .close_path()
        .fill();

    // Main liquid volume + depth shading
    for grad in [body_grad, depth_grad] {
        p = p.fill_style(grad).begin_path();
        p = p.move_to(front_pts[0].0, front_pts[0].1);
        for &(fx, fy) in &front_pts[1..] {
            p = p.line_to(fx, fy);
        }
        p = p
            .line_to(72.0, front_pts[samples].1)
            .line_to(72.0, 253.0)
            .line_to(-72.0, 253.0)
            .close_path()
            .fill();
    }

    // Bottom caustic glow
    p = p.fill_style(caustic_grad);
    p = fill_ellipse(
        p,
        shape.w * 0.08 + half * 0.16 * phase.sin(),
        shape.floor - 3.0,
        shape.w * 0.80,
        (h * 0.55).min(20.0),
    );

    // Bright surface meniscus crest line
    p = p
        .stroke_color(col(pal.c5, 0.92))
        .line_width(1.6)
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round)
        .begin_path()
        .move_to(front_pts[0].0, front_pts[0].1);
    for &(fx, fy) in &front_pts[1..] {
        p = p.line_to(fx, fy);
    }
    p = p.stroke();

    // Subtle rear lip glow
    p = p
        .stroke_color(col(pal.c4, 0.78))
        .line_width(1.1)
        .begin_path()
        .move_to(rear_pts[0].0, rear_pts[0].1);
    for &(rx, ry) in &rear_pts[1..] {
        p = p.line_to(rx, ry);
    }
    p = p.stroke();

    // Rising translucent micro-bubbles
    if h >= 18.0 {
        for b in 0..6_usize {
            let speed = if animated {
                0.085 + 0.017 * (b % 4) as f32
            } else {
                0.0
            };
            let q = (0.13 + b as f32 * 0.379 + idx as f32 * 0.237 + time_secs * speed) % 1.0;
            let py = shape.floor - 7.0 - (h - 16.0) * q;
            let bw = inner_half_width(style, py.min(shape.floor - 1.0));
            let px_pos = (0.62 * (2.13 * b as f32 + idx as f32 * 7.0).cos()
                + 0.07 * (time_secs * 1.6 + b as f32).sin())
                * bw;
            let rad = 0.95 + (b % 3) as f32 * 0.55;
            let alpha = ((PI * q).sin() * 2.1).clamp(0.0, 0.85);
            if alpha > 0.05 {
                p = p.fill_style(col(0xFFFFFF, alpha * 0.42));
                p = fill_ellipse(p, px_pos, py, rad, rad);
                p = p.fill_style(col(0xFFFFFF, alpha * 0.90));
                p = fill_ellipse(
                    p,
                    px_pos - rad * 0.25,
                    py - rad * 0.35,
                    rad * 0.38,
                    rad * 0.26,
                );
            }
        }
    }

    p.restore()
}

fn draw_glass_details(
    mut p: Painter,
    style: DayVesselStyle,
    shape: VesselProfile,
    outline_path: &Path,
    dark: bool,
) -> Painter {
    let tube = matches!(
        style,
        DayVesselStyle::Crystal | DayVesselStyle::Walnut | DayVesselStyle::Metal
    );
    let steel = col(if dark { 0xBED4E8 } else { 0x547283 }, 1.0);
    let ink = col(if dark { 0x010914 } else { 0x253951 }, 1.0);

    // Specular left shine strip + right edge glint clipped to glass outline
    let spine = lin_grad(
        0.0,
        shape.top,
        0.0,
        shape.base,
        &[
            (0.00, 0xFFFFFF, 0.12),
            (0.06, 0xFFFFFF, 0.80),
            (0.40, 0xFFFFFF, 0.45),
            (0.86, 0xFFFFFF, 0.65),
            (1.00, 0xFFFFFF, 0.06),
        ],
    );
    p = p
        .save()
        .clip_path(outline_path, FillRule::NonZero)
        .fill_style(spine)
        .fill_svg(shape.shine);
    p = p.fill_style(col(0xFFFFFF, if dark { 0.42 } else { 0.64 }));
    p = fill_ellipse(p, shape.w * 0.72, shape.top + 105.0, shape.w * 0.065, 80.0);
    p = p.restore();

    // Graduated volumetric scale ticks
    if !matches!(style, DayVesselStyle::Vial | DayVesselStyle::Walnut) {
        let steps = match style {
            DayVesselStyle::Measure => 16_usize,
            DayVesselStyle::Round => 4_usize,
            _ => 10_usize,
        };
        let major_mod = if style == DayVesselStyle::Measure {
            4
        } else {
            3
        };
        for j in 0..=steps {
            let y = shape.tick_lo + (shape.tick_hi - shape.tick_lo) * (j as f32 / steps as f32);
            let r = inner_half_width(style, y);
            let big = j % major_mod == 0;
            let len = if big { 9.0 } else { 4.8 };
            let dx = r - if big { 12.0 } else { 7.2 };
            p = p
                .stroke_color(ink.opacity(0.45))
                .line_width(if big { 1.7 } else { 1.3 })
                .line_cap(LineCap::Round)
                .begin_path()
                .move_to(dx, y + 0.5)
                .line_to(dx + len, y)
                .stroke()
                .stroke_color(col(0xFFFFFF, 0.80))
                .line_width(if big { 1.3 } else { 0.95 })
                .begin_path()
                .move_to(dx, y)
                .line_to(dx + len, y - 0.5)
                .stroke();
        }
    }

    // Crisp rim outline & rolled glass mouth
    p = p
        .stroke_color(col(0xFFFFFF, if dark { 0.58 } else { 0.82 }))
        .line_width(1.6)
        .stroke_svg(shape.left);

    let rx = shape.lip + if tube { 6.0 } else { 4.0 };
    let ry = rx * 0.16;
    let ty = shape.top;
    p = p
        .fill_style(rim_grad(rx, dark))
        .stroke_color(steel.opacity(0.58))
        .line_width(0.9);
    p = fill_ellipse(p, 0.0, ty, rx, ry);
    p = stroke_ellipse(p, 0.0, ty, rx, ry);
    p = p.fill_style(col(if dark { 0x16222D } else { 0xCFDDE6 }, 0.88));
    p = fill_ellipse(p, 0.0, ty, (shape.lip - 1.0).max(2.0), ry * 0.62);
    p = p.stroke_color(col(0xFFFFFF, 0.86)).line_width(1.05);
    p = stroke_ellipse(p, 0.0, ty - 0.3, (rx - 1.5).max(2.0), (ry - 1.1).max(0.8));

    p
}

fn draw_weekday_band(
    mut p: Painter,
    style: DayVesselStyle,
    shape: VesselProfile,
    weekday: &str,
    dark: bool,
) -> Painter {
    let tube = matches!(
        style,
        DayVesselStyle::Crystal | DayVesselStyle::Walnut | DayVesselStyle::Metal
    );
    let print_y = shape.floor - (shape.floor - shape.ceiling) * 0.375
        + if tube || style == DayVesselStyle::Measure {
            0.0
        } else {
            2.5
        };
    let font_sz = if style == DayVesselStyle::Measure {
        17.5
    } else if tube {
        20.0
    } else {
        21.5
    };
    let a = (shape.w - 2.0).min(inner_half_width(style, print_y - 15.0) + 1.0);
    let h = font_sz * 0.67;
    let bow = a * 0.045;
    let b = if style == DayVesselStyle::Cone {
        inner_half_width(style, print_y + h) + 1.0
    } else {
        a
    };

    let frost = lin_grad(
        -a,
        0.0,
        a,
        0.0,
        if dark {
            &[
                (0.00, 0x8EB1C5, 0.66),
                (0.16, 0xE3EFF7, 0.96),
                (0.64, 0xECF7FF, 0.96),
                (1.00, 0x8CA6B8, 0.68),
            ]
        } else {
            &[
                (0.00, 0x97B4C6, 0.70),
                (0.22, 0xF9FDFF, 0.96),
                (0.64, 0xFFFFFF, 0.96),
                (1.00, 0x92ACBD, 0.66),
            ]
        },
    );

    p = p
        .save()
        .translate(0.0, print_y)
        .fill_style(frost)
        .begin_path()
        .move_to(-a, -h - bow)
        .quadratic_curve_to(point(px(0.0), px(-h + bow)), point(px(a), px(-h - bow)))
        .line_to(b, h - bow)
        .quadratic_curve_to(point(px(0.0), px(h + bow)), point(px(-b), px(h - bow)))
        .close_path()
        .fill()
        .stroke_color(col(0xFFFFFF, 0.90))
        .line_width(1.0)
        .begin_path()
        .move_to(-a, -h - bow + 0.5)
        .quadratic_curve_to(
            point(px(0.0), px(-h + bow + 0.5)),
            point(px(a), px(-h - bow + 0.5)),
        )
        .stroke()
        .stroke_color(col(0x436278, 0.54))
        .line_width(1.0)
        .begin_path()
        .move_to(-b, h - bow)
        .quadratic_curve_to(point(px(0.0), px(h + bow)), point(px(b), px(h - bow)))
        .stroke()
        .fill_color(col(0x152E43, 1.0))
        .font(if style == DayVesselStyle::Measure {
            "700 17px Segoe UI"
        } else {
            "700 20px Segoe UI"
        })
        .text_align(CanvasTextAlign::Center)
        .text_baseline(CanvasTextBaseline::Alphabetic)
        .fill_text(weekday, 0.0, font_sz * 0.34)
        .restore();
    p
}

fn draw_lid(
    mut p: Painter,
    style: DayVesselStyle,
    shape: VesselProfile,
    done: bool,
    elapsed: bool,
) -> Painter {
    if !done && !elapsed {
        return p;
    }

    let oak = style == DayVesselStyle::Walnut;
    let lid_grad = |half_w: f32| {
        if done {
            lin_grad(
                -half_w,
                0.0,
                half_w,
                0.0,
                &[
                    (0.00, 0x034537, 1.0),
                    (0.18, 0x57DABE, 1.0),
                    (0.42, 0x008664, 1.0),
                    (0.76, 0x005642, 1.0),
                    (0.94, 0x2CB490, 1.0),
                    (1.00, 0x004133, 1.0),
                ],
            )
        } else if oak {
            lin_grad(
                -half_w,
                0.0,
                half_w,
                0.0,
                &[
                    (0.00, 0x7C4118, 1.0),
                    (0.15, 0xFFDDA1, 1.0),
                    (0.50, 0xFFF2B1, 1.0),
                    (0.76, 0x874417, 1.0),
                    (1.00, 0x6A370C, 1.0),
                ],
            )
        } else {
            lin_grad(
                -half_w,
                0.0,
                half_w,
                0.0,
                &[
                    (0.00, 0x243847, 1.0),
                    (0.22, 0xB1C6D3, 1.0),
                    (0.56, 0x324455, 1.0),
                    (0.88, 0x536E80, 1.0),
                    (1.00, 0x263948, 1.0),
                ],
            )
        }
    };

    if style == DayVesselStyle::Vial {
        // Natural cork stopper + emerald or steel seal band
        let cork = lin_grad(
            -26.0,
            19.0,
            26.0,
            19.0,
            &[
                (0.00, 0x744020, 1.0),
                (0.22, 0xE5AB70, 1.0),
                (0.50, 0xCF8753, 1.0),
                (0.85, 0x995829, 1.0),
                (1.00, 0x5C3114, 1.0),
            ],
        );
        p = p
            .fill_style(cork)
            .begin_path()
            .move_to(-26.0, 19.0)
            .quadratic_curve_to(point(px(0.0), px(12.0)), point(px(26.0), px(19.0)))
            .line_to(22.0, 51.0)
            .quadratic_curve_to(point(px(0.0), px(57.0)), point(px(-22.0), px(51.0)))
            .close_path()
            .fill();
        p = p.fill_style(col(0xF4CA8D, 1.0));
        p = fill_ellipse(p, 0.0, 19.0, 26.0, 4.6);
        p = p.fill_style(col(0xDBAB75, 1.0));
        p = fill_ellipse(p, 0.0, 19.0, 23.0, 3.2);
        // Collar seal band
        p = p
            .fill_style(lid_grad(24.0))
            .begin_path()
            .move_to(-23.5, 39.0)
            .quadratic_curve_to(point(px(0.0), px(46.0)), point(px(23.5), px(39.0)))
            .line_to(23.5, 44.0)
            .quadratic_curve_to(point(px(0.0), px(51.0)), point(px(-23.5), px(44.0)))
            .close_path()
            .fill();
        return p;
    }

    let flat = !matches!(
        style,
        DayVesselStyle::Crystal | DayVesselStyle::Walnut | DayVesselStyle::Metal
    );
    let spout = matches!(style, DayVesselStyle::Beaker | DayVesselStyle::Measure);
    let a = shape.lip
        + if spout {
            11.0
        } else if flat {
            6.0
        } else {
            7.0
        };
    let ry = (a * 0.125).min(7.0);
    let ty = (shape.top - if flat { 14.0 } else { 11.0 }).max(ry + 2.0);
    let end = shape.top + if flat { 5.0 } else { 8.0 };

    // Drop shadow beneath cap
    p = p.fill_style(col(0x071F2F, 0.36));
    p = fill_ellipse(p, 0.0, end + 1.0, a - 1.0, ry + 1.0);

    // Cap cylindrical shell
    p = p
        .fill_style(lid_grad(a))
        .stroke_color(col(0x193549, 0.56))
        .line_width(0.85)
        .begin_path()
        .move_to(-a, ty)
        .line_to(a, ty)
        .line_to(a, end)
        .bezier_curve_to(
            point(px(a), px(end + ry * 1.32)),
            point(px(-a), px(end + ry * 1.32)),
            point(px(-a), px(end)),
        )
        .close_path()
        .fill()
        .stroke();

    // Knurled vertical grip grooves
    let teeth = (a * 0.42).round().max(8.0) as usize;
    for j in 1..teeth {
        let ang = PI * j as f32 / teeth as f32;
        let gx = a * ang.cos();
        let gy = ty + 1.5 + ry * ang.sin();
        let gh = (end - ty - 5.5).max(3.0);
        p = p
            .stroke_color(col(0x071D29, 0.38))
            .line_width(1.0)
            .begin_path()
            .move_to(gx, gy)
            .line_to(gx, gy + gh)
            .stroke()
            .stroke_color(col(0xFFFFFF, 0.46))
            .line_width(0.65)
            .begin_path()
            .move_to(gx + 0.85, gy)
            .line_to(gx + 0.85, gy + gh)
            .stroke();
    }

    // Cap top face + bright highlight ring
    let face_col = if done {
        col(0x18A881, 1.0)
    } else if oak {
        col(0xD69748, 1.0)
    } else {
        col(0x6C8190, 1.0)
    };
    p = p.fill_style(lid_grad(a));
    p = fill_ellipse(p, 0.0, ty, a, ry);
    p = p
        .fill_style(face_col)
        .stroke_color(col(0xF0FCFF, 0.78))
        .line_width(0.85);
    p = fill_ellipse(p, 0.0, ty - 0.15, (a - 1.8).max(2.0), (ry - 0.7).max(0.8));
    p = stroke_ellipse(p, 0.0, ty - 0.15, (a - 1.8).max(2.0), (ry - 0.7).max(0.8));
    p
}

/// Paints a complete row of Day Vessels V2 (or a single thumbnail when `items.len() == 1`)
/// scaled cleanly inside `width_px x height_px`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_day_vessels(
    style: DayVesselStyle,
    dark: bool,
    color_mode: DayVesselColorMode,
    items: &[DayVesselData],
    time_secs: f32,
    animated: bool,
    width_px: f32,
    height_px: f32,
    thumb: bool,
    thumb_color_idx: usize,
) -> Painter {
    let count = items.len().max(1);
    let logical_w = VESSEL_SLOT_W * count as f32;
    let logical_h = VESSEL_STAGE_H;
    let sx = width_px.max(1.0) / logical_w;
    let sy = height_px.max(1.0) / logical_h;
    let scale = sx.min(sy);
    let ox = (width_px - logical_w * scale) * 0.5;
    let oy = (height_px - logical_h * scale) * 0.5;

    let shape = profile(style);
    let outline_path = svg_path(shape.outline);
    let inner_path = svg_path(shape.inner);
    let tube = matches!(
        style,
        DayVesselStyle::Crystal | DayVesselStyle::Walnut | DayVesselStyle::Metal
    );
    let steel = col(if dark { 0xBED4E8 } else { 0x547283 }, 1.0);

    let mut p = Painter::new()
        .save()
        .translate(ox, oy)
        .scale(scale, scale)
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round);

    p = draw_rack_back(p, style, count, dark, thumb);

    for (idx, item) in items.iter().enumerate() {
        let cx = 70.0 + VESSEL_SLOT_W * idx as f32;
        let frac = item.fraction.clamp(0.0, 1.0);
        let pal = liquid_palette(idx, frac, item.is_today, color_mode, thumb_color_idx, thumb);

        p = p.save().translate(cx, 0.0);

        // Ground shadow & bottom colored cast glow
        if !tube {
            p = p.fill_style(col(0x000000, if dark { 0.55 } else { 0.25 }));
            p = fill_ellipse(p, 2.0, 246.0, shape.w * 1.28, 10.0);
        }
        if frac > 0.002 {
            let cast_y = if tube { 232.0 } else { 246.0 };
            let cast_rx = shape.w * if tube { 1.75 } else { 1.18 };
            let cast_ry = if tube { 19.0 } else { 10.0 };
            let cast_grad = rad_grad(
                shape.w * 0.12,
                cast_y,
                cast_rx,
                &[
                    (0.00, pal.c2, 0.65),
                    (0.45, pal.c3, 0.30),
                    (1.00, pal.c3, 0.0),
                ],
            );
            p = p.fill_style(cast_grad);
            p = fill_ellipse(p, shape.w * 0.12, cast_y, cast_rx, cast_ry);
        }

        // Hexagonal base foot for graduated Cylinders
        if style == DayVesselStyle::Measure {
            p = p
                .fill_style(rim_grad(48.0, dark))
                .stroke_color(steel)
                .line_width(1.0)
                .fill_svg("M-48 230L-30 220H30L48 230V237L30 247H-30L-48 237Z")
                .stroke_svg("M-48 230L-30 220H30L48 230V237L30 247H-30L-48 237Z")
                .fill_color(col(if dark { 0x4E6476 } else { 0xDDE8F0 }, 0.92))
                .stroke_color(col(0xFFFFFF, 0.85))
                .line_width(1.1)
                .fill_svg("M-48 230L-30 220H30L48 230L30 241H-30Z")
                .stroke_svg("M-48 230L-30 220H30L48 230L30 241H-30Z");
        }

        // Rear glass wall
        p = p
            .fill_style(glass_wall_grad(shape.w, dark))
            .stroke_color(steel.opacity(0.86))
            .line_width(1.2)
            .fill_path(&outline_path, FillRule::NonZero)
            .stroke_path(&outline_path);

        // Animated liquid + caustics + bubbles inside vessel
        p = draw_liquid(
            p,
            style,
            shape,
            &inner_path,
            idx,
            frac,
            pal,
            time_secs,
            animated,
        );

        // Front glass specular reflection, ticks, rolled rim
        p = draw_glass_details(p, style, shape, &outline_path, dark);

        // Frosted weekday band (omitted on tiny Settings thumbnails)
        if !thumb && !item.weekday.is_empty() {
            p = draw_weekday_band(p, style, shape, item.weekday, dark);
        }

        // Smart sealing lid (Emerald Done at 100%, Metal/Brass/Cork on elapsed past days)
        p = draw_lid(p, style, shape, frac >= 0.9999, item.is_past);

        p = p.restore();
    }

    p = draw_rack_front(p, style, count, dark, thumb);
    p.restore()
}
