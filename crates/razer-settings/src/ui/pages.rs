use ferroui_base::layout::{HorizontalAlignment, Orientation, VerticalAlignment};
use ferroui_base::media::TextDecorations;
use ferroui_controls::primitives::SelectingItemsControl;
use ferroui_view::prelude::*;

use super::colorpicker::{ColorField, ColorTarget};
use super::fan::PadFanCard;
use super::icons;
use super::theme::{self, *};
use super::widgets::*;
use super::{Ctx, Page};
use crate::daemon;
use crate::profiles::{
    EffectKind, FAN_MAX_RPM, FAN_MIN_RPM, POWER_MODE_CUSTOM, POWER_MODE_HYPERBOOST,
};
use crate::settings;

const WIDTH: f64 = 600.0;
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
        Page::CoolingPad => rsx! { CoolingPad {} },
        Page::SettingsApp => rsx! { SettingsApp {} },
        Page::SettingsGeneral => rsx! { SettingsGeneral {} },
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
            |p| p.apply_power(plugged),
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
                    ctx.edit(|p| { let power = p.power_mut(plugged); if cpu { power.cpu_boost = value } else { power.gpu_boost = value } }, |p| p.apply_power(plugged));
                })}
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
    let mode = power.mode;
    let fan_available = power.fan_control_available();
    let manual = power.fan_enabled;
    let cpu_levels: &[&str] = if ctx.device.can_boost {
        &BOOSTS
    } else {
        &BOOSTS[..3]
    };

    rsx! {
        Card { width: WIDTH,
            {heading_with_hint("Performance Modes", Some(("FN", "P")))}
            {ac_tabs(plugged, move |on| tabs_ctx.plugged.set(on))}
            Grid { column_definitions: "*,*", row_definitions: "Auto,Auto", column_spacing: 12.0, row_spacing: 12.0,
                {mode_button(&ctx, plugged, mode, "Balanced", &icons::gauge(), 0)}
                Border { Grid.column: 1, {mode_button(&ctx, plugged, mode, "Silent", &icons::silent(), 3)} }
                Border { Grid.row: 1, {mode_button(&ctx, plugged, mode, "Turbo", &icons::turbo(), 1)} }
                Border { Grid.row: 1, Grid.column: 1, {mode_button(&ctx, plugged, mode, "Custom", &icons::custom(), POWER_MODE_CUSTOM)} }
            }
            if show_hyperboost {
                Border { margin: (0.0, 12.0, 0.0, 0.0),
                    {hyperboost_card(mode == POWER_MODE_HYPERBOOST, move || {
                        hyper_ctx.edit(|p| p.power_mut(plugged).mode = POWER_MODE_HYPERBOOST, |p| p.apply_power(plugged));
                    })}
                }
            }
            if fan_available {
                StackPanel { margin: (0.0, 22.0, 0.0, 0.0),
                    {section_title("Fan Speed")}
                    {radio("Auto (Default)", "The system automatically adjusts the fan speed", !manual, move || {
                        if !auto_ctx.store.get_untracked().active_profile().power(plugged).fan_enabled { return; }
                        auto_ctx.edit(|p| p.power_mut(plugged).fan_enabled = false, |p| p.apply_power(plugged));
                    })}
                    {radio("Manual", "Manually maintain the fan speed at the selected rpm", manual, move || {
                        if manual_ctx.store.get_untracked().active_profile().power(plugged).fan_enabled { return; }
                        manual_ctx.edit(|p| { let power = p.power_mut(plugged); power.fan_enabled = true; }, |p| p.apply_power(plugged));
                    })}
                    Border { margin: (0.0, 10.0, 0.0, 0.0), opacity: if manual { 1.0 } else { 0.4 },
                        StackPanel {
                            {fan_slider(slide, power.fan_rpm.clamp(FAN_MIN_RPM, FAN_MAX_RPM), FAN_MIN_RPM, FAN_MAX_RPM, manual, move |rpm| {
                                let plugged = slide_ctx.plugged.get_untracked();
                                if slide_ctx.store.get_untracked().active_profile().power(plugged).fan_rpm == rpm { return; }
                                slide_ctx.edit(|p| p.power_mut(plugged).fan_rpm = rpm, |p| p.apply_power(plugged));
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
    }
}

fn combo(selected: i32, items: Vec<String>, on_select: impl Fn(usize) + 'static) -> Element {
    rsx! {
        ComboBox { min_width: 220.0, selected_index: selected,
            on_changed(SelectingItemsControl::selected_index_property(), move |index: &i32| {
                if *index >= 0 { on_select(*index as usize) }
            }),
            for item in items { {item} }
        }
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

    let tabs_ctx = ctx.clone();
    let switch_ctx = ctx.clone();
    let slider_ctx = ctx.clone();
    let logo_ctx = ctx.clone();
    let effect_ctx = ctx.clone();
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

    rsx! {
        StackPanel {
            Card { width: WIDTH,
                {section_title("System Lighting")}
                {ac_tabs(plugged, move |v| tabs_ctx.plugged.set(v))}
                {toggle_title("Brightness", on, true, move |value| {
                    let plugged = switch_ctx.plugged.get_untracked();
                    if (switch_ctx.store.get_untracked().active_profile().power(plugged).brightness > 0) == value { return; }
                    switch_ctx.edit(
                        |p| { let power = p.power_mut(plugged); power.brightness = if value { power.brightness_saved.max(5) } else { 0 }; },
                        |p| p.apply_power(plugged),
                    );
                })}
                Border { margin: (0.0, 24.0, 0.0, 18.0),
                    {badge_slider(i32::from(power.brightness), 0, 100, 5, true, "OFF", "BRIGHT", move |value| {
                        let value = value as u8;
                        let plugged = slider_ctx.plugged.get_untracked();
                        if slider_ctx.store.get_untracked().active_profile().power(plugged).brightness == value { return; }
                        slider_ctx.edit(
                            |p| { let power = p.power_mut(plugged); power.brightness = value; if value > 0 { power.brightness_saved = value; } },
                            |p| p.apply_power(plugged),
                        );
                    })}
                }
                if ctx.device.has_logo {
                    {setting_row("LOGO", combo(i32::from(power.logo), logos, move |i| {
                        let value = i as u8;
                        let plugged = logo_ctx.plugged.get_untracked();
                        if logo_ctx.store.get_untracked().active_profile().power(plugged).logo == value { return; }
                        logo_ctx.edit(|p| p.power_mut(plugged).logo = value, |p| p.apply_power(plugged));
                    }))}
                }
            }
            Card { width: WIDTH,
                {section_title("Keyboard Lighting")}
                StackPanel { spacing: 16.0, margin: (0.0, 16.0, 0.0, 0.0),
                    {setting_row("Effect", combo(selected, effects, move |i| {
                        let Some(kind) = EffectKind::ALL.get(i).copied() else { return };
                        if effect_ctx.store.get_untracked().active_profile().keyboard.effect == kind { return; }
                        effect_ctx.edit(|p| p.keyboard.effect = kind, |p| p.keyboard.apply());
                    }))}
                    {setting_row("Color", rsx! { ColorField { target: ColorTarget::Keyboard1 } })}
                    if keyboard.effect.uses_second_color() {
                        {setting_row("Second color", rsx! { ColorField { target: ColorTarget::Keyboard2 } })}
                    }
                }
            }
        }
    }
}

#[component(rerender)]
fn Battery() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let battery = ctx.store.get().active_profile().battery.clone();
    let switch_ctx = ctx.clone();
    let slider_ctx = ctx.clone();
    let combo_ctx = ctx.clone();
    let threshold = battery.threshold.clamp(50, 80);
    let selected = THRESHOLDS.iter().position(|t| *t == threshold).unwrap_or(3) as i32;
    let items: Vec<String> = THRESHOLDS.iter().map(|t| t.to_string()).collect();
    let apply = move |ctx: &Ctx, value: u8| {
        if ctx.store.get_untracked().active_profile().battery.threshold == value {
            return;
        }
        ctx.edit(|p| p.battery.threshold = value, |p| p.apply_battery());
    };

    rsx! {
        Card { width: WIDTH,
            {toggle_title("Battery Health Optimizer", battery.health_optimizer, true, move |on| {
                if switch_ctx.store.get_untracked().active_profile().battery.health_optimizer == on { return; }
                switch_ctx.edit(|p| p.battery.health_optimizer = on, |p| p.apply_battery());
            })}
            Border { margin: (0.0, 14.0, 0.0, 14.0), {body_text("Battery will stop charging when it has reached the limit (%).")} }
            StackPanel { orientation: Orientation::Horizontal, spacing: 10.0,
                {combo(selected, items, move |i| apply(&combo_ctx, THRESHOLDS[i]))}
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
        }
    }
}

#[component(rerender)]
fn CoolingPad() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let settings = ctx.store.get().active_profile().cooling_pad.clone();
    let effect_ctx = ctx.clone();
    let selected = PAD_EFFECTS
        .iter()
        .position(|(key, _)| *key == settings.effect)
        .unwrap_or(0) as i32;
    let labels: Vec<String> = PAD_EFFECTS.iter().map(|(_, l)| l.to_string()).collect();

    rsx! {
        StackPanel {
            PadFanCard {}
            Card { width: WIDTH,
                {section_title("Cooling Pad Lighting")}
                StackPanel { spacing: 16.0, margin: (0.0, 16.0, 0.0, 0.0),
                    {setting_row("Effect", combo(selected, labels, move |i| {
                        let Some((key, _)) = PAD_EFFECTS.get(i) else { return };
                        if effect_ctx.store.get_untracked().active_profile().cooling_pad.effect == *key { return; }
                        effect_ctx.edit(|p| p.cooling_pad.effect = key.to_string(), |p| daemon::set_cooling_pad_effect(&p.cooling_pad.effect, p.cooling_pad.effect_params()));
                    }))}
                    if matches!(settings.effect.as_str(), "static" | "breathing") {
                        {setting_row("Color", rsx! { ColorField { target: ColorTarget::Pad } })}
                    }
                }
            }
        }
    }
}

#[component(rerender)]
fn SettingsApp() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let app = ctx.settings.get();
    let autostart = use_signal(settings::autostart_enabled);
    let hyper_ctx = ctx.clone();
    let apply_ctx = ctx.clone();
    let reset_accent_ctx = ctx.clone();

    rsx! {
        StackPanel {
            Card { width: WIDTH,
                {section_title("Auto-Launch")}
                Border { margin: (0.0, 12.0, 0.0, 0.0),
                    {checkbox("Start BladeControl when I log in", None, autostart.get(), move |on| {
                        if settings::set_autostart(on).is_ok() { autostart.set(on); }
                    })}
                }
            }
            Card { width: WIDTH,
                {section_title("Appearance")}
                StackPanel { spacing: 12.0, margin: (0.0, 16.0, 0.0, 0.0),
                    {setting_row("Primary color", rsx! {
                        StackPanel { orientation: Orientation::Horizontal, spacing: 4.0,
                            ColorField { target: ColorTarget::Accent }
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
            Card { width: WIDTH,
                {section_title("Performance")}
                Border { margin: (0.0, 12.0, 0.0, 0.0),
                    {checkbox("Always show HyperBoost", Some("Offer HyperBoost even when no cooling pad is connected."), app.always_show_hyperboost, move |on| {
                        hyper_ctx.settings.update(|s| { s.always_show_hyperboost = on; let _ = s.save(); });
                    })}
                }
            }
            Card { width: WIDTH,
                {section_title("Profile")}
                StackPanel { spacing: 12.0, margin: (0.0, 12.0, 0.0, 0.0),
                    {dim_text("Writes every setting of the active profile to the daemon again.", 14.0)}
                    {flat_button("Re-apply active profile", true, true, move || {
                        let active = apply_ctx.store.get_untracked().active.clone();
                        apply_ctx.activate(&active);
                    })}
                }
            }
        }
    }
}

#[component]
fn SettingsGeneral() -> Element {
    rsx! {
        StackPanel {
            Card { width: WIDTH,
                {section_title("About")}
                StackPanel { spacing: 8.0, margin: (0.0, 16.0, 0.0, 0.0),
                    TextBlock { text: "BLADECONTROL", font_size: 20.0, foreground: TEXT }
                    {dim_text(format!("Version {}", env!("CARGO_PKG_VERSION")), 14.0)}
                    {dim_text("Profiles are stored in ~/.local/share/razercontrol/profiles.json. Apply one without the window with: razer-settings --apply <name>", 14.0)}
                    Border { background: TRANSPARENT, cursor: hand(), horizontal_alignment: HorizontalAlignment::Left,
                        on_tapped: move |_| { let _ = std::process::Command::new("xdg-open").arg(REPO_URL).spawn(); },
                        TextBlock { text: REPO_URL, font_size: 14.0, foreground: accent(), text_decorations: TextDecorations::underline() }
                    }
                }
            }
            Card { width: WIDTH,
                {section_title("Smart Fan Curve")}
                Border { margin: (0.0, 12.0, 0.0, 0.0),
                    {dim_text("The cooling pad curve is applied by the daemon, so it keeps working when this app is closed.", 14.0)}
                }
            }
        }
    }
}
