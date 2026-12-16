use std::rc::Rc;
use std::time::{Duration, Instant};

use ferroui_base::input::platform::{ClipboardExtensions, IClipboard};
use ferroui_base::layout::{HorizontalAlignment, Orientation, VerticalAlignment};
use ferroui_base::media::{FontFamily, TextDecorations};
use ferroui_base::threading::{Dispatcher, DispatcherPriority, DispatcherTimer};
use ferroui_base::{FerroLocator, LocatorExtensions, Point, Rect};
use ferroui_controls::primitives::popup_positioning::{
    CustomPopupPlacement, PopupAnchor, PopupGravity,
};
use ferroui_controls::primitives::{
    CustomPopupPlacementCallbackValue, PopupOverlayLayer, SelectingItemsControl,
};
use ferroui_controls::{Button, PlacementMode, ToolTip, TopLevel};
use ferroui_view::prelude::*;
use service::comms::ShortcutNotifications;

use super::colorpicker::{ColorField, ColorTarget};
use super::fan::PadFanCard;
use super::icons;
use super::theme::{self, *};
use super::widgets::*;
use super::{Ctx, Page};
use crate::daemon;
use crate::gpu::{Backend, GpuMode};
use crate::profiles::{
    EffectKind, Profile, EFFECT_DURATION_RANGE, POWER_MODE_CUSTOM, POWER_MODE_HYPERBOOST,
};
use crate::settings;
use crate::status::{self, Check, Level};

const WIDTH: f64 = 600.0;
const SHORTCUT_NOTIFICATION_OPTIONS: [(ShortcutNotifications, &str); 3] = [
    (ShortcutNotifications::Off, "Off"),
    (ShortcutNotifications::SwayOsd, "SwayOSD"),
    (ShortcutNotifications::System, "System Notifications"),
];
const BOOSTS: [&str; 4] = ["Low", "Medium", "High", "Boost"];
const GPU_LEVELS: [&str; 3] = ["Low", "Medium", "High"];
const LOGO_STATES: [&str; 3] = ["Off", "Static", "Breathing"];
const PAD_EFFECTS: [(&str, &str); 4] = [
    ("off", "Off"),
    ("static", "Static"),
    ("breathing", "Breathing"),
    ("wave", "Wave"),
];
const THRESHOLDS: [u8; 7] = [50, 55, 60, 65, 70, 75, 80];

const REPO_URL: &str = "https://github.com/yorukai/razer-laptop-control-rust";

#[component(rerender)]
pub fn PageHost() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    match ctx.page.get() {
        Page::Performance => rsx! { Performance {} },
        Page::Lighting => rsx! { Lighting {} },
        Page::Battery => rsx! { Battery {} },
        Page::Display => rsx! { Display {} },
        Page::Customize => rsx! { Customize {} },
        Page::CoolingPad => rsx! { CoolingPad {} },
        Page::SettingsApp => rsx! { SettingsApp {} },
        Page::SettingsGeneral => rsx! { SettingsGeneral {} },
        Page::SettingsStatus => rsx! { SettingsStatus {} },
    }
}

fn mode_button(
    ctx: &Ctx,
    plugged: bool,
    current: u8,
    label: &str,
    glyph: &str,
    mode: u8,
) -> Element {
    let ctx = ctx.clone();
    mode_card(label, glyph, current == mode, move || {
        ctx.edit(
            |p| p.power_mut(plugged).mode = mode,
            move |p| p.apply_power(plugged),
        );
    })
}

fn level_row(ctx: &Ctx, plugged: bool, cpu: bool, levels: &[&str], current: u8) -> Element {
    let ctx = ctx.clone();
    let title = if cpu { "CPU" } else { "GPU" };
    rsx! {
        StackPanel { orientation: Orientation::Horizontal, margin: (0.0, 8.0, 0.0, 8.0),
            TextBlock { text: title, width: 70.0, foreground: TEXT, font_size: 16.0, vertical_alignment: VerticalAlignment::Center }
            Border {
                {segmented_fill(levels, usize::from(current), 420.0, move |i| {
                    let value = i as u8;
                    ctx.edit(|p| { let power = p.power_mut(plugged); if cpu { power.cpu_boost = value } else { power.gpu_boost = value } }, move |p| p.apply_power(plugged));
                })}
            }
        }
    }
}

/// Stacks a page's cards in one column, or in two when the window is wide
/// enough for them.
#[allow(clippy::redundant_closure)] // rsx! for-loops expand to identity closures
fn card_grid(cards: Vec<Element>) -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    if ctx.wide.get() {
        let rows = vec!["Auto"; cards.len().div_ceil(2)].join(",");
        rsx! {
            Grid { row_definitions: rows.as_str(), column_definitions: "Auto,Auto", column_spacing: 24.0, horizontal_alignment: HorizontalAlignment::Center,
                for i in 0..cards.len() {
                    Border { Grid.row: (i / 2) as i32, Grid.column: (i % 2) as i32, {cards[i].clone()} }
                }
            }
        }
    } else {
        rsx! {
            StackPanel {
                for card in cards { {card} }
            }
        }
    }
}

#[component(rerender)]
fn Performance() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let plugged = ctx.plugged.get();
    let power = ctx.store.get().active_profile().power(plugged).clone();
    let show_hyperboost = plugged
        && (ctx.pad.get().present
            || ctx.settings.get().always_show_hyperboost
            || power.mode == POWER_MODE_HYPERBOOST);
    let tabs_ctx = ctx.clone();
    let hyper_ctx = ctx.clone();
    let auto_ctx = ctx.clone();
    let manual_ctx = ctx.clone();
    let slide_ctx = ctx.clone();
    let slide = use_signal(|| None::<Slide>);
    let balanced_only = !plugged && ctx.device.get().battery_balanced_only;
    let mode = if balanced_only { 0 } else { power.mode };
    let fan_available = balanced_only || power.fan_control_available();
    let manual = power.fan_enabled;
    let fan_range = ctx.device.get().fan_range;
    let shortcuts_enabled = ctx.shortcuts_enabled();
    let cpu_levels: &[&str] = if ctx.device.get().can_boost {
        &BOOSTS
    } else {
        &BOOSTS[..3]
    };

    let modes = rsx! {
        Card { width: WIDTH, tip: "Select from a set of modes that adjust the system's performance, fan speed, and power usage to optimize for different tasks.",
            {heading_with_hint("Performance Modes", shortcuts_enabled.then_some(("FN", "P")))}
            {ac_tabs(plugged, move |on| tabs_ctx.plugged.set(on))}
            if balanced_only {
                Grid { column_definitions: "*,*", row_definitions: "Auto,Auto", column_spacing: 12.0, row_spacing: 12.0,
                    {mode_button(&ctx, plugged, mode, "Balanced", &icons::gauge(), 0)}
                    Border { Grid.column: 1, }
                }
            } else {
            Grid { column_definitions: "*,*", row_definitions: "Auto,Auto", column_spacing: 12.0, row_spacing: 12.0,
                {mode_button(&ctx, plugged, mode, "Balanced", &icons::gauge(), 0)}
                Border { Grid.column: 1, {mode_button(&ctx, plugged, mode, "Silent", &icons::silent(), 3)} }
                Border { Grid.row: 1, {mode_button(&ctx, plugged, mode, "Turbo", &icons::turbo(), 1)} }
                Border { Grid.row: 1, Grid.column: 1, {mode_button(&ctx, plugged, mode, "Custom", &icons::custom(), POWER_MODE_CUSTOM)} }
            }
            }
            if show_hyperboost {
                Border { margin: (0.0, 12.0, 0.0, 0.0),
                    {hyperboost_card(mode == POWER_MODE_HYPERBOOST, move || {
                        hyper_ctx.edit(|p| p.power_mut(plugged).mode = POWER_MODE_HYPERBOOST, move |p| p.apply_power(plugged));
                    })}
                }
            }
        }
    };
    // The fan and boost controls are their own card, like in Synapse, and sit
    // next to the modes when the window is wide enough.
    let fan = if fan_available || mode == POWER_MODE_CUSTOM {
        Some(rsx! {
            Card { width: WIDTH, tip: "",
                {section_title(if fan_available { "Fan & Boost" } else { "Boost" })}
                if fan_available {
                    StackPanel { margin: (0.0, 10.0, 0.0, 0.0),
                        {radio("Auto (Default)", "The system automatically adjusts the fan speed", !manual, move || {
                            if !auto_ctx.store.get_untracked().active_profile().power(plugged).fan_enabled { return; }
                            auto_ctx.edit(|p| p.power_mut(plugged).fan_enabled = false, move |p| p.apply_power(plugged));
                        })}
                        {radio("Manual", "Manually maintain the fan speed at the selected rpm", manual, move || {
                            if manual_ctx.store.get_untracked().active_profile().power(plugged).fan_enabled { return; }
                            manual_ctx.edit(|p| { let power = p.power_mut(plugged); power.fan_enabled = true; }, move |p| p.apply_power(plugged));
                        })}
                        Border { margin: (0.0, 10.0, 0.0, 0.0), opacity: if manual { 1.0 } else { 0.4 },
                            StackPanel {
                                {fan_slider(slide, fan_range, power.fan_rpm.clamp(fan_range.0, fan_range.1), fan_range.0, fan_range.1, manual, move |rpm| {
                                    let plugged = slide_ctx.plugged.get_untracked();
                                    if slide_ctx.store.get_untracked().active_profile().power(plugged).fan_rpm == rpm { return; }
                                    slide_ctx.edit(|p| p.power_mut(plugged).fan_rpm = rpm, move |p| p.apply_power(plugged));
                                })}
                                {fan_slider_legend()}
                            }
                        }
                    }
                }
                if mode == POWER_MODE_CUSTOM {
                    StackPanel { margin: (0.0, 18.0, 0.0, 0.0),
                        {level_row(&ctx, plugged, true, cpu_levels, power.cpu_boost)}
                        {level_row(&ctx, plugged, false, &GPU_LEVELS, power.gpu_boost)}
                    }
                }
            }
        })
    } else {
        None
    };
    let mut cards = vec![modes];
    cards.extend(fan);
    card_grid(cards)
}

/// The height of a dropdown row's content; the theme adds 12 px of padding.
const COMBO_ROW_CONTENT: f64 = 20.0;
/// Like Synapse, a dropdown shows at most seven rows and scrolls the rest.
const COMBO_VISIBLE_ROWS: f64 = 7.0;
/// The popup's content margin (4 + 4) and border (1 + 1).
const COMBO_POPUP_CHROME: f64 = 10.0;

fn combo(selected: i32, items: Vec<String>, on_select: impl Fn(usize) + 'static) -> Element {
    sized_combo(220.0, selected, items, on_select)
}

fn sized_combo(
    width: f64,
    selected: i32,
    items: Vec<String>,
    on_select: impl Fn(usize) + 'static,
) -> Element {
    let items: Vec<Element> = items
        .into_iter()
        .map(|item| {
            rsx! {
                Border { height: COMBO_ROW_CONTENT,
                    TextBlock { text: item, vertical_alignment: VerticalAlignment::Center }
                }
            }
        })
        .collect();
    let max_height = COMBO_VISIBLE_ROWS * (COMBO_ROW_CONTENT + 12.0) + COMBO_POPUP_CHROME;
    rsx! {
        ComboBox { min_width: width, selected_index: selected, max_drop_down_height: max_height,
            on_changed(SelectingItemsControl::selected_index_property(), move |index: &i32| {
                if *index >= 0 { on_select(*index as usize) }
            }),
            {items}
        }
    }
}

/// Brightness from this battery state from which the slider warns about battery life.
const BATTERY_BRIGHTNESS_WARNING: u8 = 80;

/// Sets the brightness of the given power state, or of both when the profile links them.
fn set_brightness(profile: &mut Profile, plugged: bool, brightness: u8, saved: u8) {
    let states: &[bool] = if profile.lighting_linked {
        &[true, false]
    } else if plugged {
        &[true]
    } else {
        &[false]
    };
    for state in states {
        let power = profile.power_mut(*state);
        power.brightness = brightness;
        power.brightness_saved = saved;
    }
}

#[component(rerender)]
fn Lighting() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let plugged = ctx.plugged.get();
    let store = ctx.store.get();
    let profile = store.active_profile();
    let power = profile.power(plugged).clone();
    let keyboard = profile.keyboard.clone();
    let linked = profile.lighting_linked;
    let warn = (linked || !plugged) && power.brightness >= BATTERY_BRIGHTNESS_WARNING;

    let tabs_ctx = ctx.clone();
    let link_ctx = ctx.clone();
    let switch_ctx = ctx.clone();
    let slider_ctx = ctx.clone();
    let logo_ctx = ctx.clone();
    let effect_ctx = ctx.clone();
    let random_ctx = ctx.clone();
    let duration_ctx = ctx.clone();
    let direction_ctx = ctx.clone();
    let random = keyboard.effect.uses_random() && keyboard.random_color;
    let duration = keyboard
        .duration
        .clamp(EFFECT_DURATION_RANGE.0, EFFECT_DURATION_RANGE.1);
    let on = power.brightness > 0;
    let selected = EffectKind::ALL
        .iter()
        .position(|e| *e == keyboard.effect)
        .unwrap_or(0) as i32;
    let effects: Vec<String> = EffectKind::ALL
        .iter()
        .map(|e| e.label().to_string())
        .collect();
    let logos: Vec<String> = LOGO_STATES.iter().map(|s| s.to_string()).collect();

    let system = rsx! {
        Card { width: WIDTH, tip: "Adjust the brightness of your device's lighting.",
            {section_title("System Lighting")}
                {linked_ac_tabs(plugged, linked, move |v| tabs_ctx.plugged.set(v), move || {
                    let plugged = link_ctx.plugged.get_untracked();
                    link_ctx.edit(
                        |p| {
                            p.lighting_linked = !p.lighting_linked;
                            if p.lighting_linked {
                                let shared = p.power(plugged).clone();
                                set_brightness(p, plugged, shared.brightness, shared.brightness_saved);
                            }
                        },
                        |p| p.apply_power(true) & p.apply_power(false),
                    );
                })}
                Grid { column_definitions: "*,Auto",
                    {toggle_title("Brightness", on, true, move |value| {
                        let plugged = switch_ctx.plugged.get_untracked();
                        if (switch_ctx.store.get_untracked().active_profile().power(plugged).brightness > 0) == value { return; }
                        switch_ctx.edit(
                            |p| {
                                let saved = p.power(plugged).brightness_saved.max(5);
                                set_brightness(p, plugged, if value { saved } else { 0 }, saved);
                            },
                            |p| p.apply_power(true) & p.apply_power(false),
                        );
                    })}
                }
                Border { margin: (0.0, 24.0, 0.0, 18.0),
                    {badge_slider(i32::from(power.brightness), (0, 100), 1, "OFF", "BRIGHT", warn, move |value| {
                        let value = value as u8;
                        let plugged = slider_ctx.plugged.get_untracked();
                        if slider_ctx.store.get_untracked().active_profile().power(plugged).brightness == value { return; }
                        slider_ctx.edit(
                            |p| {
                                let saved = if value > 0 { value } else { p.power(plugged).brightness_saved };
                                set_brightness(p, plugged, value, saved);
                            },
                            |p| p.apply_power(true) & p.apply_power(false),
                        );
                    })}
                }
                if ctx.device.get().has_logo {
                    {setting_row("LOGO", combo(i32::from(power.logo), logos, move |i| {
                        let value = i as u8;
                        let plugged = logo_ctx.plugged.get_untracked();
                        if logo_ctx.store.get_untracked().active_profile().power(plugged).logo == value { return; }
                        logo_ctx.edit(|p| p.power_mut(plugged).logo = value, move |p| p.apply_power(plugged));
                    }))}
                }
        }
    };
    let keyboard = rsx! {
        Card { width: WIDTH, tip: "Customize your device's lighting effect from a list of presets.",
            {section_title("Effects")}
            StackPanel { spacing: 16.0, margin: (0.0, 16.0, 0.0, 0.0),
                    {sized_combo(180.0, selected, effects, move |i| {
                        let Some(kind) = EffectKind::ALL.get(i).copied() else { return };
                        if effect_ctx.store.get_untracked().active_profile().keyboard.effect == kind { return; }
                        effect_ctx.edit(|p| p.keyboard.effect = kind, |p| p.keyboard.apply());
                    })}
                    if keyboard.effect.uses_color() {
                        StackPanel { orientation: Orientation::Horizontal, spacing: 24.0,
                            StackPanel { spacing: 6.0,
                                {body_text(if keyboard.effect.uses_second_color() { "Color 1" } else { "Color" })}
                                ColorField { target: ColorTarget::Keyboard1, enabled: !random }
                            }
                            if keyboard.effect.uses_second_color() {
                                StackPanel { spacing: 6.0,
                                    {body_text("Color 2")}
                                    ColorField { target: ColorTarget::Keyboard2, enabled: !random }
                                }
                            }
                            if keyboard.effect.uses_random() {
                                Border { vertical_alignment: VerticalAlignment::Bottom, margin: (0.0, 0.0, 0.0, 2.0),
                                    {checkbox("Random color", None, keyboard.random_color, move |on| {
                                        random_ctx.edit(|p| p.keyboard.random_color = on, |p| p.keyboard.apply());
                                    })}
                                }
                            }
                        }
                    }
                    if keyboard.effect.uses_duration() {
                        StackPanel { spacing: 6.0,
                            {body_text("Duration")}
                            Border { width: 300.0, horizontal_alignment: HorizontalAlignment::Left,
                                {int_slider(i32::from(duration), i32::from(EFFECT_DURATION_RANGE.0), i32::from(EFFECT_DURATION_RANGE.1), 1, true, move |value| {
                                    let value = value as u8;
                                    if duration_ctx.store.get_untracked().active_profile().keyboard.duration == value { return; }
                                    duration_ctx.edit(|p| p.keyboard.duration = value, |p| p.keyboard.apply());
                                })}
                            }
                            Grid { width: 300.0, column_definitions: "*,*,*", horizontal_alignment: HorizontalAlignment::Left,
                                TextBlock { text: "SHORT", font_size: 12.0, foreground: TEXT_DIM, horizontal_alignment: HorizontalAlignment::Left }
                                TextBlock { Grid.column: 1, text: "MEDIUM", font_size: 12.0, foreground: TEXT_DIM, horizontal_alignment: HorizontalAlignment::Center }
                                TextBlock { Grid.column: 2, text: "LONG", font_size: 12.0, foreground: TEXT_DIM, horizontal_alignment: HorizontalAlignment::Right }
                            }
                        }
                    }
                    if let Some(icons) = keyboard.effect.direction_icons() {
                        StackPanel { spacing: 6.0,
                            {body_text("Direction")}
                            {icon_segmented(icons, usize::from(keyboard.reverse), move |index| {
                                direction_ctx.edit(|p| p.keyboard.reverse = index == 1, |p| p.keyboard.apply());
                            })}
                        }
                    }
                    if let Some(note) = keyboard.effect.note() {
                        {dim_text(note, 13.0)}
                    }
                }
        }
    };
    card_grid(vec![system, keyboard])
}

#[component(rerender)]
fn Battery() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let readback_ctx = ctx.clone();
    use_hook(move || {
        readback_ctx.battery_actual.set(daemon::get_bho());
        readback_ctx
            .battery_status
            .set(daemon::get_battery_status());
    });
    let battery = ctx.store.get().active_profile().battery.clone();
    let switch_ctx = ctx.clone();
    let slider_ctx = ctx.clone();
    let combo_ctx = ctx.clone();
    let retry_ctx = ctx.clone();
    let full_ctx = ctx.clone();
    let full_charge = ctx
        .battery_status
        .get()
        .is_some_and(|status| status.full_charge_once);
    let shortcuts_enabled = ctx.shortcuts_enabled();
    let actual = ctx.battery_actual.get();
    let applied = actual.is_some_and(|(on, limit)| {
        on == battery.health_optimizer && (!on || limit == battery.threshold)
    });
    let firmware = match actual {
        Some((true, _)) if full_charge => {
            "Charging to 100% once, then the limit applies again.".into()
        }
        Some((true, limit)) => format!("Firmware charge limit: {limit}%."),
        Some((false, _)) => "Firmware charge limit: off.".into(),
        None => "The firmware charge limit could not be verified.".into(),
    };
    let threshold = battery.threshold.clamp(50, 80);
    let selected = THRESHOLDS.iter().position(|t| *t == threshold).unwrap_or(3) as i32;
    let items: Vec<String> = THRESHOLDS.iter().map(|t| t.to_string()).collect();
    let apply = move |ctx: &Ctx, value: u8| {
        if ctx.store.get_untracked().active_profile().battery.threshold == value {
            return;
        }
        ctx.edit(|p| p.battery.threshold = value, |p| p.apply_battery());
    };

    let status = rsx! { BatteryStatusCard {} };
    let optimizer = rsx! {
        Card { width: WIDTH, tip: "Extend the health of your battery by limiting the maximum charging capacity to 80% or less.\n\nSet a maximum battery charge level from 50-80%. A lower charge limit will prolong battery life but requires more frequent charging.",
            {toggle_title("Battery Health Optimizer", battery.health_optimizer, true, move |on| {
                if switch_ctx.store.get_untracked().active_profile().battery.health_optimizer == on { return; }
                switch_ctx.edit(|p| p.battery.health_optimizer = on, |p| p.apply_battery());
            })}
            Border { margin: (0.0, 14.0, 0.0, 14.0), {body_text("Battery will stop charging when it has reached the limit (%).")} }
            StackPanel { orientation: Orientation::Horizontal, spacing: 10.0,
                {sized_combo(66.0, selected, items, move |i| apply(&combo_ctx, THRESHOLDS[i]))}
                TextBlock { text: "%", foreground: TEXT, vertical_alignment: VerticalAlignment::Center }
            }
            Grid { column_definitions: "50*,30*,20*", margin: (0.0, 30.0, 0.0, 0.0),
                Border { height: 4.0, background: "#3A3A3A", vertical_alignment: VerticalAlignment::Center }
                Border { Grid.column: 1, {int_slider(i32::from(threshold), 50, 80, 5, battery.health_optimizer, move |v| apply(&slider_ctx, v as u8))} }
                Border { Grid.column: 2, height: 4.0, background: "#3A3A3A", vertical_alignment: VerticalAlignment::Center }
            }
            Grid { column_definitions: "50*,30*,20*",
                TextBlock { text: "0", foreground: TEXT, font_size: 14.0 }
                TextBlock { Grid.column: 1, text: "50", foreground: TEXT, font_size: 14.0 }
                Grid { Grid.column: 2, column_definitions: "*,Auto",
                    TextBlock { text: "80", foreground: TEXT, font_size: 14.0 }
                    TextBlock { Grid.column: 1, text: "100", foreground: TEXT, font_size: 14.0 }
                }
            }
            Grid { column_definitions: "*,Auto", margin: (0.0, 22.0, 0.0, 0.0),
                is_enabled: battery.health_optimizer, opacity: if battery.health_optimizer { 1.0 } else { 0.4 },
                {checkbox("Allow system to fully charge once.", Some("The charge limit turns back on when the battery is full."), full_charge && battery.health_optimizer, move |on| {
                    if !full_ctx.store.get_untracked().active_profile().battery.health_optimizer { return; }
                    daemon::set_full_charge_once(on);
                    full_ctx.battery_status.set(daemon::get_battery_status());
                })}
                if shortcuts_enabled {
                    Border { Grid.column: 1, vertical_alignment: VerticalAlignment::Top, margin: (0.0, 6.0, 0.0, 0.0), {key_hint("FN", "B")} }
                }
            }
            StackPanel { margin: (0.0, 20.0, 0.0, 0.0), spacing: 8.0,
                {dim_text(firmware, 13.0)}
                if !applied {
                    TextBlock { text: "The selected profile's charge limit is not confirmed. Retry to apply it.",
                        foreground: WARNING, font_size: 13.0, text_wrapping: ferroui_base::media::TextWrapping::Wrap }
                    {flat_button("Retry", false, true, move || retry_ctx.edit(|_| {}, |p| p.apply_battery()))}
                }
            }
        }
    };
    card_grid(vec![status, optimizer])
}

#[component(rerender)]
fn Display() -> Element {
    card_grid(vec![rsx! { GpuModeCard {} }])
}

#[component(rerender)]
fn GpuModeCard() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let backend = use_hook(Backend::detect);
    let mode = use_signal(|| None::<GpuMode>);
    let message = use_signal(String::new);
    let load_ctx = ctx.clone();
    use_hook(move || {
        if let Some(backend) = backend {
            load_ctx.read_async(move || backend.current(), move |current| mode.set(current));
        }
    });
    let current = mode.get();
    let option = |label: &'static str, note: &'static str, target: GpuMode| {
        let ctx = ctx.clone();
        radio(label, note, current == Some(target), move || {
            let Some(backend) = backend else { return };
            if mode.get_untracked() == Some(target) {
                return;
            }
            message.set("Switching GPU mode...".into());
            ctx.read_async(
                move || backend.set(target),
                move |result| match result {
                    Ok(()) => {
                        mode.set(Some(target));
                        message.set("Reboot to apply the new GPU mode.".into());
                    }
                    Err(error) => message.set(error),
                },
            );
        })
    };
    let note = match backend {
        Some(_) => message.get(),
        None => "Install supergfxctl or EnvyControl to switch the GPU mode.".into(),
    };
    rsx! {
        Card { width: WIDTH, tip: "Switch between NVIDIA® Optimus™ or Dedicated GPU only mode.\n\nThe NVIDIA® Optimus™ GPU mode seamlessly switches between integrated and dedicated GPU depending on which apps you're using.\nDedicated GPU only mode disables the integrated GPU and renders everything directly through the dedicated GPU.",
            {section_title("GPU Mode")}
            Border { margin: (0.0, 12.0, 0.0, 0.0), is_enabled: backend.is_some(), opacity: if backend.is_some() { 1.0 } else { 0.5 },
                StackPanel {
                    {option("NVIDIA® Optimus™", "Switches between the integrated and the NVIDIA GPU as needed.", GpuMode::Optimus)}
                    {option("Dedicated GPU only", "The NVIDIA GPU is always used. Uses more power.", GpuMode::Dedicated)}
                }
            }
            if !note.is_empty() {
                Border { margin: (0.0, 8.0, 0.0, 0.0), {dim_text(note, 13.0)} }
            }
        }
    }
}

fn edit_customize(ctx: &Ctx, change: impl FnOnce(&mut daemon::CustomizeSettings)) {
    ctx.edit(
        |p| change(&mut p.customize),
        |p| daemon::set_customize(p.customize),
    );
}

#[component(rerender)]
fn Customize() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let settings = ctx.store.get().active_profile().customize;
    let enabled = ctx.shortcuts_enabled();
    let keys_ctx = ctx.clone();
    let media_ctx = ctx.clone();
    let pad_ctx = ctx.clone();
    let game_ctx = ctx.clone();
    let win_ctx = ctx.clone();
    let tab_ctx = ctx.clone();
    let f4_ctx = ctx.clone();

    let function_keys = rsx! {
        Card { width: WIDTH, tip: "Function Key settings for your device.",
            {section_title("Function Key Primary")}
            StackPanel { margin: (0.0, 12.0, 0.0, 0.0),
                {radio("Function keys", "F1-F12 are the function keys, FN+F1-F12 are the multimedia keys.", !settings.media_keys_primary, move || {
                    edit_customize(&keys_ctx, |c| c.media_keys_primary = false);
                })}
                {radio("Multimedia keys", "F1-F12 are the multimedia keys, FN+F1-F12 are the function keys.", settings.media_keys_primary, move || {
                    edit_customize(&media_ctx, |c| c.media_keys_primary = true);
                })}
            }
        }
    };
    let trackpad = rsx! {
        Card { width: WIDTH, tip: "Trackpad properties for your device.",
            Grid { column_definitions: "*,Auto",
                {toggle_title("Trackpad", settings.trackpad_enabled, enabled, move |on| {
                    edit_customize(&pad_ctx, |c| c.trackpad_enabled = on);
                })}
                Border { Grid.column: 1, {key_hint("FN", "T")} }
            }
        }
    };
    let gaming = rsx! {
        Card { width: WIDTH, tip: "Gaming Mode disables the Windows key and/or other common keyboard shortcuts to prevent accidental usage.",
            {toggle_title("Gaming Mode", settings.gaming_mode, enabled, move |on| {
                edit_customize(&game_ctx, |c| c.gaming_mode = on);
            })}
            Border { margin: (0.0, 14.0, 0.0, 8.0), {body_text("Disables the selected key combinations while you play.")} }
            Border { is_enabled: enabled && settings.gaming_mode, opacity: if settings.gaming_mode { 1.0 } else { 0.5 },
                StackPanel {
                    {checkbox("Disable Windows key", None, settings.block_windows_key, move |on| {
                        edit_customize(&win_ctx, |c| c.block_windows_key = on);
                    })}
                    {checkbox("Disable Alt + Tab", None, settings.block_alt_tab, move |on| {
                        edit_customize(&tab_ctx, |c| c.block_alt_tab = on);
                    })}
                    {checkbox("Disable Alt + F4", None, settings.block_alt_f4, move |on| {
                        edit_customize(&f4_ctx, |c| c.block_alt_f4 = on);
                    })}
                }
            }
        }
    };
    let note = rsx! {
        Border { width: WIDTH, margin: (0.0, 0.0, 0.0, 12.0),
            {dim_text("These settings need global shortcuts. Enable them under Settings > App.", 13.0)}
        }
    };
    let mut cards = vec![function_keys, trackpad, gaming];
    if !enabled {
        cards.insert(0, note);
    }
    card_grid(cards)
}

/// The battery level and whether it charges, so a limit that stops charging too early shows.
#[component(rerender)]
fn BatteryStatusCard() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let Some(status) = ctx.battery_status.get() else {
        return rsx! { Border {} };
    };
    let battery = ctx.store.get().active_profile().battery.clone();
    let limit = battery.health_optimizer.then_some(battery.threshold);
    let watts = status
        .power_watts
        .filter(|watts| *watts >= 0.5)
        .map(|watts| format!("{watts:.0} W"));
    let (state, color) = match status.state {
        daemon::ChargeState::Charging => (
            watts.map_or("Charging".into(), |w| format!("Charging at {w}")),
            SUCCESS,
        ),
        daemon::ChargeState::Discharging => (
            watts.map_or("On battery".into(), |w| format!("On battery, using {w}")),
            TEXT,
        ),
        daemon::ChargeState::Full => ("Fully charged".into(), SUCCESS),
        // The firmware only starts charging again a few percent below the limit.
        daemon::ChargeState::NotCharging => match limit {
            Some(limit) if status.percentage + 5 < limit => (
                format!("Not charging, although the battery is below the {limit}% limit"),
                WARNING,
            ),
            Some(limit) => (format!("Held at the {limit}% charge limit"), SUCCESS),
            None => ("Plugged in, not charging".into(), TEXT),
        },
        daemon::ChargeState::Unknown if status.plugged_in => ("Plugged in".into(), TEXT),
        daemon::ChargeState::Unknown => ("On battery".into(), TEXT),
    };
    let restored = status.limit_restored.map(|restore| {
        let found = if restore.found_enabled {
            format!("{}%", restore.found_threshold)
        } else {
            "off".into()
        };
        format!(
            "The firmware had the charge limit at {found}, so BladeControl restored it {}.",
            ago(restore.unix_time)
        )
    });

    rsx! {
        Card { width: WIDTH, tip: "",
            {section_title("Battery Status")}
            Grid { column_definitions: "Auto,*", margin: (0.0, 16.0, 0.0, 0.0),
                TextBlock { text: format!("{}%", status.percentage), font_size: 34.0, foreground: TEXT,
                    vertical_alignment: VerticalAlignment::Center, margin: (0.0, 0.0, 20.0, 0.0) }
                TextBlock { Grid.column: 1, text: state, font_size: 15.0, foreground: color,
                    vertical_alignment: VerticalAlignment::Center, text_wrapping: ferroui_base::media::TextWrapping::Wrap }
            }
            if let Some(restored) = restored {
                Border { margin: (0.0, 12.0, 0.0, 0.0), {dim_text(restored, 13.0)} }
            }
        }
    }
}

/// "just now", "5 minutes ago", ... for a Unix time.
fn ago(unix_time: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let minutes = now.saturating_sub(unix_time) / 60;
    let (count, unit) = match minutes {
        0 => return "just now".into(),
        1..60 => (minutes, "minute"),
        60..1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

#[component(rerender)]
fn CoolingPad() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let temperature_ctx = ctx.clone();
    use_hook(move || temperature_ctx.watch_temperature());
    let settings = ctx.store.get().active_profile().cooling_pad.clone();
    let effect_ctx = ctx.clone();
    let selected = PAD_EFFECTS
        .iter()
        .position(|(key, _)| *key == settings.effect)
        .unwrap_or(0) as i32;
    let labels: Vec<String> = PAD_EFFECTS.iter().map(|(_, l)| l.to_string()).collect();

    let fan = rsx! { PadFanCard {} };
    let lighting = rsx! {
        Card { width: WIDTH, tip: "",
            {section_title("Cooling Pad Lighting")}
            StackPanel { spacing: 16.0, margin: (0.0, 16.0, 0.0, 0.0),
                {setting_row("Effect", combo(selected, labels, move |i| {
                    let Some((key, _)) = PAD_EFFECTS.get(i) else { return };
                    if effect_ctx.store.get_untracked().active_profile().cooling_pad.effect == *key { return; }
                    effect_ctx.edit(|p| p.cooling_pad.effect = key.to_string(), |p| daemon::set_cooling_pad_effect(&p.cooling_pad.effect, p.cooling_pad.effect_params()));
                }))}
                if matches!(settings.effect.as_str(), "static" | "breathing") {
                    {setting_row("Color", rsx! { ColorField { target: ColorTarget::Pad, enabled: true } })}
                }
            }
        }
    };
    card_grid(vec![fan, lighting])
}

#[component(rerender)]
fn SettingsApp() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let app = ctx.settings.get();
    let autostart = use_signal(settings::autostart_enabled);
    let hyper_ctx = ctx.clone();
    let apply_ctx = ctx.clone();
    let reset_accent_ctx = ctx.clone();
    let shortcuts_ctx = ctx.clone();
    let notify_ctx = ctx.clone();
    let shortcut_error = ctx.shortcut_error.get();

    let autolaunch = rsx! {
        Card { width: WIDTH, tip: "",
            {section_title("Auto-Launch")}
            Border { margin: (0.0, 12.0, 0.0, 0.0),
                {checkbox("Start BladeControl when I log in", None, autostart.get(), move |on| {
                    if settings::set_autostart(on).is_ok() { autostart.set(on); }
                })}
            }
        }
    };
    let appearance = rsx! {
        Card { width: WIDTH, tip: "",
            {section_title("Appearance")}
                StackPanel { spacing: 12.0, margin: (0.0, 16.0, 0.0, 0.0),
                    {setting_row("Primary color", rsx! {
                        StackPanel { orientation: Orientation::Horizontal, spacing: 4.0,
                            ColorField { target: ColorTarget::Accent, enabled: true }
                            Border { padding: (10.0, 4.0), background: TRANSPARENT, cursor: hand(), vertical_alignment: VerticalAlignment::Center,
                                on_tapped: move |_| reset_accent_ctx.settings.update(|s| {
                                    theme::set_accent(theme::DEFAULT_ACCENT);
                                    s.accent = theme::DEFAULT_ACCENT;
                                    let _ = s.save();
                                }),
                                TextBlock { text: "↺", font_size: 22.0, foreground: TEXT }
                            }
                        }
                    })}
                }
        }
    };
    let shortcuts = rsx! {
            Card { width: WIDTH, tip: "",
                {section_title("Global shortcuts")}
                    StackPanel { margin: (0.0, 12.0, 0.0, 0.0), spacing: 8.0,
                        {checkbox("Enable FN shortcuts", Some("FN+P cycles performance modes, FN+F cycles the cooling pad fan presets, FN+T disables or enables the built-in touchpad and FN+B lets the battery charge fully once (with the Battery Health Optimizer on). While enabled, the keyboard runs in driver mode, so holding FN also lights R, T and P, F with the cooling pad connected and B with the Battery Health Optimizer on. The Razer keyboard is grabbed while enabled; other keys are passed through."), app.global_shortcuts, move |on| {
                            match daemon::set_global_shortcuts(on) {
                                Ok(()) => {
                                    shortcuts_ctx.settings.update(|s| {
                                        s.global_shortcuts = on;
                                        let _ = s.save();
                                    });
                                    shortcuts_ctx.shortcut_error.set(None);
                                }
                                Err(error) => shortcuts_ctx.shortcut_error.set(Some(error)),
                            }
                        })}
                        Border { is_enabled: app.global_shortcuts, opacity: if app.global_shortcuts { 1.0 } else { 0.4 },
                            StackPanel {
                                {setting_row("Shortcut notifications", combo(
                                    SHORTCUT_NOTIFICATION_OPTIONS.iter().position(|(backend, _)| *backend == app.shortcut_notifications).map_or(-1, |index| index as i32),
                                    SHORTCUT_NOTIFICATION_OPTIONS.iter().map(|(_, label)| (*label).into()).collect(),
                                    move |index| {
                                        let Some(&(backend, _)) = SHORTCUT_NOTIFICATION_OPTIONS.get(index) else { return };
                                        let current = notify_ctx.settings.get_untracked();
                                        if !current.global_shortcuts || current.shortcut_notifications == backend { return; }
                                        if daemon::set_shortcut_notifications(backend) {
                                            notify_ctx.settings.update(|s| { s.shortcut_notifications = backend; let _ = s.save(); });
                                            notify_ctx.shortcut_error.set(None);
                                        } else {
                                            notify_ctx.shortcut_error.set(Some("Could not change shortcut notifications.".into()));
                                        }
                                    },
                                ))}
                                if app.shortcut_notifications == ShortcutNotifications::SwayOsd {
                                    {dim_text("Requires swayosd-client and a running SwayOSD server.", 13.0)}
                                }
                            }
                        }
                        if let Some(error) = shortcut_error {
                            {dim_text(format!("Shortcut setting failed: {error}"), 13.0)}
                        }
                    }
        }
    };
    let performance = rsx! {
        Card { width: WIDTH, tip: "",
            {section_title("Performance")}
            Border { margin: (0.0, 12.0, 0.0, 0.0),
                {checkbox("Always show HyperBoost", Some("Offer HyperBoost even when no cooling pad is connected."), app.always_show_hyperboost, move |on| {
                    hyper_ctx.settings.update(|s| { s.always_show_hyperboost = on; let _ = s.save(); });
                })}
            }
        }
    };
    let profile = rsx! {
        Card { width: WIDTH, tip: "",
            {section_title("Profile")}
            StackPanel { spacing: 12.0, margin: (0.0, 12.0, 0.0, 0.0),
                {dim_text("Writes every setting of the active profile to the daemon again.", 14.0)}
                {flat_button("Re-apply active profile", true, true, move || {
                    let active = apply_ctx.store.get_untracked().active.clone();
                    apply_ctx.activate(&active);
                })}
            }
        }
    };
    let mut cards = vec![autolaunch, appearance];
    if ctx.device.get().has_global_shortcuts {
        cards.push(shortcuts);
    }
    cards.push(performance);
    cards.push(profile);
    card_grid(cards)
}

#[component]
fn SettingsGeneral() -> Element {
    rsx! {
        StackPanel {
            Card { width: WIDTH, tip: "",
                {section_title("About")}
                StackPanel { spacing: 8.0, margin: (0.0, 16.0, 0.0, 0.0),
                    TextBlock { text: "BLADECONTROL", font_size: 20.0, foreground: TEXT }
                    {dim_text(format!("Version {}", env!("BLADECONTROL_VERSION")), 14.0)}
                    {dim_text("Profiles are stored in ~/.local/share/razercontrol/profiles.json. Apply one without the window with: razer-settings --apply <name>", 14.0)}
                    Border { background: TRANSPARENT, cursor: hand(), horizontal_alignment: HorizontalAlignment::Left,
                        on_tapped: move |_| { let _ = std::process::Command::new("xdg-open").arg(REPO_URL).spawn(); },
                        TextBlock { text: REPO_URL, font_size: 14.0, foreground: accent(), text_decorations: TextDecorations::underline() }
                    }
                }
            }
        }
    }
}

fn status_row(check: &Check) -> Element {
    let (glyph, color) = match check.level {
        Level::Ok => ("✓", SUCCESS),
        Level::Info => ("i", TEXT_DIM),
        Level::Warning => ("!", WARNING),
        Level::Error => ("✕", ERROR),
    };
    let fix = check.fix.clone();
    rsx! {
        Border { key: check.name, padding: (0.0, 12.0), border_brush: DIVIDER, border_thickness: (0.0, 0.0, 0.0, 1.0),
            Grid { column_definitions: "Auto,*",
            Border { width: 24.0, height: 24.0, corner_radius: 12.0, background: color, vertical_alignment: VerticalAlignment::Top, margin: (0.0, 0.0, 14.0, 0.0),
                TextBlock { text: glyph, foreground: "#000000", font_size: 14.0, horizontal_alignment: HorizontalAlignment::Center, vertical_alignment: VerticalAlignment::Center }
            }
            StackPanel { Grid.column: 1, spacing: 4.0,
                {body_text(check.name)}
                {dim_text(check.detail.clone(), 13.0)}
                if let Some(fix) = fix {
                    FixCommand { command: fix }
                }
            }
            }
        }
    }
}

#[component(rerender)]
fn FixCommand(command: String) -> Element {
    let copied_at = use_signal(|| None::<Instant>);
    let placement = use_hook(|| CustomPopupPlacementCallbackValue(Rc::new(place_copy_tooltip)));
    let copied = copied_at.get().is_some();
    let tooltip = if copied {
        "Copied!"
    } else {
        "Copy code to clipboard"
    };
    rsx! {
        Border { background: FIELD, corner_radius: 3.0, padding: (10.0, 6.0, 6.0, 6.0), margin: (0.0, 4.0, 0.0, 0.0),
            Grid { column_definitions: "*,Auto",
                SelectableTextBlock { margin: (0.0, 4.0, 0.0, 0.0), text: command.clone(),
                    ScrollViewer.bring_into_view_on_focus_change: false, font_family: FontFamily::new("monospace"),
                    font_size: 13.0, foreground: TEXT, text_wrapping: ferroui_base::media::TextWrapping::Wrap }
                Button { Grid.column: 1, width: 26.0, height: 26.0, padding: 6.0, margin: (6.0, 0.0, 0.0, 0.0),
                    background: TRANSPARENT, corner_radius: 3.0, cursor: hand(), vertical_alignment: VerticalAlignment::Top,
                    ToolTip.tip: Some(Rc::new(tooltip.to_string()) as ferroui_base::BoxedValue),
                    ToolTip.show_delay: 0, ToolTip.placement: PlacementMode::Custom,
                    ToolTip.custom_popup_placement_callback: Some(placement),
                    ToolTip.horizontal_offset: -6.0, ToolTip.vertical_offset: 0.0,
                    ToolTip.should_use_overlay_layer: true,
                    AutomationProperties.name: Some(tooltip.to_string()),
                    on_click: move |event| {
                        if let Some(button) = event.source().and_then(|source| source.cast::<Button>()) {
                            copy_command_to_clipboard(&button, &command, copied_at);
                        }
                    },
                    if copied {
                        {icons::icon("M2 8 L6 12 L14 3", SUCCESS, 13.0)}
                    } else {
                        Path { data: ferroui_base::media::Geometry::parse(&icons::copy()).ok(), fill: TEXT_DIM,
                            stretch: ferroui_base::media::Stretch::Uniform, width: 13.0, height: 13.0 }
                    }
                }
            }
        }
    }
}

fn place_copy_tooltip(placement: &mut CustomPopupPlacement) {
    placement.set_anchor(PopupAnchor::LEFT);
    placement.set_gravity(PopupGravity::LEFT);
    let target = placement.target();
    // The overlay is inset by the window decorations; anchor in its coordinates.
    if let Some(origin) = PopupOverlayLayer::get_popup_overlay_layer(&target)
        .and_then(|layer| target.translate_point(Point::default(), &layer))
    {
        placement.anchor_rectangle = Rect::from_position_size(origin, target.bounds().size());
    }
}

fn copy_command_to_clipboard(
    button: &ferroui_base::Ref<Button>,
    command: &str,
    copied_at: Signal<Option<Instant>>,
) {
    let Some(clipboard) = TopLevel::get_top_level(Some(button))
        .and_then(|top| top.clipboard())
        // FerroUI's Wayland backend registers the clipboard as a platform service.
        .or_else(|| FerroLocator::current().get_service::<dyn IClipboard>())
    else {
        eprintln!("Cannot copy command: the system clipboard is unavailable");
        return;
    };
    let button = button.downgrade();
    let copy = clipboard.set_text_async(Some(command));
    drop(Dispatcher::ui_thread().start_local(async move {
        if let Err(error) = copy.await {
            eprintln!("Could not copy command to clipboard: {error}");
            return;
        }
        let Some(control) = button
            .upgrade()
            .filter(|b| b.is_attached_to_visual_tree() && copied_at.is_alive())
        else {
            return;
        };
        let now = Instant::now();
        copied_at.set(Some(now));
        ToolTip::set_is_open(&control, true);
        DispatcherTimer::run_once(
            move || {
                if !copied_at.is_alive() || copied_at.get_untracked() != Some(now) {
                    return;
                }
                copied_at.set(None);
                if let Some(control) = button.upgrade().filter(|b| !b.is_pointer_over()) {
                    ToolTip::set_is_open(&control, false);
                }
            },
            Duration::from_secs(3),
            DispatcherPriority::NORMAL,
        )
        .detach();
    }));
}

/// Services and setup BladeControl relies on, with the commands that fix problems.
#[component(rerender)]
fn SettingsStatus() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    use_hook(status::refresh);
    let checks = ctx.status.get();
    let rows: Vec<Element> = checks.iter().map(status_row).collect();

    rsx! {
        StackPanel {
            Card { width: WIDTH, tip: "",
                Grid { column_definitions: "*,Auto",
                    {section_title("System Status")}
                    Border { Grid.column: 1, {flat_button("Check again", false, true, status::refresh)} }
                }
                Border { margin: (0.0, 8.0, 0.0, 8.0),
                    {dim_text("Services and setup that BladeControl relies on. Run the shown commands in a terminal to fix a problem.", 14.0)}
                }
                if checks.is_empty() {
                    {dim_text("Checking…", 14.0)}
                }
                StackPanel { {rows} }
            }
        }
    }
}
