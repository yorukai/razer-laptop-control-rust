//! The Synapse-style window: splash screen, top tabs, profile row and pages.

pub mod colorpicker;
pub mod fan;
pub mod icons;
pub mod pages;
pub mod theme;
pub mod widgets;

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ferroui_base::layout::{HorizontalAlignment, Orientation, VerticalAlignment};
use ferroui_base::media::FontWeight;
use ferroui_base::styling::ThemeVariant;
use ferroui_base::threading::{DispatcherPriority, DispatcherTimer};
use ferroui_base::CornerRadius;
use ferroui_controls::primitives::SelectingItemsControl;
use ferroui_view::prelude::*;
use service::SupportedDevice;

use crate::daemon::{self, CoolingPadState};
use crate::profiles::{self, Profile, ProfileStore};
use crate::sensors;
use crate::settings::AppSettings;
use theme::*;
use widgets::*;

const SPLASH_SECS: f64 = 3.0;

/// What the connected laptop supports.
#[derive(Clone, Debug)]
pub struct DeviceInfo {
    pub name: String,
    pub can_boost: bool,
    pub has_logo: bool,
    pub has_battery_optimizer: bool,
}

impl DeviceInfo {
    fn detect() -> DeviceInfo {
        let name = daemon::device_name();
        let known: Vec<SupportedDevice> =
            serde_json::from_str(&service::get_device_data()).unwrap_or_default();
        let entry = name
            .as_ref()
            .and_then(|n| known.iter().find(|d| &d.name == n));
        DeviceInfo {
            name: name.clone().unwrap_or_else(|| "No device connected".into()),
            can_boost: entry.is_some_and(|d| d.can_boost()),
            has_logo: entry.is_some_and(|d| d.has_logo()),
            has_battery_optimizer: daemon::get_bho().is_some(),
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    store: ProfileStore,
    device: DeviceInfo,
    daemon_ok: bool,
    pad: CoolingPadState,
    settings: AppSettings,
}

impl AppState {
    pub fn settings(&self) -> &AppSettings {
        &self.settings
    }

    pub fn load() -> AppState {
        let daemon_ok = daemon::is_running();
        let device = DeviceInfo::detect();
        let store = ProfileStore::load().unwrap_or_else(|| {
            let store = ProfileStore {
                active: "Default".into(),
                profiles: vec![Profile::from_daemon("Default")],
            };
            let _ = store.save();
            store
        });
        let pad = daemon::get_cooling_pad().unwrap_or_default();
        AppState {
            store,
            device,
            daemon_ok,
            pad,
            settings: AppSettings::load(),
        }
    }

    pub fn apply_by_name(&self, name: &str) -> bool {
        match self.store.get(name) {
            Some(profile) => profile.apply_all(self.device.has_battery_optimizer, self.pad.present),
            None => {
                eprintln!("No profile named '{name}'");
                false
            }
        }
    }

    pub fn print_profiles(&self) {
        for name in self.store.names() {
            println!(
                "{}{name}",
                if name == self.store.active {
                    "* "
                } else {
                    "  "
                }
            );
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Performance,
    Lighting,
    Battery,
    CoolingPad,
    SettingsApp,
    SettingsGeneral,
}

impl Page {
    fn is_system(self) -> bool {
        matches!(self, Page::Performance | Page::Lighting | Page::Battery)
    }

    fn is_settings(self) -> bool {
        matches!(self, Page::SettingsApp | Page::SettingsGeneral)
    }
}

/// Shared state every page reads through context.
#[derive(Clone)]
pub struct Ctx {
    pub store: Signal<ProfileStore>,
    pub settings: Signal<AppSettings>,
    pub plugged: Signal<bool>,
    pub page: Signal<Page>,
    pub daemon_ok: Signal<bool>,
    pub pad: Signal<CoolingPadState>,
    pub temp: Signal<Option<f64>>,
    pub editing: Signal<bool>,
    pub draft: Signal<String>,
    pub device: DeviceInfo,
}

impl Ctx {
    /// Changes the active profile, saves it and pushes the change to the daemon.
    pub fn edit(&self, change: impl FnOnce(&mut Profile), push: impl FnOnce(&Profile) -> bool) {
        let mut ok = true;
        self.store.update(|store| {
            let profile = store.active_profile_mut();
            change(profile);
            ok = push(profile);
            let _ = store.save();
        });
        let _ = ok;
        self.daemon_ok.set(daemon::is_running());
        crate::tray::refresh();
    }

    /// Switches profile and writes all of its settings to the daemon.
    pub fn activate(&self, name: &str) {
        self.store.update(|store| {
            if store.get(name).is_some() {
                store.active = name.to_string();
                let _ = store.save();
            }
        });
        let profile = self.store.get_untracked().active_profile().clone();
        profile.apply_all(
            self.device.has_battery_optimizer,
            self.pad.get_untracked().present,
        );
        self.daemon_ok.set(daemon::is_running());
        crate::tray::refresh();
    }

    /// Runs every two seconds: polls the cooling pad and drives its smart fan curve.
    fn poll(&self, last_rpm: &Cell<i32>) {
        let was_running = self.daemon_ok.get_untracked();
        let running = daemon::is_running();
        self.daemon_ok.set_if_changed(running);
        if let Some(pad) = daemon::get_cooling_pad() {
            let reconnected = pad.present && !self.pad.get_untracked().present;
            self.pad.set_if_changed(pad);
            if reconnected {
                last_rpm.set(0);
            }
        }
        if running && !was_running {
            // The daemon restarted and lost its state, so write the active profile back.
            let profile = self.store.get_untracked().active_profile().clone();
            profile.apply_all(
                self.device.has_battery_optimizer,
                self.pad.get_untracked().present,
            );
            last_rpm.set(0);
        }
        let pad = self
            .store
            .get_untracked()
            .active_profile()
            .cooling_pad
            .clone();
        let curve_active = self.pad.get_untracked().present && pad.fan_enabled && pad.fan_curve;
        if !curve_active && self.page.get_untracked() != Page::CoolingPad {
            return;
        }
        let Some(temp) = sensors::read(pad.curve_sensor) else {
            return;
        };
        self.temp.set_if_changed(Some(temp));
        if !curve_active {
            return;
        }
        let rpm = profiles::curve_rpm_at(pad.curve(), temp);
        if (rpm - last_rpm.get()).abs() >= 100 {
            last_rpm.set(rpm);
            daemon::set_cooling_pad_fan(rpm);
        }
    }
}

thread_local! {
    static CURRENT: std::cell::RefCell<Option<Ctx>> = const { std::cell::RefCell::new(None) };
}

/// The shared state of the running window, for code outside the component tree (the tray menu).
pub fn current_ctx() -> Option<Ctx> {
    CURRENT.with(|c| c.borrow().clone())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Splash,
    Main,
}

/// `RAZER_SETTINGS_PAGE` opens a page directly, which is handy for screenshots.
fn start_page() -> Page {
    match std::env::var("RAZER_SETTINGS_PAGE").as_deref() {
        Ok("lighting") => Page::Lighting,
        Ok("battery") => Page::Battery,
        Ok("pad") => Page::CoolingPad,
        Ok("settings") => Page::SettingsApp,
        Ok("general") => Page::SettingsGeneral,
        _ => Page::Performance,
    }
}

pub fn app(state: AppState) -> Element {
    rsx! { Shell { state: state } }
}

#[component(rerender)]
fn Shell(state: AppState) -> Element {
    let ctx = Ctx {
        store: use_signal(|| state.store.clone()),
        settings: use_signal(|| state.settings.clone()),
        plugged: use_signal(|| sensors::ac_online().unwrap_or(true)),
        page: use_signal(start_page),
        daemon_ok: use_signal(|| state.daemon_ok),
        pad: use_signal(|| state.pad.clone()),
        temp: use_signal(|| None),
        editing: use_signal(|| false),
        draft: use_signal(String::new),
        device: state.device.clone(),
    };
    provide_context(ctx.clone());
    CURRENT.with(|c| *c.borrow_mut() = Some(ctx.clone()));
    let tick = use_signal(|| 0.0_f64);
    let phase = use_signal(|| Phase::Splash);
    provide_context(tick);

    let poll_ctx = ctx.clone();
    use_hook(move || {
        let started = Instant::now();
        DispatcherTimer::run(
            move || {
                let elapsed = started.elapsed().as_secs_f64();
                if elapsed >= SPLASH_SECS {
                    phase.set(Phase::Main);
                    return false;
                }
                tick.set(elapsed);
                true
            },
            Duration::from_millis(16),
            DispatcherPriority::NORMAL,
        )
        .detach();
        let last_rpm = Rc::new(Cell::new(0));
        DispatcherTimer::run(
            move || {
                poll_ctx.poll(&last_rpm);
                true
            },
            Duration::from_secs(2),
            DispatcherPriority::NORMAL,
        )
        .detach();
    });

    let content = match phase.get() {
        Phase::Splash => rsx! { Splash {} },
        Phase::Main => rsx! { MainWindow {} },
    };
    let accent_key = hex(ctx.settings.get().accent);
    rsx! { ThemeVariantScope { requested_theme_variant: ThemeVariant::dark(), key: accent_key, {content} } }
}

/// Three dots whose sizes pulse smoothly in a travelling wave.
fn dots(t: f64, base: f64) -> Element {
    let items: Vec<Element> = (0..3)
        .map(|i| {
            let phase = t * 1.1 - f64::from(i) * 0.22;
            let wave = 0.5 + 0.5 * (phase * std::f64::consts::TAU).cos();
            let size = base * (0.4 + 0.6 * wave);
            rsx! {
                Border { key: i, width: base, height: base,
                    Border { width: size, height: size, corner_radius: size / 2.0, background: "#0B0B0B",
                        horizontal_alignment: HorizontalAlignment::Center, vertical_alignment: VerticalAlignment::Center }
                }
            }
        })
        .collect();
    rsx! {
        StackPanel { orientation: Orientation::Horizontal, spacing: 10.0, horizontal_alignment: HorizontalAlignment::Center, height: base,
            for item in items { {item} }
        }
    }
}

#[component(rerender)]
fn Splash() -> Element {
    let tick = use_context::<Signal<f64>>().expect("tick").get();
    let progress = (tick / SPLASH_SECS).clamp(0.0, 1.0);
    rsx! {
        Grid { row_definitions: "*,Auto", background: accent(),
            StackPanel { orientation: Orientation::Horizontal, horizontal_alignment: HorizontalAlignment::Center, vertical_alignment: VerticalAlignment::Center,
                TextBlock { text: "Blade", font_size: 76.0, font_weight: FontWeight::Bold, foreground: "#FFFFFF" }
                TextBlock { text: "Control", font_size: 76.0, font_weight: FontWeight::Bold, foreground: "#0B0B0B" }
            }
            StackPanel { Grid.row: 1, spacing: 28.0, margin: (0.0, 0.0, 0.0, 48.0),
                {dots(tick, 18.0)}
                Border { width: 420.0, height: 4.0, background: accent_dark(), horizontal_alignment: HorizontalAlignment::Center,
                    Border { width: 420.0 * progress, horizontal_alignment: HorizontalAlignment::Left, background: "#0B0B0B" }
                }
            }
        }
    }
}

/// A warning strip at the bottom of the window, shown only while the daemon is unreachable.
#[component(rerender)]
fn DaemonBar() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    if ctx.daemon_ok.get() {
        return rsx! { Border {} };
    }
    rsx! {
        Border { background: WARNING, padding: (16.0, 9.0),
            TextBlock { text: "Daemon not running. Changes are saved but not applied. Start it with: systemctl --user start razercontrol",
                font_size: 13.0, foreground: "#0B0B0B", horizontal_alignment: HorizontalAlignment::Center }
        }
    }
}

#[component(rerender)]
fn MainWindow() -> Element {
    rsx! {
        Grid { row_definitions: "Auto,Auto,Auto,*,Auto", background: BACKGROUND,
            TopBar {}
            Border { Grid.row: 1, TitleBar {} }
            Border { Grid.row: 2, ProfileBar {} }
            ScrollViewer { Grid.row: 3,
                Border { padding: (24.0, 24.0, 24.0, 8.0), pages::PageHost {} }
            }
            Border { Grid.row: 4, DaemonBar {} }
        }
    }
}

#[component(rerender)]
fn TopBar() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let page = ctx.page.get();
    let pad_present = ctx.pad.get().present;
    let device_label = ctx.device.name.to_uppercase().replace("RAZER ", "");
    let top_tab = |label: String, glyph: String, selected: bool, target: Page| {
        let page_signal = ctx.page;
        let color = if selected { TEXT } else { TEXT_DIM };
        rsx! {
            Border { key: label.clone(), background: TOP_BAR, margin: (4.0, 7.0, 4.0, 0.0), cursor: hand(), on_tapped: move |_| page_signal.set(target),
                Border { background: if selected { BACKGROUND } else { TOP_BAR }, corner_radius: CornerRadius::new(7.0, 7.0, 0.0, 0.0),
                    border_brush: if selected { accent_dark() } else { TOP_BAR }, border_thickness: (1.0, 0.0, 1.0, 0.0),
                    Border { border_brush: if selected { accent() } else { TOP_BAR }, border_thickness: (0.0, 2.0, 0.0, 0.0), corner_radius: CornerRadius::new(7.0, 7.0, 0.0, 0.0), padding: (18.0, 0.0),
                        StackPanel { orientation: Orientation::Horizontal, spacing: 10.0, vertical_alignment: VerticalAlignment::Center,
                            {icons::icon(&glyph, color, 20.0)}
                            TextBlock { text: label, font_size: 14.0, foreground: color, vertical_alignment: VerticalAlignment::Center }
                        }
                    }
                }
            }
        }
    };
    rsx! {
        Border { background: TOP_BAR, height: 52.0,
            StackPanel { orientation: Orientation::Horizontal, margin: (12.0, 0.0, 0.0, 0.0),
                StackPanel { orientation: Orientation::Horizontal, vertical_alignment: VerticalAlignment::Center, margin: (0.0, 0.0, 20.0, 0.0),
                    TextBlock { text: "Blade", font_size: 20.0, font_weight: FontWeight::Bold, foreground: TEXT }
                    TextBlock { text: "Control", font_size: 20.0, font_weight: FontWeight::Bold, foreground: accent() }
                }
                {top_tab(device_label, icons::laptop(), page.is_system(), Page::Performance)}
                if pad_present { {top_tab("LAPTOP COOLING PAD".to_string(), icons::plug(), page == Page::CoolingPad, Page::CoolingPad)} }
                {top_tab("SETTINGS".to_string(), icons::gear(), page.is_settings(), Page::SettingsApp)}
            }
        }
    }
}

#[component(rerender)]
fn TitleBar() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    rsx! {
        Border { background: NAV_BAR, padding: (16.0, 8.0),
            Grid { column_definitions: "*,Auto,*",
                TextBlock { Grid.column: 1, text: ctx.device.name.to_uppercase(), font_size: 17.0, letter_spacing: 2.0, foreground: TEXT }
            }
        }
    }
}

fn nav_pill(ctx: &Ctx, label: &str, selected: bool, target: Page) -> Element {
    let page = ctx.page;
    rsx! {
        Border { key: label, background: if selected { accent() } else { TRANSPARENT }, corner_radius: 16.0, padding: (18.0, 6.0), margin: (4.0, 0.0),
            cursor: hand(), on_tapped: move |_| page.set(target),
            TextBlock { text: label, font_size: 14.0, foreground: if selected { "#000000" } else { TEXT } }
        }
    }
}

#[component(rerender)]
fn ProfileBar() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let (editing, draft) = (ctx.editing, ctx.draft);
    let page = ctx.page.get();
    let store = ctx.store.get();
    let names = store.names();
    let selected = names.iter().position(|n| *n == store.active).unwrap_or(0) as i32;
    let can_delete = names.len() > 1;

    let select_ctx = ctx.clone();
    let select_names = names.clone();
    let rename_ctx = ctx.clone();
    let new_ctx = ctx.clone();
    let dup_ctx = ctx.clone();
    let del_ctx = ctx.clone();
    let active_name = store.active.clone();

    let mut nav: Vec<Element> = Vec::new();
    if page.is_system() {
        nav.push(nav_pill(
            &ctx,
            "PERFORMANCE",
            page == Page::Performance,
            Page::Performance,
        ));
        nav.push(nav_pill(
            &ctx,
            "LIGHTING",
            page == Page::Lighting,
            Page::Lighting,
        ));
        if ctx.device.has_battery_optimizer {
            nav.push(nav_pill(
                &ctx,
                "BATTERY",
                page == Page::Battery,
                Page::Battery,
            ));
        }
    } else if page.is_settings() {
        nav.push(nav_pill(
            &ctx,
            "APP",
            page == Page::SettingsApp,
            Page::SettingsApp,
        ));
        nav.push(nav_pill(
            &ctx,
            "GENERAL",
            page == Page::SettingsGeneral,
            Page::SettingsGeneral,
        ));
    }

    rsx! {
        Border { background: BACKGROUND, padding: (16.0, 10.0), border_brush: DIVIDER, border_thickness: (0.0, 0.0, 0.0, 1.0),
            StackPanel { spacing: 10.0,
                Grid { column_definitions: "*,Auto,*",
                    StackPanel { orientation: Orientation::Horizontal, spacing: 8.0, horizontal_alignment: HorizontalAlignment::Left,
                        ComboBox { min_width: 200.0, selected_index: selected,
                            on_changed(SelectingItemsControl::selected_index_property(), move |index: &i32| {
                                if let Some(name) = select_names.get(*index as usize) {
                                    if *name != select_ctx.store.get_untracked().active {
                                        select_ctx.activate(name);
                                    }
                                }
                            }),
                            for name in names.iter() { {name.clone()} }
                        }
                        Border { padding: (12.0, 6.0), background: TRANSPARENT, cursor: hand(), on_tapped: move |_| {
                            if !editing.get_untracked() { draft.set(active_name.clone()); }
                            editing.update(|e| *e = !*e);
                        },
                            TextBlock { text: "•••", font_size: 18.0, foreground: TEXT }
                        }
                    }
                    StackPanel { Grid.column: 1, orientation: Orientation::Horizontal, horizontal_alignment: HorizontalAlignment::Center, vertical_alignment: VerticalAlignment::Center,
                        for pill in nav { {pill} }
                    }
                }
                if editing.get() {
                    StackPanel { orientation: Orientation::Horizontal, spacing: 8.0,
                        TextBox { min_width: 220.0, text: draft.two_way() }
                        {flat_button("Rename", true, true, move || {
                            let name = draft.get_untracked();
                            if !name.trim().is_empty() {
                                rename_ctx.store.update(|s| { s.rename_active(name.trim()); let _ = s.save(); });
                            }
                        })}
                        {flat_button("New", false, true, move || {
                            let base = Profile::from_daemon("New profile");
                            new_ctx.store.update(|s| { let name = s.add(base); s.active = name; let _ = s.save(); });
                        })}
                        {flat_button("Duplicate", false, true, move || {
                            dup_ctx.store.update(|s| { let name = s.duplicate_active(); s.active = name; let _ = s.save(); });
                        })}
                        {flat_button("Delete", false, can_delete, move || {
                            del_ctx.store.update(|s| { s.delete_active(); let _ = s.save(); });
                            let active = del_ctx.store.get_untracked().active.clone();
                            del_ctx.activate(&active);
                        })}
                    }
                }
            }
        }
    }
}
