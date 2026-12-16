//! The Synapse-style window: splash screen, top tabs, profile row and pages.

pub mod colorpicker;
pub mod fan;
pub mod icons;
pub mod pages;
pub mod theme;
pub mod widgets;

use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use ferroui_base::input::Key;
use ferroui_base::layout::{HorizontalAlignment, Orientation, VerticalAlignment};
use ferroui_base::media::{FontWeight, TextAlignment};
use ferroui_base::styling::ThemeVariant;
use ferroui_base::threading::{Dispatcher, DispatcherPriority, DispatcherTimer};
use ferroui_base::{CornerRadius, FerroPropertyChangedEventArgs, Size};
use ferroui_controls::primitives::SelectingItemsControl;
use ferroui_controls::{PlacementMode, TopLevel};
use ferroui_view::prelude::*;
use ferroui_view::use_parent_control;
use service::comms::DaemonEvent;
use service::SupportedDevice;

use crate::daemon::{self, CoolingPadState};
use crate::profiles::{Profile, ProfileStore, FAN_MAX_RPM, FAN_MIN_RPM};
use crate::sensors;
use crate::settings::AppSettings;
use crate::status;
use theme::*;
use widgets::*;

const SPLASH_SECS: f64 = 3.0;

/// The client width from which the pages show their cards in two columns:
/// two 600 px cards plus their spacing and the page padding.
const TWO_COLUMN_WIDTH: f64 = 1300.0;

/// What the connected laptop supports.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceInfo {
    pub name: String,
    pub can_boost: bool,
    pub has_logo: bool,
    pub has_battery_optimizer: bool,
    pub has_global_shortcuts: bool,
    /// The firmware only runs Balanced on battery.
    pub battery_balanced_only: bool,
    /// The lowest and highest manual fan speed the firmware accepts.
    pub fan_range: (i32, i32),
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
            has_global_shortcuts: entry.is_some_and(|d| d.has_feature("global_shortcuts")),
            battery_balanced_only: entry.is_some_and(|d| d.has_feature("battery_balanced_only")),
            fan_range: entry
                .and_then(|d| Some((i32::from(*d.fan.first()?), i32::from(*d.fan.get(1)?))))
                .filter(|(lo, hi)| lo < hi)
                .unwrap_or((FAN_MIN_RPM, FAN_MAX_RPM)),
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

    /// Writes the active profile's charge limit if the firmware has another one, which it can
    /// after a power cycle; otherwise charging stops below the limit the app shows.
    pub fn sync_battery_limit(&self) {
        if !self.device.has_battery_optimizer {
            return;
        }
        let profile = self.store.active_profile();
        let wanted = &profile.battery;
        let matches = daemon::get_bho().is_some_and(|(on, limit)| {
            on == wanted.health_optimizer && (!on || limit == wanted.threshold)
        });
        if !matches {
            profile.apply_battery();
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
    Display,
    Customize,
    CoolingPad,
    SettingsApp,
    SettingsGeneral,
    SettingsStatus,
}

impl Page {
    fn is_system(self) -> bool {
        matches!(
            self,
            Page::Performance | Page::Lighting | Page::Battery | Page::Display | Page::Customize
        )
    }

    fn is_settings(self) -> bool {
        matches!(
            self,
            Page::SettingsApp | Page::SettingsGeneral | Page::SettingsStatus
        )
    }
}

/// Shared state every page reads through context.
#[derive(Clone)]
pub struct Ctx {
    /// The UI thread's dispatcher, for handing results back from worker threads.
    dispatcher: Arc<Dispatcher>,
    pub store: Signal<ProfileStore>,
    pub settings: Signal<AppSettings>,
    pub plugged: Signal<bool>,
    pub page: Signal<Page>,
    pub daemon_ok: Signal<bool>,
    pub pad: Signal<CoolingPadState>,
    pub temp: Signal<Option<f64>>,
    pub editing: Signal<bool>,
    pub draft: Signal<String>,
    pub device: Signal<DeviceInfo>,
    pub status: Signal<Vec<status::Check>>,
    pub battery_actual: Signal<Option<(bool, u8)>>,
    pub battery_status: Signal<Option<daemon::BatteryStatus>>,
    pub shortcut_error: Signal<Option<String>>,
    /// True once the window is wide enough for two cards side by side.
    pub wide: Signal<bool>,
}

impl Ctx {
    pub fn shortcuts_enabled(&self) -> bool {
        self.device.get().has_global_shortcuts
            && self.settings.get().global_shortcuts
            && self.daemon_ok.get()
    }

    /// Changes the active profile, saves it and pushes the change to the daemon.
    pub fn edit(
        &self,
        change: impl FnOnce(&mut Profile),
        push: impl FnOnce(&Profile) -> bool + Send + 'static,
    ) {
        self.store.update(|store| {
            let profile = store.active_profile_mut();
            change(profile);
            let _ = store.save();
        });
        let profile = self.store.get_untracked().active_profile().clone();
        self.push_to_daemon(profile, push);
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
        let has_bho = self.device.get_untracked().has_battery_optimizer;
        let pad_present = self.pad.get_untracked().present;
        self.push_to_daemon(profile, move |p| p.apply_all(has_bho, pad_present));
        crate::tray::refresh();
    }

    /// Sends profile settings to the daemon on a background thread, so slider drags and rapid
    /// clicks never block the UI on slow daemon requests. The daemon requests run one after
    /// another; while one is in flight, newer changes replace the queued one.
    fn push_to_daemon(
        &self,
        profile: Profile,
        push: impl FnOnce(&Profile) -> bool + Send + 'static,
    ) {
        type Job = (
            Arc<Dispatcher>,
            Profile,
            Box<dyn FnOnce(&Profile) -> bool + Send>,
        );
        static SENDER: OnceLock<Sender<Job>> = OnceLock::new();
        let tx = SENDER.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<Job>();
            thread::spawn(move || {
                while let Ok(job) = rx.recv() {
                    // Apply the newest job, dropping the ones that became stale meanwhile.
                    let (dispatcher, profile, push) = rx.try_iter().last().unwrap_or(job);
                    push(&profile);
                    let running = daemon::is_running();
                    dispatcher.post(
                        move || {
                            if let Some(ctx) = current_ctx() {
                                ctx.daemon_ok.set(running);
                            }
                        },
                        DispatcherPriority::NORMAL,
                    );
                }
            });
            tx
        });
        let _ = tx.send((self.dispatcher.clone(), profile, Box::new(push)));
    }

    /// Runs blocking daemon queries on a worker thread so the UI stays responsive while the
    /// daemon is busy, then applies the results on the UI thread. The apply closure may use
    /// signals, so it stays on the UI thread; only the query result crosses threads.
    fn read_async<R>(
        &self,
        read: impl FnOnce() -> R + Send + 'static,
        apply: impl FnOnce(R) + 'static,
    ) where
        R: Send + 'static,
    {
        use std::collections::HashMap;
        use std::sync::atomic::{AtomicU64, Ordering};

        type Pending = HashMap<u64, Box<dyn FnOnce(Box<dyn std::any::Any + Send>)>>;
        thread_local! {
            static PENDING: std::cell::RefCell<Pending> = std::cell::RefCell::new(Pending::new());
            static NEXT_ID: AtomicU64 = const { AtomicU64::new(1) };
        }
        let id = NEXT_ID.with(|n| n.fetch_add(1, Ordering::Relaxed));
        PENDING.with(|p| {
            p.borrow_mut().insert(
                id,
                Box::new(move |value: Box<dyn std::any::Any + Send>| {
                    let value = *value.downcast::<R>().expect("read_async result type");
                    apply(value);
                }),
            )
        });
        let dispatcher = self.dispatcher.clone();
        thread::spawn(move || {
            let value: Box<dyn std::any::Any + Send> = Box::new(read());
            dispatcher.post(
                move || {
                    let apply = PENDING.with(|p| p.borrow_mut().remove(&id));
                    if let Some(apply) = apply {
                        apply(value);
                    }
                },
                DispatcherPriority::NORMAL,
            );
        });
    }

    /// Applies what the daemon reported. The smart fan curve itself runs in the daemon.
    fn on_daemon_event(&self, event: daemon::Event) {
        match event {
            daemon::Event::Connected => {
                let was_running = self.daemon_ok.get_untracked();
                self.daemon_ok.set_if_changed(true);
                let notifications = self.settings.get_untracked().shortcut_notifications;
                let ctx = self.clone();
                // The read-back is many daemon requests, so it runs off the UI thread.
                self.read_async(
                    move || {
                        // Things may have changed while it was away.
                        let device = DeviceInfo::detect();
                        let pad = daemon::get_cooling_pad().unwrap_or_default();
                        let battery_actual = daemon::get_bho();
                        let battery_status = daemon::get_battery_status();
                        // Keep the daemon's copy in sync so shortcuts work with the app closed.
                        daemon::set_shortcut_notifications(notifications);
                        (device, pad, battery_actual, battery_status)
                    },
                    move |(device, pad, battery_actual, battery_status)| {
                        ctx.device.set_if_changed(device);
                        ctx.pad.set_if_changed(pad);
                        ctx.battery_actual.set_if_changed(battery_actual);
                        ctx.battery_status.set_if_changed(battery_status);
                        if was_running {
                            return;
                        }
                        status::refresh();
                        // The daemon restarted and lost its state, so write the active profile back.
                        let profile = ctx.store.get_untracked().active_profile().clone();
                        let has_bho = ctx.device.get_untracked().has_battery_optimizer;
                        let pad_present = ctx.pad.get_untracked().present;
                        ctx.push_to_daemon(profile, move |p| p.apply_all(has_bho, pad_present));
                    },
                );
            }
            daemon::Event::Disconnected => {
                self.daemon_ok.set_if_changed(false);
                self.battery_actual.set_if_changed(None);
                self.battery_status.set_if_changed(None);
                status::refresh();
            }
            daemon::Event::Changed(DaemonEvent::CoolingPadChanged) => self.refresh_pad(),
            daemon::Event::Changed(DaemonEvent::BatteryHealthChanged) => {
                self.battery_actual.set_if_changed(daemon::get_bho());
            }
            daemon::Event::Changed(DaemonEvent::BatteryStatusChanged) => {
                self.battery_status
                    .set_if_changed(daemon::get_battery_status());
            }
            daemon::Event::Changed(DaemonEvent::CoolingPadPresetChanged) => {
                // The daemon already runs the preset; only the profile follows it.
                if let Some(index) = daemon::get_cooling_pad_preset() {
                    self.store.update(|store| {
                        store.active_profile_mut().cooling_pad.select_preset(index);
                        let _ = store.save();
                    });
                    crate::tray::refresh();
                }
                self.refresh_pad();
            }
            daemon::Event::Changed(DaemonEvent::ShortcutsStateChanged) => {
                self.sync_active_profile_power();
            }
        }
    }

    fn sync_active_profile_power(&self) {
        let plugged = self.plugged.get_untracked();
        let ac = daemon::ac_index(plugged);
        let ctx = self.clone();
        self.read_async(
            move || {
                (
                    daemon::get_power(ac),
                    daemon::get_fan_rpm(ac),
                    daemon::get_brightness(ac),
                )
            },
            move |(mode, fan_rpm, brightness)| {
                ctx.store.update(|store| {
                    let power = store.active_profile_mut().power_mut(plugged);
                    if let Some(state) = mode {
                        power.mode = state.mode;
                        power.cpu_boost = state.cpu;
                        power.gpu_boost = state.gpu;
                    }
                    if let Some(rpm) = fan_rpm {
                        power.fan_enabled = rpm > 0;
                        if rpm > 0 {
                            power.fan_rpm = rpm;
                        }
                    }
                    if let Some(value) = brightness {
                        power.brightness = value;
                        if value > 0 {
                            power.brightness_saved = value;
                        }
                    }
                    let _ = store.save();
                });
                crate::tray::refresh();
            },
        );
        let ctx = self.clone();
        self.read_async(daemon::get_customize, move |settings| {
            if let Some(settings) = settings {
                ctx.store.update(|store| {
                    store.active_profile_mut().customize.trackpad_enabled =
                        settings.trackpad_enabled;
                    let _ = store.save();
                });
            }
        });
    }

    fn refresh_pad(&self) {
        if let Some(pad) = daemon::get_cooling_pad() {
            self.pad.set_if_changed(pad);
        }
    }

    /// Shows the live temperature on the cooling pad page, while that page is open.
    pub fn watch_temperature(&self) {
        thread_local! {
            static RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }
        if RUNNING.replace(true) {
            return;
        }
        let ctx = self.clone();
        let read = move || {
            if ctx.page.get_untracked() != Page::CoolingPad {
                RUNNING.set(false);
                return false;
            }
            let sensor = ctx
                .store
                .get_untracked()
                .active_profile()
                .cooling_pad
                .curve_sensor;
            if let Some(temp) = sensors::read(sensor) {
                ctx.temp.set_if_changed(Some(temp));
            }
            true
        };
        read();
        DispatcherTimer::run(read, Duration::from_secs(2), DispatcherPriority::NORMAL).detach();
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
        Ok("display") => Page::Display,
        Ok("customize") => Page::Customize,
        Ok("pad") => Page::CoolingPad,
        Ok("settings") => Page::SettingsApp,
        Ok("general") => Page::SettingsGeneral,
        Ok("status") => Page::SettingsStatus,
        _ => Page::Performance,
    }
}

pub fn app(state: AppState) -> Element {
    rsx! { Shell { state: state } }
}

#[component(rerender)]
fn Shell(state: AppState) -> Element {
    let dispatcher = Dispatcher::ui_thread();
    let ctx = Ctx {
        dispatcher: dispatcher.clone(),
        store: use_signal(|| state.store.clone()),
        settings: use_signal(|| state.settings.clone()),
        plugged: use_signal(|| sensors::ac_online().unwrap_or(true)),
        page: use_signal(start_page),
        daemon_ok: use_signal(|| state.daemon_ok),
        pad: use_signal(|| state.pad.clone()),
        temp: use_signal(|| None),
        editing: use_signal(|| false),
        draft: use_signal(String::new),
        device: use_signal(|| state.device.clone()),
        status: use_signal(Vec::new),
        battery_actual: use_signal(|| None),
        battery_status: use_signal(|| None),
        shortcut_error: use_signal(|| None),
        wide: use_signal(|| false),
    };
    provide_context(ctx.clone());

    // Lay the page cards out in two columns once the window is wide enough.
    let window = use_parent_control();
    let wide = ctx.wide;
    use_hook(move || {
        let Some(window) = window else { return };
        let property = TopLevel::client_size_property().as_property();
        // The window lives as long as the app, so the subscription is never dropped.
        window.add_property_changed_handler(Rc::new(
            move |e: &FerroPropertyChangedEventArgs<'_>| {
                if std::ptr::eq(e.property(), property) {
                    if let Some(size) = e.new_value().downcast_ref::<Size>() {
                        wide.set_if_changed(size.width >= TWO_COLUMN_WIDTH);
                    }
                }
            },
        ));
        if let Some(size) = window.get_value_untyped(property).downcast_ref::<Size>() {
            wide.set_if_changed(size.width >= TWO_COLUMN_WIDTH);
        }
    });
    CURRENT.with(|c| *c.borrow_mut() = Some(ctx.clone()));
    let tick = use_signal(|| 0.0_f64);
    let phase = use_signal(|| Phase::Splash);
    provide_context(tick);

    use_hook(move || {
        // Workers report through the UI thread's dispatcher, so nothing needs polling.
        status::start({
            let dispatcher = dispatcher.clone();
            move |checks| {
                dispatcher.post(
                    move || {
                        if let Some(ctx) = current_ctx() {
                            ctx.status.set_if_changed(checks);
                        }
                    },
                    DispatcherPriority::NORMAL,
                )
            }
        });
        daemon::watch(move |event| {
            dispatcher.post(
                move || {
                    if let Some(ctx) = current_ctx() {
                        ctx.on_daemon_event(event);
                    }
                },
                DispatcherPriority::NORMAL,
            )
        });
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
            {items}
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
    let text = if daemon::connection() == daemon::Connection::Incompatible {
        "The daemon is from another BladeControl version. Changes are saved but not applied. Update both, then run: systemctl --user restart razercontrol"
    } else {
        "Daemon not running. Changes are saved but not applied. Start it with: systemctl --user start razercontrol"
    };
    rsx! {
        Border { background: WARNING, padding: (16.0, 9.0),
            TextBlock { text: text,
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
    let settings_badge = badge_color(&ctx.status.get());
    let device_label = ctx.device.get().name.to_uppercase().replace("RAZER ", "");
    let top_tab = |label: String,
                   glyph: String,
                   selected: bool,
                   target: Page,
                   badge: Option<&'static str>| {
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
                            if let Some(badge) = badge { {badge_dot(badge)} }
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
                {top_tab(device_label, icons::laptop(), page.is_system(), Page::Performance, None)}
                if pad_present { {top_tab("LAPTOP COOLING PAD".to_string(), icons::plug(), page == Page::CoolingPad, Page::CoolingPad, None)} }
                {top_tab("SETTINGS".to_string(), icons::gear(), page.is_settings(), Page::SettingsApp, settings_badge)}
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
                TextBlock { Grid.column: 1, text: ctx.device.get().name.to_uppercase(), font_size: 17.0, letter_spacing: 2.0, foreground: TEXT }
            }
        }
    }
}

/// The color of the problem badge, or None while every check passes.
fn badge_color(checks: &[status::Check]) -> Option<&'static str> {
    match status::worst(checks) {
        status::Level::Error => Some(ERROR),
        status::Level::Warning => Some(WARNING),
        status::Level::Ok | status::Level::Info => None,
    }
}

fn badge_dot(color: &'static str) -> Element {
    rsx! { Border { width: 9.0, height: 9.0, corner_radius: 4.5, background: color, vertical_alignment: VerticalAlignment::Center } }
}

fn nav_pill(
    ctx: &Ctx,
    label: &str,
    selected: bool,
    target: Page,
    badge: Option<&'static str>,
) -> Element {
    let page = ctx.page;
    rsx! {
        Border { key: label, background: if selected { accent() } else { TRANSPARENT }, corner_radius: 16.0, padding: (18.0, 6.0), margin: (4.0, 0.0),
            cursor: hand(), on_tapped: move |_| page.set(target),
            StackPanel { orientation: Orientation::Horizontal, spacing: 8.0,
                TextBlock { text: label, font_size: 14.0, foreground: if selected { "#000000" } else { TEXT } }
                if let Some(badge) = badge { {badge_dot(badge)} }
            }
        }
    }
}

const MENU_ADD: usize = 0;
const MENU_RENAME: usize = 1;
const MENU_DUPLICATE: usize = 2;
const MENU_DELETE: usize = 3;
const MENU_WIDTH: f64 = 190.0;

/// One row of the profile menu, highlighted while the pointer is over it.
fn menu_item(
    index: usize,
    label: &str,
    enabled: bool,
    hover: Signal<Option<usize>>,
    on_click: impl Fn() + 'static,
) -> Element {
    let hovered = enabled && hover.get() == Some(index);
    rsx! {
        Border { key: index, background: if hovered { "#2B2B2B" } else { TRANSPARENT }, padding: (16.0, 8.0),
            cursor: if enabled { Some(hand()) } else { None },
            on_pointer_entered: move |_| hover.set(Some(index)),
            on_pointer_exited: move |_| hover.set(None),
            on_tapped: move |_| if enabled { on_click() },
            TextBlock { text: label, font_size: 15.0, foreground: if enabled { TEXT } else { TEXT_DIM } }
        }
    }
}

fn menu_separator() -> Element {
    rsx! { Border { height: 1.0, background: DIVIDER, margin: (0.0, 3.0) } }
}

#[component(rerender)]
fn ProfileBar() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let (editing, draft) = (ctx.editing, ctx.draft);
    let menu_open = use_signal(|| false);
    let delete_open = use_signal(|| false);
    let hover = use_signal(|| None::<usize>);
    let page = ctx.page.get();
    let store = ctx.store.get();
    let names = store.names();
    let selected = names.iter().position(|n| *n == store.active).unwrap_or(0) as i32;
    let can_delete = names.len() > 1;

    let select_ctx = ctx.clone();
    let select_names = names.clone();
    let rename_ctx = ctx.clone();
    let add_ctx = ctx.clone();
    let dup_ctx = ctx.clone();
    let del_ctx = ctx.clone();
    let active_name = store.active.clone();
    let commit_rename = move |ctx: &Ctx| {
        let name = draft.get_untracked();
        if !name.trim().is_empty() {
            ctx.store.update(|s| {
                s.rename_active(name.trim());
                let _ = s.save();
            });
            crate::tray::refresh();
        }
        editing.set(false);
    };

    let mut nav: Vec<Element> = Vec::new();
    if page.is_system() {
        if ctx.device.get().has_global_shortcuts {
            nav.push(nav_pill(
                &ctx,
                "CUSTOMIZE",
                page == Page::Customize,
                Page::Customize,
                None,
            ));
        }
        nav.push(nav_pill(
            &ctx,
            "PERFORMANCE",
            page == Page::Performance,
            Page::Performance,
            None,
        ));
        nav.push(nav_pill(
            &ctx,
            "DISPLAY",
            page == Page::Display,
            Page::Display,
            None,
        ));
        if ctx.device.get().has_battery_optimizer {
            nav.push(nav_pill(
                &ctx,
                "BATTERY",
                page == Page::Battery,
                Page::Battery,
                None,
            ));
        }
        nav.push(nav_pill(
            &ctx,
            "LIGHTING",
            page == Page::Lighting,
            Page::Lighting,
            None,
        ));
    } else if page.is_settings() {
        nav.push(nav_pill(
            &ctx,
            "APP",
            page == Page::SettingsApp,
            Page::SettingsApp,
            None,
        ));
        nav.push(nav_pill(
            &ctx,
            "GENERAL",
            page == Page::SettingsGeneral,
            Page::SettingsGeneral,
            None,
        ));
        nav.push(nav_pill(
            &ctx,
            "STATUS",
            page == Page::SettingsStatus,
            Page::SettingsStatus,
            badge_color(&ctx.status.get()),
        ));
    }

    let selector = if editing.get() {
        let save_ctx = ctx.clone();
        rsx! {
            StackPanel { orientation: Orientation::Horizontal, spacing: 8.0,
                TextBox { min_width: 220.0, text: draft.two_way(),
                    on_key_down: move |e| match e.key {
                        Key::Return => commit_rename(&rename_ctx),
                        Key::Escape => editing.set(false),
                        _ => {}
                    }
                }
                {flat_button("Save", true, true, move || commit_rename(&save_ctx))}
                {flat_button("Cancel", false, true, move || editing.set(false))}
            }
        }
    } else {
        rsx! {
            ComboBox { key: names.join("\u{1f}"), min_width: 200.0, selected_index: selected,
                on_changed(SelectingItemsControl::selected_index_property(), move |index: &i32| {
                    if let Some(name) = select_names.get(*index as usize) {
                        if *name != select_ctx.store.get_untracked().active {
                            select_ctx.activate(name);
                        }
                    }
                }),
                for name in names.iter() { {name.clone()} }
            }
        }
    };

    let menu = rsx! {
        Border { background: "#0E0E0E", border_brush: BORDER, border_thickness: 1.0, width: MENU_WIDTH, padding: (0.0, 3.0),
            StackPanel {
                {menu_item(MENU_ADD, "Add", true, hover, move || {
                    menu_open.set(false);
                    let mut name = String::new();
                    add_ctx.store.update(|s| {
                        name = s.add(Profile::from_daemon(&crate::profiles::default_profile_name()));
                        let _ = s.save();
                    });
                    add_ctx.activate(&name);
                })}
                {menu_separator()}
                {menu_item(MENU_RENAME, "Rename", true, hover, move || {
                    menu_open.set(false);
                    draft.set(active_name.clone());
                    editing.set(true);
                })}
                {menu_item(MENU_DUPLICATE, "Duplicate", true, hover, move || {
                    menu_open.set(false);
                    dup_ctx.store.update(|s| { s.duplicate_active(); let _ = s.save(); });
                    crate::tray::refresh();
                })}
                {menu_separator()}
                {menu_item(MENU_DELETE, "Delete", can_delete, hover, move || {
                    menu_open.set(false);
                    delete_open.set(true);
                })}
            }
        }
    };

    let delete_popup = rsx! {
        Border { background: "#111111", border_brush: ERROR, border_thickness: 1.0, width: 360.0, padding: (28.0, 22.0),
            StackPanel { spacing: 18.0,
                TextBlock { text: "DELETE PROFILE", font_size: 15.0, foreground: ERROR, horizontal_alignment: HorizontalAlignment::Center }
                TextBlock { text: "You're about to delete this profile. All settings in this profile will be deleted.",
                    font_size: 15.0, foreground: TEXT, text_wrapping: ferroui_base::media::TextWrapping::Wrap, text_alignment: TextAlignment::Center }
                Border { background: ERROR, padding: (28.0, 8.0), horizontal_alignment: HorizontalAlignment::Center, cursor: hand(),
                    on_tapped: move |_| {
                        delete_open.set(false);
                        del_ctx.store.update(|s| { s.delete_active(); let _ = s.save(); });
                        let active = del_ctx.store.get_untracked().active.clone();
                        del_ctx.activate(&active);
                    },
                    TextBlock { text: "REMOVE", font_size: 14.0, foreground: "#FFFFFF" }
                }
            }
        }
    };

    rsx! {
        Border { background: BACKGROUND, padding: (16.0, 10.0), border_brush: DIVIDER, border_thickness: (0.0, 0.0, 0.0, 1.0),
            Grid { column_definitions: "*,Auto,*",
                StackPanel { orientation: Orientation::Horizontal, spacing: 8.0, horizontal_alignment: HorizontalAlignment::Left,
                    {selector}
                    Grid {
                        Border { padding: (12.0, 6.0), background: TRANSPARENT, cursor: hand(), on_tapped: move |_| menu_open.update(|o| *o = !*o),
                            border_brush: if menu_open.get() { accent() } else { TRANSPARENT }, border_thickness: 1.0,
                            TextBlock { text: "•••", font_size: 18.0, foreground: TEXT }
                        }
                        Popup { placement: PlacementMode::BottomEdgeAlignedLeft, is_open: menu_open.two_way(), is_light_dismiss_enabled: true,
                            {menu}
                        }
                        Popup { placement: PlacementMode::BottomEdgeAlignedLeft, is_open: delete_open.two_way(), is_light_dismiss_enabled: true,
                            {delete_popup}
                        }
                    }
                }
                StackPanel { Grid.column: 1, orientation: Orientation::Horizontal, horizontal_alignment: HorizontalAlignment::Center, vertical_alignment: VerticalAlignment::Center,
                    {nav}
                }
            }
        }
    }
}
