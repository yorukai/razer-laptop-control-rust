//! Reusable Synapse-style building blocks.

use std::rc::Rc;

use ferroui_base::layout::{HorizontalAlignment, Orientation, VerticalAlignment};
use ferroui_base::media::FontWeight;
use ferroui_controls::primitives::{RangeBase, ToggleButton};
use ferroui_controls::{PlacementMode, Slider, ToggleSwitch};
use ferroui_view::prelude::*;

use super::theme::*;

/// Green section heading ("PERFORMANCE MODES").
pub fn section_title(text: &str) -> Element {
    rsx! { TextBlock { text: text.to_uppercase(), font_size: 17.0, foreground: accent(), vertical_alignment: VerticalAlignment::Center } }
}

pub fn dim_text(text: impl Into<String>, size: f64) -> Element {
    rsx! { TextBlock { text: text.into(), font_size: size, foreground: TEXT_DIM, text_wrapping: ferroui_base::media::TextWrapping::Wrap } }
}

pub fn body_text(text: impl Into<String>) -> Element {
    rsx! { TextBlock { text: text.into(), font_size: 15.0, foreground: TEXT, text_wrapping: ferroui_base::media::TextWrapping::Wrap } }
}

/// The near-black rounded card every page puts its content on. A non-empty `tip` adds the
/// round "?" in the top-right corner that shows it as a tooltip.
#[component]
pub fn Card(width: f64, tip: &'static str, children: Element) -> Element {
    rsx! {
        Border { background: CARD, corner_radius: 4.0, width: width, margin: (0.0, 0.0, 0.0, 16.0), horizontal_alignment: HorizontalAlignment::Center, vertical_alignment: VerticalAlignment::Top,
            Grid {
                Border { padding: (36.0, 30.0),
                    StackPanel { {children} }
                }
                if !tip.is_empty() {
                    {help_icon(tip)}
                }
            }
        }
    }
}

/// The "?" badge of a card; hovering it shows `tip`.
fn help_icon(tip: &'static str) -> Element {
    rsx! {
        Border { horizontal_alignment: HorizontalAlignment::Right, vertical_alignment: VerticalAlignment::Top, margin: (0.0, 10.0, 12.0, 0.0), background: TRANSPARENT,
            ToolTip.tip: Some(Rc::new(tip.to_string()) as ferroui_base::BoxedValue),
            ToolTip.show_delay: 0, ToolTip.placement: PlacementMode::BottomEdgeAlignedRight,
            ToolTip.vertical_offset: 4.0,
            {super::icons::icon(&super::icons::help(), "#9A9A9A", 16.0)}
        }
    }
}

/// A key cap such as the "FN" and "P" of the shortcut hint.
pub fn key_cap(label: &str) -> Element {
    rsx! {
        Border { background: FIELD, border_brush: BORDER, border_thickness: 1.0, min_width: 46.0, padding: (10.0, 5.0),
            TextBlock { text: label, horizontal_alignment: HorizontalAlignment::Center, foreground: TEXT, font_size: 14.0 }
        }
    }
}

pub fn key_hint(first: &str, second: &str) -> Element {
    rsx! {
        StackPanel { orientation: Orientation::Horizontal, spacing: 8.0, vertical_alignment: VerticalAlignment::Center,
            {key_cap(first)}
            TextBlock { text: "+", vertical_alignment: VerticalAlignment::Center, foreground: TEXT }
            {key_cap(second)}
        }
    }
}

/// A heading with an optional key shortcut hint on the right.
pub fn heading_with_hint(title: &str, hint: Option<(&str, &str)>) -> Element {
    rsx! {
        Grid { column_definitions: "*,Auto",
            {section_title(title)}
            if let Some((first, second)) = hint {
                Border { Grid.column: 1, {key_hint(first, second)} }
            }
        }
    }
}

/// A pill of options, one of them filled green ("Low | Medium | High").
pub fn segmented(
    options: &[&str],
    selected: usize,
    on_select: impl Fn(usize) + 'static,
) -> Element {
    let on_select = Rc::new(on_select);
    let items: Vec<Element> = options
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let on_select = on_select.clone();
            let on = index == selected;
            rsx! {
                Border { key: index, background: if on { accent() } else { TRANSPARENT }, corner_radius: 14.0, padding: (14.0, 5.0), cursor: hand(), on_tapped: move |_| on_select(index),
                    TextBlock { text: *label, font_size: 14.0, foreground: if on { "#000000" } else { TEXT } }
                }
            }
        })
        .collect();
    rsx! {
        Border { class: "hoverable", border_thickness: 1.0, corner_radius: 16.0, padding: 2.0, horizontal_alignment: HorizontalAlignment::Left,
            StackPanel { orientation: Orientation::Horizontal, spacing: 6.0,
                {items}
            }
        }
    }
}

/// A pill of icon-only options.
pub fn icon_segmented(
    icons: ([String; 2], f64),
    selected: usize,
    on_select: impl Fn(usize) + 'static,
) -> Element {
    let on_select = Rc::new(on_select);
    let (icons, icon_size) = icons;
    let items: Vec<Element> = icons
        .iter()
        .enumerate()
        .map(|(index, path)| {
            let on_select = on_select.clone();
            let on = index == selected;
            rsx! {
                Border { key: index, background: if on { accent() } else { TRANSPARENT }, corner_radius: 13.0, padding: (14.0, 3.0), cursor: hand(), on_tapped: move |_| on_select(index),
                    {super::icons::icon(path, if on { "#000000" } else { TEXT }, icon_size)}
                }
            }
        })
        .collect();
    rsx! {
        Border { class: "hoverable", border_thickness: 1.0, corner_radius: 16.0, padding: 2.0, horizontal_alignment: HorizontalAlignment::Left,
            StackPanel { orientation: Orientation::Horizontal, spacing: 6.0,
                {items}
            }
        }
    }
}

/// Like `segmented`, but with equal fixed-width options filling a fixed total width.
pub fn segmented_fill(
    options: &[&str],
    selected: usize,
    width: f64,
    on_select: impl Fn(usize) + 'static,
) -> Element {
    let on_select = Rc::new(on_select);
    let item_width = (width - 8.0) / options.len() as f64;
    let items: Vec<Element> = options
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let on_select = on_select.clone();
            let on = index == selected;
            rsx! {
                Border { key: index, width: item_width, background: if on { accent() } else { TRANSPARENT }, corner_radius: 14.0, padding: (0.0, 5.0), cursor: hand(), on_tapped: move |_| on_select(index),
                    TextBlock { text: *label, font_size: 14.0, foreground: if on { "#000000" } else { TEXT }, horizontal_alignment: HorizontalAlignment::Center }
                }
            }
        })
        .collect();
    rsx! {
        Border { class: "hoverable", border_thickness: 1.0, corner_radius: 18.0, padding: 3.0, width: width, horizontal_alignment: HorizontalAlignment::Left,
            StackPanel { orientation: Orientation::Horizontal,
                {items}
            }
        }
    }
}

/// A switch bound to a plain value, reporting user changes.
pub fn switch(checked: bool, enabled: bool, on_change: impl Fn(bool) + 'static) -> Element {
    rsx! {
        ToggleSwitch { is_checked: checked, on_content: "", off_content: "", is_enabled: enabled,
            on_changed(ToggleButton::is_checked_property(), move |v: &Option<bool>| on_change(v.unwrap_or(false)))
        }
    }
}

/// A green heading followed by a switch ("FAN CONTROL (on)").
pub fn toggle_title(
    title: &str,
    checked: bool,
    enabled: bool,
    on_change: impl Fn(bool) + 'static,
) -> Element {
    rsx! {
        StackPanel { orientation: Orientation::Horizontal, spacing: 14.0,
            {section_title(title)}
            {switch(checked, enabled, on_change)}
        }
    }
}

pub fn checkbox(
    label: &str,
    note: Option<&str>,
    checked: bool,
    on_change: impl Fn(bool) + 'static,
) -> Element {
    rsx! {
        Grid { column_definitions: "Auto,*", margin: (0.0, 6.0, 0.0, 6.0), background: TRANSPARENT, cursor: hand(), on_tapped: move |_| on_change(!checked),
            Border { class: "hoverable", width: 22.0, height: 22.0, corner_radius: 2.0, background: if checked { accent() } else { FIELD }, border_thickness: 1.0,
                vertical_alignment: VerticalAlignment::Top, margin: (0.0, 0.0, 12.0, 0.0),
                TextBlock { text: "✓", foreground: if checked { "#000000" } else { TRANSPARENT }, font_size: 16.0, horizontal_alignment: HorizontalAlignment::Center, vertical_alignment: VerticalAlignment::Center }
            }
            StackPanel { Grid.column: 1,
                {body_text(label)}
                if let Some(note) = note { {dim_text(note, 13.0)} }
            }
        }
    }
}

/// A text tab. The selected one is open at the bottom, so it joins the card below the line.
pub fn tab(label: &str, selected: bool, on_click: impl Fn() + 'static) -> Element {
    rsx! {
        Border { background: if selected { CARD } else { BACKGROUND }, border_brush: BORDER,
            border_thickness: if selected { (1.0, 1.0, 1.0, 0.0) } else { (1.0, 1.0, 1.0, 1.0) },
            padding: if selected { (16.0, 9.0, 16.0, 10.0) } else { (16.0, 9.0, 16.0, 9.0) },
            cursor: hand(), on_tapped: move |_| on_click(),
            TextBlock { text: label, foreground: if selected { accent() } else { TEXT }, font_size: 15.0 }
        }
    }
}

/// Tabs sitting on a one pixel line that the selected tab covers.
fn tab_strip(tabs: Element) -> Element {
    rsx! {
        Grid { margin: (0.0, 18.0, 0.0, 18.0),
            Border { height: 1.0, background: BORDER, vertical_alignment: VerticalAlignment::Bottom }
            {tabs}
        }
    }
}

/// Plugged in / on battery tabs with a chain button that merges them into one.
pub fn linked_ac_tabs(
    plugged: bool,
    linked: bool,
    on_select: impl Fn(bool) + 'static,
    on_link: impl Fn() + 'static,
) -> Element {
    let on_select = Rc::new(on_select);
    let (a, b) = (on_select.clone(), on_select);
    let glyph = if linked {
        super::icons::link_btn()
    } else {
        super::icons::unlink_btn()
    };
    tab_strip(rsx! {
        Grid { column_definitions: "Auto,*",
            StackPanel { orientation: Orientation::Horizontal,
                if linked {
                    {tab("Plugged In + On Battery", true, || {})}
                } else {
                    {tab("Plugged In", plugged, move || a(true))}
                    {tab("On Battery", !plugged, move || b(false))}
                }
            }
            Border { Grid.column: 1, horizontal_alignment: HorizontalAlignment::Left, vertical_alignment: VerticalAlignment::Center,
                LinkButton { glyph: glyph, on_click: Rc::new(on_link) as Rc<dyn Fn()> }
            }
        }
    })
}

/// Plugged in / on battery tabs above a thin line.
pub fn ac_tabs(plugged: bool, on_select: impl Fn(bool) + 'static) -> Element {
    let on_select = Rc::new(on_select);
    let (a, b) = (on_select.clone(), on_select);
    tab_strip(rsx! {
        StackPanel { orientation: Orientation::Horizontal,
            {tab("Plugged In", plugged, move || a(true))}
            {tab("On Battery", !plugged, move || b(false))}
        }
    })
}

/// A selectable card with a glyph above a label (Balanced, Silent, ...).
pub fn mode_card(
    label: &str,
    glyph: &str,
    selected: bool,
    on_click: impl Fn() + 'static,
) -> Element {
    let ring = if selected { accent() } else { TEXT };
    rsx! {
        Border { key: label, background: if selected { CARD_SELECTED } else { CARD }, border_brush: if selected { accent() } else { BORDER }, border_thickness: 1.0, min_height: 90.0, margin: 0.0,
            cursor: hand(), on_tapped: move |_| on_click(),
            StackPanel { spacing: 6.0, vertical_alignment: VerticalAlignment::Center, horizontal_alignment: HorizontalAlignment::Center,
                {super::icons::icon(glyph, ring, 36.0)}
                TextBlock { text: label, font_size: 16.0, foreground: TEXT, horizontal_alignment: HorizontalAlignment::Center }
            }
        }
    }
}

/// A radio option with a description.
pub fn radio(label: &str, note: &str, selected: bool, on_select: impl Fn() + 'static) -> Element {
    rsx! {
        Grid { column_definitions: "Auto,*", margin: (0.0, 8.0, 0.0, 8.0), background: TRANSPARENT, cursor: hand(), on_tapped: move |_| on_select(),
            Border { width: 22.0, height: 22.0, corner_radius: 11.0, border_brush: if selected { accent() } else { TEXT_DIM }, border_thickness: 2.0,
                vertical_alignment: VerticalAlignment::Center, margin: (0.0, 0.0, 14.0, 0.0),
                if selected {
                    Border { width: 10.0, height: 10.0, corner_radius: 5.0, background: accent(), horizontal_alignment: HorizontalAlignment::Center, vertical_alignment: VerticalAlignment::Center }
                }
            }
            StackPanel { Grid.column: 1,
                {body_text(label)}
                {dim_text(note, 13.0)}
            }
        }
    }
}

/// LOW / HIGH captions with fan icons under a fan slider.
pub fn fan_slider_legend() -> Element {
    let (low, high) = ("#F25C2A", "#1E90FF");
    rsx! {
        Grid { column_definitions: "Auto,*,Auto", width: FAN_SLIDER_WIDTH, horizontal_alignment: HorizontalAlignment::Left,
            StackPanel { orientation: Orientation::Horizontal, spacing: 8.0,
                {super::icons::solid_icon(&super::icons::fan(), low, 22.0)}
                TextBlock { text: "LOW", foreground: low, font_size: 14.0, vertical_alignment: VerticalAlignment::Center }
            }
            StackPanel { Grid.column: 2, orientation: Orientation::Horizontal, spacing: 8.0,
                TextBlock { text: "HIGH", foreground: high, font_size: 14.0, vertical_alignment: VerticalAlignment::Center }
                {super::icons::solid_icon_sized(&super::icons::fan_waves(), high, 35.0, 21.0)}
            }
        }
    }
}

/// The wide HyperBoost card with its description.
pub fn hyperboost_card(selected: bool, on_click: impl Fn() + 'static) -> Element {
    let ring = if selected { accent() } else { TEXT };
    rsx! {
        Border { background: if selected { CARD_SELECTED } else { CARD }, border_brush: if selected { accent() } else { BORDER }, border_thickness: 1.0, min_height: 90.0,
            cursor: hand(), on_tapped: move |_| on_click(),
            Grid { column_definitions: "150,*", margin: (0.0, 14.0, 16.0, 14.0),
                StackPanel { spacing: 6.0, vertical_alignment: VerticalAlignment::Center, horizontal_alignment: HorizontalAlignment::Center,
                    {super::icons::icon(&super::icons::snowflake(), ring, 36.0)}
                    TextBlock { text: "HyperBoost", font_size: 16.0, foreground: TEXT, horizontal_alignment: HorizontalAlignment::Center }
                }
                TextBlock { Grid.column: 1, text: "HyperBoost elevates system power limits beyond factory settings, utilizing advanced cooling technologies to enhance performance.",
                    font_size: 14.0, foreground: TEXT, vertical_alignment: VerticalAlignment::Center, text_wrapping: ferroui_base::media::TextWrapping::Wrap }
            }
        }
    }
}

/// A flat text button in the Synapse style.
pub fn flat_button(
    label: &str,
    primary: bool,
    enabled: bool,
    on_click: impl Fn() + 'static,
) -> Element {
    let (background, foreground) = if primary {
        (accent(), "#000000")
    } else {
        ("#4A4A4A", TEXT)
    };
    rsx! {
        Button { background: background, foreground: foreground, corner_radius: 3.0, padding: (18.0, 7.0), is_enabled: enabled,
            on_click: move |_| on_click(),
            {label.to_uppercase()}
        }
    }
}

/// A label on the left and a control on the right.
pub fn setting_row(label: &str, control: Element) -> Element {
    rsx! {
        Grid { column_definitions: "*,Auto", margin: (0.0, 6.0, 0.0, 6.0),
            TextBlock { text: label, font_size: 16.0, foreground: TEXT, vertical_alignment: VerticalAlignment::Center, font_weight: FontWeight::Normal }
            Border { Grid.column: 1, min_width: 220.0, {control} }
        }
    }
}

/// The green badge that shows the value of a slider.
pub fn value_badge(text: impl Into<String>) -> Element {
    rsx! {
        Border { background: accent(), corner_radius: 2.0, padding: (8.0, 2.0),
            TextBlock { text: text.into(), foreground: "#000000", font_size: 13.0 }
        }
    }
}

/// A slider that reports the new value as an integer, ignoring changes the caller already knows.
pub fn int_slider(
    value: i32,
    min: i32,
    max: i32,
    step: i32,
    enabled: bool,
    on_change: impl Fn(i32) + 'static,
) -> Element {
    rsx! {
        Slider { minimum: f64::from(min), maximum: f64::from(max), value: f64::from(value), small_change: f64::from(step),
            tick_frequency: f64::from(step), is_snap_to_tick_enabled: true, is_enabled: enabled,
            on_changed(RangeBase::value_property(), move |v: &f64| on_change(v.round() as i32))
        }
    }
}

/// A slider with a value badge above the thumb, "OFF" and "BRIGHT"-style captions below.
pub fn badge_slider(
    value: i32,
    (min, max): (i32, i32),
    step: i32,
    low: &str,
    high: &str,
    warn: bool,
    on_change: impl Fn(i32) + 'static,
) -> Element {
    const WIDTH: f64 = 520.0;
    const THUMB_SIZE: f64 = 20.0;
    let fraction = f64::from(value - min) / f64::from((max - min).max(1));
    // The outer panel is wider than the slider so that the badge never gets cut off at the ends.
    let label = if warn {
        format!("{value}*")
    } else {
        value.to_string()
    };
    // Badge width follows its text: 16px of padding plus about 7.5px per character.
    let badge_width = 16.0 + 7.5 * label.chars().count() as f64;
    let thumb_center = 20.0 + THUMB_SIZE / 2.0 + fraction * (WIDTH - THUMB_SIZE);
    rsx! {
        StackPanel { width: WIDTH + 40.0, margin: (-20.0, 0.0, -20.0, 0.0), horizontal_alignment: HorizontalAlignment::Left,
            Border { margin: (thumb_center - badge_width / 2.0, 0.0, 0.0, 4.0), horizontal_alignment: HorizontalAlignment::Left,
                {value_badge(label)}
            }
            StackPanel { width: WIDTH, margin: (20.0, 0.0, 0.0, 0.0), horizontal_alignment: HorizontalAlignment::Left,
            {int_slider(value, min, max, step, true, on_change)}
            Grid { column_definitions: "*,*",
                TextBlock { text: low, foreground: TEXT, font_size: 14.0 }
                TextBlock { Grid.column: 1, text: high, foreground: TEXT, font_size: 14.0, horizontal_alignment: HorizontalAlignment::Right }
            }
            if warn {
                TextBlock { text: "*This setting may reduce battery life", foreground: WARNING, font_size: 13.0, margin: (0.0, 6.0, 0.0, 0.0) }
            }
            }
        }
    }
}

/// The state of a thumb that is being dragged.
#[derive(Clone, Copy)]
pub struct Slide {
    pub start_x: f64,
    pub start_value: f64,
    pub value: f64,
}

const FAN_SLIDER_WIDTH: f64 = 520.0;
const THUMB: f64 = 20.0;
const FAN_STEP: f64 = 100.0;
const SEGMENTS: usize = 54;

/// The orange-to-blue track of a fan slider over `scale`; the part outside `lo..=hi` is dimmed.
fn fan_track(scale: (i32, i32), lo: i32, hi: i32) -> Element {
    const LOW: [u8; 3] = [0xF2, 0x5C, 0x2A];
    const MID: [u8; 3] = [0xB0, 0x6A, 0xB8];
    const HIGH: [u8; 3] = [0x1E, 0x90, 0xFF];
    const DIM: [u8; 3] = [0x2C, 0x2C, 0x2C];
    let columns = vec!["*"; SEGMENTS].join(",");
    let span = f64::from(scale.1 - scale.0);
    let segments: Vec<Element> = (0..SEGMENTS)
        .map(|index| {
            let t = (index as f64 + 0.5) / SEGMENTS as f64;
            let rpm = f64::from(scale.0) + t * span;
            let inside = rpm >= f64::from(lo) && rpm <= f64::from(hi);
            let color = if t < 0.5 {
                blend(LOW, MID, t * 2.0)
            } else {
                blend(MID, HIGH, (t - 0.5) * 2.0)
            };
            let color = if inside {
                color
            } else {
                blend(parse_hex(&color).unwrap_or(DIM), DIM, 0.8)
            };
            rsx! { Border { key: index, Grid.column: index as i32, background: color.as_str() } }
        })
        .collect();
    rsx! {
        Grid { column_definitions: columns.as_str(), height: 4.0, width: FAN_SLIDER_WIDTH,
            {segments}
        }
    }
}

/// A fan speed slider over the rpm range `scale` whose thumb can move only inside `lo..=hi`.
/// The value is committed when the thumb is released.
pub fn fan_slider(
    drag: Signal<Option<Slide>>,
    scale: (i32, i32),
    value: i32,
    lo: i32,
    hi: i32,
    enabled: bool,
    on_commit: impl Fn(i32) + Clone + 'static,
) -> Element {
    let shown = drag.get().map_or(f64::from(value), |d| d.value);
    let usable = FAN_SLIDER_WIDTH - THUMB;
    let span = f64::from(scale.1 - scale.0);
    let x = (shown - f64::from(scale.0)) / span * usable;
    let (lo_f, hi_f) = (f64::from(lo), f64::from(hi));
    let thumb_color = if enabled { accent() } else { TEXT_DIM };
    let commit = on_commit.clone();

    rsx! {
        Canvas { width: FAN_SLIDER_WIDTH, height: 56.0, background: TRANSPARENT,
            on_pointer_moved: move |e| {
                let Some(d) = drag.get_untracked() else { return };
                if !e.properties().is_left_button_pressed {
                    drag.set(None);
                    commit(d.value.round() as i32);
                    return;
                }
                let dx = e.get_position(None).x - d.start_x;
                let raw = d.start_value + dx / usable * span;
                let value = ((raw / FAN_STEP).round() * FAN_STEP).clamp(lo_f, hi_f);
                drag.set(Some(Slide { value, ..d }));
            },
            on_pointer_released: move |_| {
                if let Some(d) = drag.get_untracked() {
                    drag.set(None);
                    on_commit(d.value.round() as i32);
                }
            },
            Border { Canvas.left: (x - 14.0).max(0.0), Canvas.top: 0.0, {value_badge(format!("{} RPM", shown.round() as i32))} }
            Border { Canvas.left: 0.0, Canvas.top: 36.0, {fan_track(scale, lo, hi)} }
            Ellipse { Canvas.left: x, Canvas.top: 28.0, width: THUMB, height: THUMB, fill: thumb_color, is_hit_test_visible: enabled,
                on_pointer_pressed: move |e| {
                    if !enabled { return; }
                    drag.set(Some(Slide { start_x: e.get_position(None).x, start_value: f64::from(value), value: f64::from(value) }));
                }
            }
        }
    }
}

#[component(rerender)]
pub fn LinkButton(glyph: String, on_click: Rc<dyn Fn()>) -> Element {
    let hovered = use_signal(|| false);
    rsx! {
        Border { padding: (10.0, 6.0), cursor: hand(), background: TRANSPARENT,
            on_pointer_entered: move |_| hovered.set(true), on_pointer_exited: move |_| hovered.set(false),
            on_tapped: move |_| on_click(),
            {super::icons::icon(&glyph, if hovered.get() { accent() } else { TEXT }, 18.0)}
        }
    }
}
