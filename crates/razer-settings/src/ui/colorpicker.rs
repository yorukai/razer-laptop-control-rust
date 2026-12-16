//! The Synapse color field: a swatch that opens a palette, custom slots and a "new color" picker.

use ferroui_base::layout::{HorizontalAlignment, Orientation, VerticalAlignment};
use ferroui_controls::PlacementMode;
use ferroui_view::prelude::*;

use super::theme::*;
use super::widgets::*;
use super::Ctx;
use crate::daemon;
use crate::settings::CUSTOM_COLOR_SLOTS;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ColorTarget {
    Keyboard1,
    Keyboard2,
    Pad,
    Accent,
}

impl ColorTarget {
    fn get(self, ctx: &Ctx) -> [u8; 3] {
        if self == ColorTarget::Accent {
            return ctx.settings.get().accent;
        }
        let store = ctx.store.get();
        let profile = store.active_profile();
        match self {
            ColorTarget::Keyboard1 => profile.keyboard.color1,
            ColorTarget::Keyboard2 => profile.keyboard.color2,
            ColorTarget::Pad => profile.cooling_pad.color,
            ColorTarget::Accent => unreachable!(),
        }
    }

    fn set(self, ctx: &Ctx, color: [u8; 3]) {
        match self {
            ColorTarget::Accent => {
                super::theme::set_accent(color);
                ctx.settings.update(|s| {
                    s.accent = color;
                    let _ = s.save();
                });
            }
            ColorTarget::Keyboard1 => {
                ctx.edit(|p| p.keyboard.color1 = color, |p| p.keyboard.apply())
            }
            ColorTarget::Keyboard2 => {
                ctx.edit(|p| p.keyboard.color2 = color, |p| p.keyboard.apply())
            }
            ColorTarget::Pad => ctx.edit(
                |p| p.cooling_pad.color = color,
                |p| {
                    daemon::set_cooling_pad_effect(
                        &p.cooling_pad.effect,
                        p.cooling_pad.effect_params(),
                    )
                },
            ),
        }
    }
}

pub fn hsv_to_rgb(h: f64, s: f64, v: f64) -> [u8; 3] {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8,
    ]
}

pub fn rgb_to_hsv(rgb: [u8; 3]) -> (f64, f64, f64) {
    let [r, g, b] = rgb.map(|c| f64::from(c) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

/// 8 columns by 5 rows: the first column is greys, the others hues from pastel to dark.
fn palette() -> Vec<[u8; 3]> {
    let hues = [0.0, 30.0, 55.0, 125.0, 180.0, 220.0, 300.0];
    let greys = [
        [255, 255, 255],
        [200, 200, 200],
        [140, 140, 140],
        [85, 85, 85],
        [40, 40, 40],
    ];
    let rows = [
        (0.22, 1.0),
        (0.55, 1.0),
        (1.0, 1.0),
        (1.0, 0.65),
        (1.0, 0.35),
    ];
    let mut colors = Vec::new();
    for (row, (s, v)) in rows.iter().enumerate() {
        colors.push(greys[row]);
        colors.extend(hues.iter().map(|h| hsv_to_rgb(*h, *s, *v)));
    }
    colors
}

fn swatch(color: [u8; 3], selected: bool, on_click: impl Fn() + 'static) -> Element {
    let fill = hex(color);
    rsx! {
        Border { background: fill.as_str(), border_brush: if selected { "#FFFFFF" } else { TRANSPARENT }, border_thickness: 2.0, width: 30.0, height: 30.0, margin: 4.0,
            cursor: hand(), on_tapped: move |_| on_click(),
            if selected {
                Border { width: 8.0, height: 8.0, corner_radius: 4.0, border_brush: "#FFFFFF", border_thickness: 2.0,
                    horizontal_alignment: HorizontalAlignment::Center, vertical_alignment: VerticalAlignment::Center }
            }
        }
    }
}

const SQUARE_W: f64 = 304.0;
const SQUARE_H: f64 = 170.0;
const HIT_COLS: usize = 32;
const HIT_ROWS: usize = 17;

#[component(rerender)]
pub fn ColorField(target: ColorTarget, enabled: bool) -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let open = use_signal(|| std::env::var("RAZER_OPEN_PICKER").is_ok_and(|v| !v.is_empty()));
    let creating = use_signal(|| false);
    let hue = use_signal(|| 120.0_f64);
    let sat = use_signal(|| 1.0_f64);
    let val = use_signal(|| 1.0_f64);
    let hex_draft = use_signal(String::new);

    let current = target.get(&ctx);
    let current_hex = hex(current);

    let content = if creating.get() {
        let (h, s, v) = (hue.get(), sat.get(), val.get());
        let rgb = hsv_to_rgb(h, s, v);
        let preview = hex(rgb);
        let hit: Vec<Element> = (0..HIT_ROWS)
            .flat_map(|row| (0..HIT_COLS).map(move |col| (row, col)))
            .map(|(row, col)| {
                let ch = (col as f64 + 0.5) / HIT_COLS as f64 * 360.0;
                let cs = 1.0 - (row as f64 + 0.5) / HIT_ROWS as f64;
                rsx! {
                    Border { key: row * HIT_COLS + col, Grid.row: row as i32, Grid.column: col as i32, background: TRANSPARENT,
                        cursor: hand(), on_tapped: move |_| { hue.set(ch); sat.set(cs); hex_draft.set(hex(hsv_to_rgb(ch, cs, val.get_untracked()))); } }
                }
            })
            .collect();
        let columns = vec!["*"; HIT_COLS].join(",");
        let rows = vec!["*"; HIT_ROWS].join(",");
        let [r, g, b] = rgb;
        let save_ctx = ctx.clone();
        let (marker_x, marker_y) = (h / 360.0 * SQUARE_W, (1.0 - s) * SQUARE_H);
        let hue_stops: Vec<(f64, &str)> = vec![
            (0.0, "#FF0000"),
            (1.0 / 6.0, "#FFFF00"),
            (2.0 / 6.0, "#00FF00"),
            (3.0 / 6.0, "#00FFFF"),
            (4.0 / 6.0, "#0000FF"),
            (5.0 / 6.0, "#FF00FF"),
            (1.0, "#FF0000"),
        ];
        let shade = hex(hsv_to_rgb(h, 1.0, 1.0));
        let channel = |label: &str, value: String| {
            rsx! {
                StackPanel { spacing: 4.0,
                    Border { background: FIELD, border_brush: BORDER, border_thickness: 1.0, padding: (10.0, 6.0), min_width: 56.0,
                        TextBlock { text: value, foreground: TEXT, horizontal_alignment: HorizontalAlignment::Center } }
                    TextBlock { text: label, foreground: TEXT_DIM, font_size: 12.0, horizontal_alignment: HorizontalAlignment::Center }
                }
            }
        };
        rsx! {
            StackPanel { spacing: 12.0, width: SQUARE_W,
                Canvas { width: SQUARE_W, height: SQUARE_H,
                    Border { width: SQUARE_W, height: SQUARE_H, background: gradient(&hue_stops, false) }
                    Border { width: SQUARE_W, height: SQUARE_H, background: gradient(&[(0.0, "#00FFFFFF"), (1.0, "#FFFFFFFF")], true) }
                    Grid { width: SQUARE_W, height: SQUARE_H, column_definitions: columns.as_str(), row_definitions: rows.as_str(),
                        {hit}
                    }
                    Ellipse { Canvas.left: marker_x - 8.0, Canvas.top: marker_y - 8.0, width: 16.0, height: 16.0, stroke: "#FFFFFF", stroke_thickness: 2.0, fill: shade.as_str(), is_hit_test_visible: false }
                }
                Grid { column_definitions: "Auto,*", column_spacing: 12.0,
                    Border { background: preview.as_str(), width: 40.0, height: 40.0, border_brush: BORDER, border_thickness: 1.0 }
                    Border { Grid.column: 1, vertical_alignment: VerticalAlignment::Center, {int_slider((v * 100.0).round() as i32, 0, 100, 1, true, move |value| {
                        let next = f64::from(value) / 100.0;
                        if (next - val.get_untracked()).abs() > 0.004 {
                            val.set(next);
                            hex_draft.set(hex(hsv_to_rgb(hue.get_untracked(), sat.get_untracked(), next)));
                        }
                    })} }
                }
                StackPanel { orientation: Orientation::Horizontal, spacing: 10.0,
                    StackPanel { spacing: 4.0,
                        TextBox { min_width: 110.0, text: hex_draft.two_way() }
                        TextBlock { text: "HEX", foreground: TEXT_DIM, font_size: 12.0, horizontal_alignment: HorizontalAlignment::Center }
                    }
                    {channel("R", r.to_string())}
                    {channel("G", g.to_string())}
                    {channel("B", b.to_string())}
                }
                StackPanel { orientation: Orientation::Horizontal, spacing: 12.0, horizontal_alignment: HorizontalAlignment::Right,
                    {flat_button("Cancel", false, true, move || creating.set(false))}
                    {flat_button("Save", true, true, move || {
                        let picked = parse_hex(&hex_draft.get_untracked()).unwrap_or(rgb);
                        // Close first: the updates below rebuild the page and dispose this component's signals.
                        creating.set(false);
                        save_ctx.settings.update(|s| {
                            s.custom_colors.retain(|c| *c != picked);
                            s.custom_colors.insert(0, picked);
                            s.custom_colors.truncate(CUSTOM_COLOR_SLOTS);
                            let _ = s.save();
                        });
                        target.set(&save_ctx, picked);
                    })}
                }
            }
        }
    } else {
        let swatches: Vec<Element> = palette()
            .iter()
            .enumerate()
            .map(|(i, color)| {
                let (color, ctx) = (*color, ctx.clone());
                rsx! { Border { key: i, Grid.row: (i / 8) as i32, Grid.column: (i % 8) as i32, {swatch(color, color == current, move || target.set(&ctx, color))} } }
            })
            .collect();
        let custom = ctx.settings.get().custom_colors.clone();
        let slots: Vec<Element> = (0..CUSTOM_COLOR_SLOTS)
            .map(|i| {
                let ctx = ctx.clone();
                let cell = match custom.get(i).copied() {
                    Some(color) => swatch(color, color == current, move || target.set(&ctx, color)),
                    None => rsx! {
                        Border { background: "#1A1A1A", border_brush: "#555555", border_thickness: 1.0, width: 30.0, height: 30.0, margin: 4.0,
                            cursor: hand(), on_tapped: move |_| {
                                let (h, s, v) = rgb_to_hsv(current);
                                hue.set(h); sat.set(s); val.set(v);
                                hex_draft.set(hex(current));
                                creating.set(true);
                            },
                            TextBlock { text: "+", foreground: TEXT_DIM, font_size: 18.0, horizontal_alignment: HorizontalAlignment::Center, vertical_alignment: VerticalAlignment::Center }
                        }
                    },
                };
                rsx! { Border { key: i, Grid.row: (i / 7) as i32, Grid.column: (i % 7) as i32, {cell} } }
            })
            .collect();
        rsx! {
            StackPanel { spacing: 12.0,
                Grid { column_definitions: "Auto,Auto,Auto,Auto,Auto,Auto,Auto,Auto", row_definitions: "Auto,Auto,Auto,Auto,Auto",
                    {swatches}
                }
                {body_text("Color")}
                Grid { column_definitions: "Auto,Auto,Auto,Auto,Auto,Auto,Auto", row_definitions: "Auto,Auto",
                    {slots}
                }
            }
        }
    };

    rsx! {
        Grid { horizontal_alignment: HorizontalAlignment::Left,
            Border { class: "hoverable", background: TRANSPARENT, border_thickness: 1.0, padding: 3.0, cursor: hand(), on_tapped: move |_| if enabled { open.update(|o| *o = !*o) },
                StackPanel { orientation: Orientation::Horizontal, spacing: 12.0, background: TRANSPARENT,
                    if enabled {
                        Border { background: current_hex.as_str(), width: 22.0, height: 22.0 }
                    } else {
                        Border { background: "#FFFFFF", width: 22.0, height: 22.0,
                            TextBlock { text: "╱", foreground: "#E03030", font_size: 24.0, horizontal_alignment: HorizontalAlignment::Center, vertical_alignment: VerticalAlignment::Center }
                        }
                    }
                    Border { margin: (0.0, 0.0, 6.0, 0.0), vertical_alignment: VerticalAlignment::Center, {super::icons::icon(&super::icons::chevron_up(), "#9A9A9A", 12.0)} }
                }
            }
            Popup { placement: PlacementMode::Top, is_open: open.two_way(), is_light_dismiss_enabled: true,
                Border { background: "#1A1A1A", border_brush: "#555555", border_thickness: 1.0, padding: 12.0, {content} }
            }
        }
    }
}
