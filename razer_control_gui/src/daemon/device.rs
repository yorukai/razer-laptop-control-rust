// mod kbd;
use crate::battery;
use crate::config;
use crate::dbus_mutter_idlemonitor;
use crate::events;
use dbus::blocking::Connection;
use hidapi::HidApi;
use razer_laptop::razer_devices;
use razer_laptop::razer_hidapi::RazerHidapi;
use razer_laptop::razer_hidapi::RazerPacket;
use service::comms::{
    BatteryStatus, ChargeState, CustomizeSettings, DaemonEvent, LimitRestore, ShortcutNotifications,
};
use service::SupportedDevice;
use std::{ffi::CString, io, time};

use log::*;
/// The UPower object paths of the AC adapter and the battery. UPower derives them from the
/// sysfs names, which differ between laptops (AC0, ADP1, BAT0, BAT1, ...).
pub fn upower_paths() -> &'static (String, String) {
    static PATHS: std::sync::LazyLock<(String, String)> = std::sync::LazyLock::new(|| {
        let read = |name: &str, file: &str| {
            std::fs::read_to_string(format!("/sys/class/power_supply/{name}/{file}"))
                .unwrap_or_default()
        };
        let (mut ac, mut battery) = (None::<String>, None::<String>);
        let mut names: Vec<String> = std::fs::read_dir("/sys/class/power_supply")
            .map(|dir| {
                dir.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        for name in names {
            match read(&name, "type").trim() {
                "Mains" if ac.is_none() || name.starts_with("AC") || name.starts_with("ADP") => {
                    ac = Some(name)
                }
                // Batteries of peripherals (mice, headsets) have the scope "Device".
                "Battery" if battery.is_none() && read(&name, "scope").trim() != "Device" => {
                    battery = Some(name)
                }
                _ => {}
            }
        }
        let path = |kind: &str, name: Option<String>, default: &str| {
            let name: String = name
                .unwrap_or_else(|| default.into())
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            format!("/org/freedesktop/UPower/devices/{kind}_{name}")
        };
        (
            path("line_power", ac, "AC0"),
            path("battery", battery, "BAT0"),
        )
    });
    &PATHS
}

/// Whether the laptop runs on AC. Asks UPower and falls back to sysfs while UPower is not
/// available, for example early at boot.
pub fn ac_online() -> Option<bool> {
    let upower = Connection::new_system().ok().and_then(|dbus_system| {
        use battery::OrgFreedesktopUPowerDevice;
        dbus_system
            .with_proxy(
                "org.freedesktop.UPower",
                upower_paths().0.as_str(),
                time::Duration::from_millis(5000),
            )
            .online()
            .ok()
    });
    upower.or_else(|| {
        std::fs::read_dir("/sys/class/power_supply")
            .ok()?
            .flatten()
            .filter(|entry| {
                std::fs::read_to_string(entry.path().join("type"))
                    .is_ok_and(|t| t.trim() == "Mains")
            })
            .find_map(|entry| std::fs::read_to_string(entry.path().join("online")).ok())
            .map(|online| online.trim() == "1")
    })
}

/// The laptop battery from sysfs. Batteries of other devices, like a wireless mouse, have the
/// scope "Device".
pub fn read_battery() -> Option<BatteryStatus> {
    let read = |path: &std::path::Path, name: &str| {
        std::fs::read_to_string(path.join(name))
            .ok()
            .map(|value| value.trim().to_string())
    };
    let number = |path: &std::path::Path, name: &str| read(path, name)?.parse::<f64>().ok();
    let supplies: Vec<_> = std::fs::read_dir("/sys/class/power_supply")
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    let battery = supplies.iter().find(|path| {
        read(path, "type").as_deref() == Some("Battery")
            && read(path, "scope").as_deref() != Some("Device")
            && read(path, "present").as_deref() != Some("0")
    })?;
    let plugged_in = supplies.iter().any(|path| {
        read(path, "type").as_deref() == Some("Mains")
            && read(path, "online").as_deref() == Some("1")
    });
    let state = match read(battery, "status").as_deref() {
        Some("Charging") => ChargeState::Charging,
        Some("Discharging") => ChargeState::Discharging,
        Some("Not charging") => ChargeState::NotCharging,
        Some("Full") => ChargeState::Full,
        _ => ChargeState::Unknown,
    };
    // In µW, or µA times µV.
    let power = number(battery, "power_now")
        .or_else(|| Some(number(battery, "current_now")? * number(battery, "voltage_now")? / 1e6));
    Some(BatteryStatus {
        percentage: number(battery, "capacity")?.clamp(0.0, 100.0) as u8,
        state,
        plugged_in,
        power_watts: power.map(|microwatts| (microwatts.abs() / 1e6) as f32),
        limit_restored: None,
        full_charge_once: false,
    })
}

/// Enumerates the HID interfaces of connected cooling pads.
pub fn scan_cooling_pads() -> Option<(HidApi, Vec<(CString, i32)>)> {
    let hid_api = match HidApi::new() {
        Ok(hid_api) => hid_api,
        Err(error) => {
            error!("Failed to refresh cooling pad state: {error}");
            return None;
        }
    };
    let candidates = hid_api
        .device_list()
        .filter(|device| {
            device.vendor_id() == CoolingPad::VENDOR_ID
                && device.product_id() == CoolingPad::PRODUCT_ID
        })
        .map(|device| (CString::from(device.path()), device.interface_number()))
        .collect();
    Some((hid_api, candidates))
}

/// Clients pick the battery (0) or AC (1) settings; anything else is rejected.
fn valid_ac(ac: usize) -> bool {
    ac <= 1
}

pub struct DeviceManager {
    pub device: Option<RazerLaptop>,
    cooling_pad: Option<CoolingPad>,
    cooling_pad_restore_pending: bool,
    /// The speed last written to the pad, which the smart fan curve ramps from. None when it
    /// is unknown, e.g. right after the pad connected.
    pad_rpm: Option<i32>,
    curve_ticked: Option<time::Instant>,
    curve_ramping: bool,
    curve_force_write: bool,
    curve_generation: u64,
    curve_sensor_missing: bool,
    supported_devices: Vec<SupportedDevice>,
    pub config: Option<config::Configuration>,
    pub idle_id: u32,
    pub active_id: u32,
    add_active: bool,
    pub change_idle: bool,
    last_bho_restore: Option<LimitRestore>,
}

impl DeviceManager {
    pub fn new() -> DeviceManager {
        DeviceManager {
            device: None,
            cooling_pad: None,
            cooling_pad_restore_pending: false,
            pad_rpm: None,
            curve_ticked: None,
            curve_ramping: false,
            curve_force_write: true,
            curve_generation: 0,
            curve_sensor_missing: false,
            supported_devices: vec![],
            config: None,
            idle_id: 0,
            active_id: 0,
            add_active: false,
            change_idle: false,
            last_bho_restore: None,
        }
    }

    pub fn add_idle_watch(
        &mut self,
        proxy_idle: &dyn dbus_mutter_idlemonitor::OrgGnomeMutterIdleMonitor,
    ) {
        if self.change_idle {
            let mut timeout: u64 = 0;
            let mut state: usize = 0;
            if let Some(laptop) = self.get_device() {
                state = laptop.get_ac_state();
            }
            if let Some(config) = self.get_config() {
                timeout = config.power[state].idle as u64 * 60 * 1000; // idle is in minutes timeout is in miliseconds
            }
            if timeout != 0 {
                if self.idle_id != 0 {
                    self.remove_watch(proxy_idle);
                }
                if let Ok(id) = proxy_idle.add_idle_watch(timeout) {
                    println!("idle handler {:?}", id);
                    self.idle_id = id;
                }
            } else if self.idle_id != 0 {
                self.remove_watch(proxy_idle);
            }
            self.change_idle = false;
        }
    }

    pub fn set_sync(&mut self, sync: bool) -> bool {
        debug!("called: set_sync");
        let mut ac: usize = 0;
        if let Some(laptop) = self.get_device() {
            ac = laptop.ac_state as usize;
        }
        let other = (ac + 1) & 0x01;
        if let Some(config) = self.get_config() {
            config.sync = sync;
            config.power[other].brightness = config.power[ac].brightness;
            config.power[other].logo_state = config.power[ac].logo_state;
            config.power[other].screensaver = config.power[ac].screensaver;
            config.power[other].idle = config.power[ac].idle;
            if let Err(e) = config.write_to_file() {
                eprintln!("Error write config {:?}", e);
            }
        }

        true
    }

    pub fn get_sync(&mut self) -> bool {
        if let Some(config) = self.get_config() {
            return config.sync;
        }

        false
    }

    pub fn set_light_control(&mut self, enabled: bool) -> bool {
        if let Some(config) = self.get_config() {
            if config.enable_light_control != enabled {
                config.enable_light_control = enabled;
                if let Err(e) = config.write_to_file() {
                    eprintln!("Error write config {:?}", e);
                }
            }
        }

        true
    }

    pub fn get_light_control(&mut self) -> bool {
        if let Some(config) = self.get_config() {
            return config.enable_light_control;
        }

        false
    }

    pub fn global_shortcuts_enabled(&mut self) -> bool {
        self.get_config()
            .is_some_and(|config| config.global_shortcuts)
    }

    pub fn customize(&mut self) -> CustomizeSettings {
        self.get_config()
            .map_or_else(CustomizeSettings::default, |config| config.customize)
    }

    pub fn set_customize(&mut self, settings: CustomizeSettings) -> bool {
        let Some(config) = self.get_config() else {
            return false;
        };
        config.customize = settings;
        if let Err(error) = config.write_to_file() {
            warn!("Could not save the customize settings: {error}");
            return false;
        }
        true
    }

    pub fn shortcut_notifications(&mut self) -> ShortcutNotifications {
        self.get_config()
            .map_or_else(ShortcutNotifications::default, |config| {
                config.shortcut_notifications
            })
    }

    pub fn set_shortcut_notifications(&mut self, backend: ShortcutNotifications) -> bool {
        let Some(config) = self.get_config() else {
            return false;
        };
        if config.shortcut_notifications != backend {
            let previous = config.shortcut_notifications;
            config.shortcut_notifications = backend;
            if let Err(error) = config.write_to_file() {
                config.shortcut_notifications = previous;
                warn!("Could not save the shortcut notification setting: {error}");
                return false;
            }
        }
        crate::notify::set_backend(backend);
        true
    }

    pub fn set_global_shortcuts_enabled(&mut self, enabled: bool) -> io::Result<()> {
        let config = self
            .get_config()
            .ok_or_else(|| io::Error::other("daemon configuration is unavailable"))?;
        config.global_shortcuts = enabled;
        config.write_to_file()
    }

    /// Driver mode makes the firmware light the host shortcut keys (R, T, P, B) while FN is
    /// held; standalone mode is the firmware default.
    pub fn set_keyboard_driver_mode(&mut self, enabled: bool) -> bool {
        let ok = self
            .get_device()
            .is_some_and(|laptop| laptop.set_device_mode(if enabled { 0x03 } else { 0x00 }));
        self.report_cooling_pad_to_keyboard();
        ok
    }

    /// Tells the keyboard firmware whether the cooling pad is connected, as Synapse does; it
    /// then also lights F (the pad fan shortcut) while FN is held.
    fn report_cooling_pad_to_keyboard(&mut self) {
        let connected = self.cooling_pad.is_some();
        if let Some(laptop) = self.get_device() {
            if !laptop.set_accessory(connected, CoolingPad::PRODUCT_ID) {
                debug!("The keyboard did not accept the cooling pad state");
            }
        }
    }

    pub fn active_ac_index(&mut self) -> usize {
        self.get_device().map_or(0, |laptop| laptop.get_ac_state())
    }

    fn remove_watch(
        &mut self,
        proxy_idle: &dyn dbus_mutter_idlemonitor::OrgGnomeMutterIdleMonitor,
    ) {
        if proxy_idle.remove_watch(self.idle_id).is_ok() {
            println!("remove idle handler");
        }
    }

    pub fn add_active_watch(
        &mut self,
        proxy_idle: &dyn dbus_mutter_idlemonitor::OrgGnomeMutterIdleMonitor,
    ) {
        if self.add_active {
            if let Ok(id) = proxy_idle.add_user_active_watch() {
                println!("active handler {:?}", id);
                self.active_id = id;
            }
        }
    }

    pub fn read_laptops_file() -> io::Result<DeviceManager> {
        let device_data = service::get_device_data();
        let mut res: DeviceManager = DeviceManager::new();
        res.supported_devices = serde_json::from_str(&device_data)?;
        println!("suported devices found: {:?}", res.supported_devices.len());
        match config::Configuration::read_from_config() {
            Ok(c) => res.config = Some(c),
            Err(_) => res.config = Some(config::Configuration::new()),
        }

        Ok(res)
    }

    fn get_ac_config(&mut self, ac: usize) -> Option<config::PowerConfig> {
        self.get_config()?.power.get(ac).copied()
    }

    pub fn light_off(&mut self) {
        if self.idle_id != 0 {
            self.add_active = true;
        }
        if let Some(laptop) = self.get_device() {
            laptop.set_screensaver(true);
            laptop.set_brightness(0);
            laptop.set_logo_led_state(0);
        }
    }

    pub fn restore_light(&mut self) {
        self.add_active = false;
        let mut brightness = 0;
        let mut logo_state = 0;
        let mut ac: usize = 0;
        if let Some(laptop) = self.get_device() {
            ac = laptop.get_ac_state();
        }
        if let Some(config) = self.get_ac_config(ac) {
            brightness = config.brightness;
            logo_state = config.logo_state;
        }
        if let Some(laptop) = self.get_device() {
            laptop.set_screensaver(false);
            laptop.set_brightness(brightness);
            laptop.set_logo_led_state(logo_state);
        }
    }

    /// Writes every setting back after the system woke up: the EC and the USB devices lose
    /// their state while asleep.
    pub fn restore_after_resume(&mut self) {
        self.set_ac_state_get();
        if self.global_shortcuts_enabled() {
            self.set_keyboard_driver_mode(true);
        }
        self.restore_light();
        self.restore_standard_effect();
        self.restore_bho();
        // Drop the handle so refresh_cooling_pad reopens the pad and restores its settings.
        self.cooling_pad = None;
        self.refresh_cooling_pad();
        self.report_cooling_pad_to_keyboard();
    }

    pub fn restore_standard_effect(&mut self) {
        if !self.get_light_control() {
            return;
        }

        let mut effect = 0;
        let mut params: Vec<u8> = vec![];
        if let Some(config) = self.get_config() {
            effect = config.standard_effect;
            params = config.standard_effect_params.clone();
        }
        if let Some(laptop) = self.get_device() {
            laptop.set_standard_effect(effect, params);
        }
    }

    pub fn change_idle(&mut self, ac: usize, timeout: u32) -> bool {
        if !valid_ac(ac) {
            return false;
        }
        // let mut arm: bool = false;
        if let Some(config) = self.get_config() {
            if config.power[ac].idle != timeout {
                config.power[ac].idle = timeout;
                if config.sync {
                    let other = (ac + 1) & 0x01;
                    config.power[other].idle = timeout;
                }
                if let Err(e) = config.write_to_file() {
                    eprintln!("Error write config {:?}", e);
                }
                // arm = true;
                self.change_idle = true;
            }
        }

        true
    }

    pub fn set_power_mode(&mut self, ac: usize, pwr: u8, cpu: u8, gpu: u8) -> bool {
        if !valid_ac(ac) {
            return false;
        }
        let pwr = if ac == 0 && self.battery_balanced_only() {
            0
        } else {
            pwr
        };
        let mut res: bool = false;
        if let Some(config) = self.get_config() {
            config.power[ac].power_mode = pwr;
            config.power[ac].cpu_boost = cpu;
            config.power[ac].gpu_boost = gpu;
            if let Err(e) = config.write_to_file() {
                eprintln!("Error write config {:?}", e);
            }
        }
        if let Some(laptop) = self.get_device() {
            let state = laptop.get_ac_state();
            if state != ac {
                res = true;
            } else {
                res = laptop.set_power_mode(pwr, cpu, gpu);
            }
        }

        res
    }

    pub fn set_standard_effect(&mut self, effect_id: u8, params: Vec<u8>) -> bool {
        if let Some(config) = self.get_config() {
            config.standard_effect = effect_id;
            config.standard_effect_params = params.clone();
            if let Err(e) = config.write_to_file() {
                eprintln!("Error write config {:?}", e);
            }
        }
        if let Some(laptop) = self.get_device() {
            laptop.set_standard_effect(effect_id, params);
        }

        true
    }

    pub fn set_fan_rpm(&mut self, ac: usize, rpm: i32) -> bool {
        if !valid_ac(ac) {
            return false;
        }
        let rpm = rpm.clamp(0, i32::from(u16::MAX));
        let mut res: bool = false;
        if let Some(config) = self.get_config() {
            config.power[ac].fan_rpm = rpm;
            if let Err(e) = config.write_to_file() {
                eprintln!("Error write config {:?}", e);
            }
        }

        if let Some(laptop) = self.get_device() {
            let state = laptop.get_ac_state();
            if state != ac {
                res = true;
            } else {
                res = laptop.set_fan_rpm(rpm as u16);
            }
        }

        res
    }

    pub fn set_logo_led_state(&mut self, ac: usize, logo_state: u8) -> bool {
        if !valid_ac(ac) {
            return false;
        }
        let mut res: bool = false;
        if let Some(config) = self.get_config() {
            config.power[ac].logo_state = logo_state;
            if config.sync {
                let other = (ac + 1) & 0x01;
                config.power[other].logo_state = logo_state;
            }
            if let Err(e) = config.write_to_file() {
                eprintln!("Error write config {:?}", e);
            }
        }

        if let Some(laptop) = self.get_device() {
            let state = laptop.get_ac_state();

            if state != ac {
                res = true;
            } else {
                res = laptop.set_logo_led_state(logo_state);
            }
        }

        res
    }

    pub fn get_logo_led_state(&mut self, ac: usize) -> u8 {
        if let Some(config) = self.get_ac_config(ac) {
            return config.logo_state;
        }

        0
    }

    pub fn set_brightness(&mut self, ac: usize, brightness: u8) -> bool {
        if !valid_ac(ac) {
            return false;
        }
        let mut res: bool = false;
        let _val = brightness.min(100) as u16 * 255 / 100;
        if let Some(config) = self.get_config() {
            config.power[ac].brightness = _val as u8;
            if config.sync {
                let other = (ac + 1) & 0x01;
                config.power[other].brightness = _val as u8;
            }
            if let Err(e) = config.write_to_file() {
                eprintln!("Error write config {:?}", e);
            }
        }

        if let Some(laptop) = self.get_device() {
            let state = laptop.get_ac_state();
            if state != ac {
                res = true;
            } else {
                res = laptop.set_brightness(_val as u8);
            }
        }

        res
    }

    pub fn get_brightness(&mut self, ac: usize) -> u8 {
        if let Some(laptop) = self.get_device() {
            if laptop.ac_state as usize == ac {
                let val = laptop.get_brightness() as u32;
                let mut perc = val * 100 * 100 / 255;
                perc += 50;
                perc /= 100;
                return perc as u8;
            }
        }

        if let Some(config) = self.get_ac_config(ac) {
            let val = config.brightness as u32;
            let mut perc = val * 100 * 100 / 255;
            perc += 50;
            perc /= 100;
            return perc as u8;
        }

        0
    }

    pub fn get_fan_rpm(&mut self, ac: usize) -> i32 {
        if let Some(laptop) = self.get_device() {
            if laptop.ac_state as usize == ac {
                return laptop.get_fan_rpm() as i32;
            }
        }

        if let Some(config) = self.get_ac_config(ac) {
            return config.fan_rpm;
        }

        0
    }

    /// Some models (like Synapse shows them) only run Balanced on battery.
    pub fn battery_balanced_only(&mut self) -> bool {
        self.get_device()
            .is_some_and(|laptop| laptop.have_feature("battery_balanced_only".into()))
    }

    pub fn get_power_mode(&mut self, ac: usize) -> u8 {
        if let Some(laptop) = self.get_device() {
            if laptop.ac_state as usize == ac {
                return laptop.get_power_mode(0x01);
            }
        }

        if let Some(config) = self.get_ac_config(ac) {
            return config.power_mode;
        }

        0
    }

    pub fn get_cpu_boost(&mut self, ac: usize) -> u8 {
        if let Some(laptop) = self.get_device() {
            if laptop.ac_state as usize == ac {
                return laptop.get_cpu_boost();
            }
        }

        if let Some(config) = self.get_ac_config(ac) {
            return config.cpu_boost;
        }

        0
    }

    pub fn get_gpu_boost(&mut self, ac: usize) -> u8 {
        if let Some(laptop) = self.get_device() {
            if laptop.ac_state as usize == ac {
                return laptop.get_gpu_boost();
            }
        }

        if let Some(config) = self.get_ac_config(ac) {
            return config.gpu_boost;
        }

        0
    }

    pub fn set_ac_state(&mut self, ac: bool) {
        if let Some(laptop) = self.get_device() {
            laptop.set_ac_state(ac);
        }
        self.change_idle = true;
        let config: Option<config::PowerConfig> = self.get_ac_config(ac as usize);
        if let Some(config) = config {
            if let Some(laptop) = self.get_device() {
                laptop.set_config(config);
            }
        }
    }

    pub fn set_ac_state_get(&mut self) {
        if let Some(online) = ac_online() {
            self.set_ac_state(online);
        }
    }

    /// Applies the AC state if it differs from the current one.
    pub fn sync_ac_state(&mut self, online: bool) {
        if self.get_device().map(|laptop| laptop.get_ac_state()) != Some(online as usize) {
            info!("AC0 online: {:?}", online);
            self.set_ac_state(online);
            events::notify(DaemonEvent::BatteryStatusChanged);
        }
    }

    pub fn get_device(&mut self) -> Option<&mut RazerLaptop> {
        self.device.as_mut()
    }

    pub fn set_bho_handler(&mut self, is_on: bool, threshold: u8) -> bool {
        // A full charge in progress keeps the firmware limit off; turning the optimizer off ends it.
        let full_charge = is_on && self.full_charge_once();
        let ok = self
            .get_device()
            .is_some_and(|laptop| laptop.set_bho(is_on && !full_charge, threshold));
        if ok {
            if let Some(config) = self.get_config() {
                config.battery_health = Some(config::BatteryHealthConfig {
                    enabled: is_on,
                    threshold,
                });
                config.full_charge_once = full_charge;
                if let Err(e) = config.write_to_file() {
                    eprintln!("Error write config {:?}", e);
                }
            }
            events::notify(DaemonEvent::BatteryHealthChanged);
        }
        ok
    }

    pub fn full_charge_once(&mut self) -> bool {
        self.get_config()
            .is_some_and(|config| config.full_charge_once)
    }

    /// Suspends the charge limit until the battery is full, or ends that early. Only possible
    /// while the battery health optimizer is on.
    pub fn set_full_charge_once(&mut self, enabled: bool) -> bool {
        let Some(wanted) = self.get_config().and_then(|config| config.battery_health) else {
            return false;
        };
        if enabled && !wanted.enabled {
            return false;
        }
        let ok = self
            .get_device()
            .is_some_and(|laptop| laptop.set_bho(wanted.enabled && !enabled, wanted.threshold));
        if !ok {
            return false;
        }
        if let Some(config) = self.get_config() {
            config.full_charge_once = enabled;
            if let Err(e) = config.write_to_file() {
                eprintln!("Error write config {:?}", e);
            }
        }
        info!(
            "Full charge once {}",
            if enabled { "started" } else { "ended" }
        );
        events::notify(DaemonEvent::BatteryHealthChanged);
        events::notify(DaemonEvent::BatteryStatusChanged);
        true
    }

    /// Turns the charge limit back on once a full charge has finished.
    pub fn finish_full_charge_once(&mut self) {
        if !self.full_charge_once() {
            return;
        }
        let full = read_battery().is_some_and(|status| {
            status.plugged_in && (status.state == ChargeState::Full || status.percentage >= 100)
        });
        if full && !self.set_full_charge_once(false) {
            warn!("Could not turn the charge limit back on after a full charge");
        }
    }

    /// Writes the saved charge limit back if the firmware reports another one: the EC can come
    /// back from a power cycle with an older limit, which then stops charging below the one shown.
    pub fn restore_bho(&mut self) {
        let full_charge = self.full_charge_once();
        let Some(mut wanted) = self.get_config().and_then(|config| config.battery_health) else {
            return;
        };
        wanted.enabled &= !full_charge;
        let Some(laptop) = self.get_device() else {
            return;
        };
        let Some(actual) = laptop.get_bho().map(byte_to_bho) else {
            return;
        };
        if bho_matches(actual, wanted.enabled, wanted.threshold) {
            return;
        }
        warn!(
            "Battery health optimizer is {actual:?} in the firmware, restoring enabled={}, threshold={}",
            wanted.enabled, wanted.threshold
        );
        laptop.set_bho(wanted.enabled, wanted.threshold);
        self.last_bho_restore = Some(LimitRestore {
            unix_time: time::SystemTime::now()
                .duration_since(time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            found_enabled: actual.0,
            found_threshold: actual.1,
        });
        events::notify(DaemonEvent::BatteryHealthChanged);
        events::notify(DaemonEvent::BatteryStatusChanged);
    }

    pub fn battery_status(&self) -> Option<BatteryStatus> {
        let mut status = read_battery()?;
        status.limit_restored = self.last_bho_restore;
        status.full_charge_once = self
            .config
            .as_ref()
            .is_some_and(|config| config.full_charge_once);
        Some(status)
    }

    /// During a full charge the firmware limit is off on purpose, so the configured one is
    /// reported and clients do not try to restore it.
    pub fn get_bho_handler(&mut self) -> Option<(bool, u8)> {
        if self.full_charge_once() {
            if let Some(wanted) = self.get_config().and_then(|config| config.battery_health) {
                return Some((wanted.enabled, wanted.threshold));
            }
        }
        self.get_device()
            .and_then(|laptop| laptop.get_bho().map(byte_to_bho))
    }

    pub fn refresh_cooling_pad(&mut self) {
        if let Some((hid_api, candidates)) = scan_cooling_pads() {
            self.apply_cooling_pad_scan(&hid_api, candidates);
        }
    }

    /// Updates the cooling pad state from a scan made by `scan_cooling_pads`, so the slow USB
    /// enumeration can run without holding the device manager lock.
    pub fn apply_cooling_pad_scan(&mut self, hid_api: &HidApi, candidates: Vec<(CString, i32)>) {
        let known_path = self.cooling_pad.as_ref().map(|device| device.path.clone());
        if let Some(current) = known_path.clone() {
            if candidates
                .iter()
                .any(|(path, _)| path.as_c_str() == current.as_c_str())
            {
                if self.cooling_pad_restore_pending {
                    self.restore_cooling_pad();
                }
                return;
            }
        }

        let discovered = candidates.into_iter().find_map(|(path, interface_number)| {
            match CoolingPad::open(hid_api, &path) {
                Ok(cooling_pad) => Some((cooling_pad, interface_number)),
                Err(error) => {
                    debug!(
                        "Cooling pad probe failed on interface {}: {}",
                        interface_number, error
                    );
                    None
                }
            }
        });

        match (known_path, discovered) {
            (_, Some((cooling_pad, interface_number))) => {
                self.cooling_pad = Some(cooling_pad);
                self.pad_rpm = None;
                info!("Cooling pad connected on interface {}", interface_number);
                self.restore_cooling_pad();
                self.report_cooling_pad_to_keyboard();
                events::notify(DaemonEvent::CoolingPadChanged);
            }
            (Some(_), None) => {
                self.cooling_pad = None;
                self.pad_rpm = None;
                self.cooling_pad_restore_pending = false;
                info!("Cooling pad disconnected");
                self.report_cooling_pad_to_keyboard();
                events::notify(DaemonEvent::CoolingPadChanged);
            }
            (None, None) => {}
        }
    }

    fn restore_cooling_pad(&mut self) {
        self.reset_fan_curve();
        let config = self
            .config
            .as_ref()
            .map(|config| config.cooling_pad.clone());

        if let (Some(config), Some(cooling_pad)) = (config, self.cooling_pad.as_mut()) {
            let effect_ok = if config.effect == "static" {
                cooling_pad.set_color(&config.effect_params)
                    && cooling_pad.set_effect("static", &config.effect_params)
            } else {
                cooling_pad.set_effect(&config.effect, &config.effect_params)
            };
            // With the smart fan curve on, the monitor writes the speed.
            let fan_ok = config.curve_enabled || cooling_pad.set_fan_rpm(config.fan_rpm);
            if fan_ok && !config.curve_enabled {
                self.pad_rpm = Some(config.fan_rpm);
            }
            // A pad that is still starting up drops commands, so the monitor tries again.
            self.cooling_pad_restore_pending = !(effect_ok && fan_ok);
            if self.cooling_pad_restore_pending {
                warn!("Restoring the cooling pad settings failed, will retry");
            }
        }
    }

    pub fn get_cooling_pad_state(&mut self) -> (bool, i32, String, Vec<u8>) {
        let (effect, effect_params, fallback_fan_rpm) = self
            .config
            .as_ref()
            .map(|config| {
                (
                    config.cooling_pad.effect.clone(),
                    config.cooling_pad.effect_params.clone(),
                    config.cooling_pad.fan_rpm,
                )
            })
            .unwrap_or_else(|| ("off".into(), vec![], 0));

        (
            self.cooling_pad.is_some(),
            fallback_fan_rpm,
            effect,
            effect_params,
        )
    }

    pub fn set_cooling_pad_fan_rpm(&mut self, rpm: i32) -> bool {
        let rpm = rpm.max(0);
        self.reset_fan_curve();

        if let Some(config) = self.get_config() {
            config.cooling_pad.fan_rpm = rpm;
            if let Err(error) = config.write_to_file() {
                eprintln!("Error write config {:?}", error);
            }
        }
        events::notify(DaemonEvent::CoolingPadChanged);

        let ok = self
            .cooling_pad
            .as_mut()
            .is_some_and(|cooling_pad| cooling_pad.set_fan_rpm(rpm));
        if ok {
            self.pad_rpm = Some(rpm);
        }
        ok
    }

    pub fn set_cooling_pad_curve(
        &mut self,
        enabled: bool,
        sensor: u8,
        curve: [u16; 7],
        ramp_enabled: bool,
    ) -> bool {
        if let Some(config) = self.get_config() {
            config.cooling_pad.curve_enabled = enabled;
            config.cooling_pad.curve_sensor = sensor;
            config.cooling_pad.curve = curve;
            config.cooling_pad.ramp_enabled = ramp_enabled;
            if let Err(error) = config.write_to_file() {
                eprintln!("Error write config {:?}", error);
            }
        }
        // Forces the next monitor tick to write the speed.
        self.reset_fan_curve();
        true
    }

    pub fn set_cooling_pad_presets(
        &mut self,
        rpms: [i32; 3],
        curves: [[u16; 7]; 3],
        active: Option<u8>,
    ) -> bool {
        let Some(config) = self.get_config() else {
            return false;
        };
        let pad = &mut config.cooling_pad;
        pad.preset_rpms = rpms;
        pad.preset_curves = curves;
        pad.active_preset = active.filter(|index| *index < config::PAD_PRESETS);
        if let Err(error) = config.write_to_file() {
            eprintln!("Error write config {:?}", error);
        }
        true
    }

    pub fn cooling_pad_preset(&self) -> Option<u8> {
        self.config.as_ref()?.cooling_pad.active_preset
    }

    /// Switches the pad fan to the next preset, from automatic to the first one, and describes
    /// it. None without a connected pad.
    pub fn next_cooling_pad_preset(&mut self) -> Option<String> {
        self.cooling_pad.as_ref()?;
        let pad = self.config.as_ref()?.cooling_pad.clone();
        let next = pad
            .active_preset
            .map_or(0, |index| (index + 1) % config::PAD_PRESETS);
        let index = usize::from(next);
        let (ok, description) = if let Some(rpm) = pad.preset_rpms.get(index) {
            self.set_cooling_pad_curve(false, pad.curve_sensor, pad.curve, pad.ramp_enabled);
            let name = ["Low", "Medium", "High"][index];
            (
                self.set_cooling_pad_fan_rpm(*rpm),
                format!("{name}, {rpm} RPM"),
            )
        } else {
            let name = ["Quiet", "Balanced", "Performance"][index - 3];
            (
                self.set_cooling_pad_curve(
                    true,
                    pad.curve_sensor,
                    pad.preset_curves[index - 3],
                    pad.ramp_enabled,
                ),
                format!("Smart fan curve: {name}"),
            )
        };
        if let Some(config) = self.get_config() {
            config.cooling_pad.active_preset = Some(next);
            if let Err(error) = config.write_to_file() {
                eprintln!("Error write config {:?}", error);
            }
        }
        info!("Cooling pad fan preset {next}");
        events::notify(DaemonEvent::CoolingPadPresetChanged);
        if !ok {
            warn!("The cooling pad did not accept fan preset {next}");
        }
        Some(description)
    }

    /// The sensor to read for the smart fan curve, if it is on and a pad is connected. The
    /// generation identifies the settings, so a reading that took a while is not applied after
    /// they changed.
    pub fn fan_curve_request(&mut self) -> Option<(u64, u8)> {
        let pad = &self.config.as_ref()?.cooling_pad;
        (pad.curve_enabled && self.cooling_pad.is_some())
            .then_some((self.curve_generation, pad.curve_sensor))
    }

    /// Follows the smart fan curve for a smoothed temperature read for `fan_curve_request`,
    /// optionally ramping the fan toward the curve speed. Without a temperature the fan heads to the
    /// curve's highest speed, since the heat is unknown.
    pub fn apply_fan_curve(&mut self, generation: u64, temp: Option<f64>) {
        if generation != self.curve_generation {
            return;
        }
        let Some(pad) = self.config.as_ref().map(|config| &config.cooling_pad) else {
            return;
        };
        if !pad.curve_enabled {
            return;
        }
        let curve = pad.curve;
        let target = match temp {
            Some(temp) => {
                if self.curve_sensor_missing {
                    info!("Smart fan curve: the temperature sensor is back");
                    self.curve_sensor_missing = false;
                }
                crate::sensors::curve_rpm_at(&curve, temp)
            }
            None => {
                if !self.curve_sensor_missing {
                    warn!("Smart fan curve: the temperature sensor can not be read, using the highest curve speed");
                    self.curve_sensor_missing = true;
                }
                curve.iter().copied().max().map_or(0, i32::from)
            }
        };

        let now = time::Instant::now();
        let elapsed = self
            .curve_ticked
            .replace(now)
            .map_or(time::Duration::ZERO, |at| now.duration_since(at));
        let rpm = match (pad.ramp_enabled, self.pad_rpm) {
            (true, Some(current)) => {
                crate::sensors::curve_step(current, target, elapsed, &mut self.curve_ramping)
            }
            _ => target,
        };
        if self.pad_rpm == Some(rpm) && !self.curve_force_write {
            return;
        }
        if let Some(pad) = self.cooling_pad.as_mut() {
            if pad.set_fan_rpm(rpm) {
                match temp {
                    Some(temp) => {
                        debug!("Smart fan curve: {rpm} RPM (target {target}) at {temp:.1} °C")
                    }
                    None => debug!("Smart fan curve: {rpm} RPM (target {target})"),
                }
                self.pad_rpm = Some(rpm);
                self.curve_force_write = false;
            }
        }
    }

    /// Makes readings that are still in progress stale and the next one write the speed.
    fn reset_fan_curve(&mut self) {
        self.curve_generation = self.curve_generation.wrapping_add(1);
        self.curve_ticked = None;
        self.curve_ramping = false;
        self.curve_force_write = true;
    }

    pub fn set_cooling_pad_effect(&mut self, effect: String, params: Vec<u8>) -> bool {
        if let Some(config) = self.get_config() {
            config.cooling_pad.effect = effect.clone();
            config.cooling_pad.effect_params = params.clone();
            if let Err(error) = config.write_to_file() {
                eprintln!("Error write config {:?}", error);
            }
        }
        events::notify(DaemonEvent::CoolingPadChanged);

        self.cooling_pad.as_mut().is_some_and(|cooling_pad| {
            if effect == "static" {
                cooling_pad.set_color(&params) && cooling_pad.set_effect("static", &params)
            } else if effect == "breathing" {
                // The pad only breathes in the new color after it has been set as a static color first.
                cooling_pad.set_color(&params)
                    && cooling_pad.set_effect("static", &params)
                    && cooling_pad.set_effect("breathing", &params)
            } else {
                cooling_pad.set_effect(&effect, &params)
            }
        })
    }

    fn get_config(&mut self) -> Option<&mut config::Configuration> {
        self.config.as_mut()
    }

    // pub fn set_device(&mut self, device: RazerLaptop) {
    // self.device = Some(device);
    // }

    pub fn find_supported_device(&mut self, vid: u16, pid: u16) -> Option<&SupportedDevice> {
        for device in &self.supported_devices {
            let (Ok(svid), Ok(spid)) = (
                u16::from_str_radix(&device.vid, 16),
                u16::from_str_radix(&device.pid, 16),
            ) else {
                warn!("Invalid vid/pid for {}", device.name);
                continue;
            };

            if svid == vid && spid == pid {
                return Some(device);
            }
        }

        None
    }

    pub fn discover_devices(&mut self) {
        match razer_devices() {
            Ok(devices) => {
                for device in devices {
                    let result = self.find_supported_device(device.vendor_id, device.product_id);
                    if let Some(supported_device) = result {
                        match device.open() {
                            Ok(device) => {
                                self.device = Some(RazerLaptop::new(
                                    supported_device.name.clone(),
                                    supported_device.features.clone(),
                                    supported_device.fan.clone(),
                                    device,
                                ));
                                break;
                            }
                            Err(e) => {
                                eprintln!("Error: {}", e);
                            }
                        }
                    }
                }
            }
            Err(e) => {
                eprintln!("Error: {}", e);
            }
        }
    }
}

struct CoolingPad {
    path: CString,
    device: hidapi::HidDevice,
}

impl CoolingPad {
    const VENDOR_ID: u16 = 0x1532;
    const PRODUCT_ID: u16 = 0x0F43;
    const REPORT_LEN: usize = 91;
    const REPORT_ID: u8 = 0x00;
    const PACKET_LEN: usize = 90;
    const TRANSACTION_ID: u8 = 0x1F;
    const STATUS_NEW: u8 = 0x00;
    const STATUS_BUSY: u8 = 0x01;
    const STATUS_OK: u8 = 0x02;
    const MIN_FAN_RPM: i32 = 500;
    const MAX_FAN_RPM: i32 = 3200;
    // The pad takes the speed in units of 50 rpm and rejects anything above 64.
    const FAN_UNIT_RPM: i32 = 50;
    const CMD_CLASS_FAN: u8 = 0x0D;
    const CMD_CLASS_LED: u8 = 0x0F;
    const CMD_ID_SET_FAN_SPEED: u8 = 0x01;
    const CMD_ID_SET_EFFECT: u8 = 0x02;
    const CMD_ID_SET_COLOR: u8 = 0x03;
    const CMD_ID_SET_BRIGHTNESS: u8 = 0x04;
    const LED_STORAGE_VARIABLE: u8 = 0x01;
    const LED_ID_ALL: u8 = 0x00;
    const LED_ID_BACKLIGHT: u8 = 0x05;
    const EFFECT_OFF: u8 = 0x00;
    const EFFECT_STATIC: u8 = 0x01;
    const EFFECT_BREATHING: u8 = 0x02;
    const EFFECT_WAVE: u8 = 0x03;
    const EFFECT_SPECTRUM: u8 = 0x04;
    const FAN_CLASS_ID: u8 = 0x01;
    const FAN_THERMAL_ID: u8 = 0x05;

    fn open(hid_api: &HidApi, path: &CString) -> anyhow::Result<CoolingPad> {
        let device = hid_api.open_path(path.as_c_str())?;
        let mut probe = [0u8; Self::REPORT_LEN];
        probe[0] = Self::REPORT_ID;
        let size = device.get_feature_report(&mut probe)?;
        if size != Self::REPORT_LEN {
            anyhow::bail!("unexpected feature report length {size}");
        }

        Ok(CoolingPad {
            path: path.clone(),
            device,
        })
    }

    fn calc_crc(packet: &[u8; Self::PACKET_LEN]) -> u8 {
        let mut crc = 0u8;
        for byte in packet.iter().take(88).skip(2) {
            crc ^= *byte;
        }
        crc
    }

    fn send_command(
        &mut self,
        command_class: u8,
        command_id: u8,
        args: &[u8],
    ) -> anyhow::Result<Vec<u8>> {
        let mut packet = [0u8; Self::PACKET_LEN];
        let copy_len = args.len().min(80);
        packet[0] = Self::STATUS_NEW;
        packet[1] = Self::TRANSACTION_ID;
        packet[5] = copy_len as u8;
        packet[6] = command_class;
        packet[7] = command_id;
        packet[8..8 + copy_len].copy_from_slice(&args[..copy_len]);
        packet[88] = Self::calc_crc(&packet);

        let mut report = [0u8; Self::REPORT_LEN];
        report[0] = Self::REPORT_ID;
        report[1..].copy_from_slice(&packet);

        for _ in 0..3 {
            self.device.send_feature_report(&report)?;
            std::thread::sleep(std::time::Duration::from_millis(10));

            let mut response = [0u8; Self::REPORT_LEN];
            response[0] = Self::REPORT_ID;
            let size = self.device.get_feature_report(&mut response)?;
            if size != Self::REPORT_LEN {
                anyhow::bail!("unexpected response length {size}");
            }

            let status = response[1];
            let response_class = response[7];
            let response_id = response[8];

            if response_class != command_class || response_id != command_id {
                anyhow::bail!(
                    "response mismatch: expected {:02x}:{:02x}, got {:02x}:{:02x}",
                    command_class,
                    command_id,
                    response_class,
                    response_id
                );
            }

            if status == Self::STATUS_OK {
                return Ok(response[1..].to_vec());
            }

            if status != Self::STATUS_BUSY {
                anyhow::bail!(
                    "device returned status {:02x} for {:02x}:{:02x}",
                    status,
                    command_class,
                    command_id
                );
            }

            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        anyhow::bail!(
            "device remained busy for {:02x}:{:02x}",
            command_class,
            command_id
        )
    }

    fn rpm_to_raw(rpm: i32) -> u8 {
        ((rpm + Self::FAN_UNIT_RPM / 2) / Self::FAN_UNIT_RPM).clamp(0, 64) as u8
    }

    fn set_fan_rpm(&mut self, rpm: i32) -> bool {
        if rpm == 0 {
            return self.send_fan_auto();
        }

        let rpm = rpm.clamp(Self::MIN_FAN_RPM, Self::MAX_FAN_RPM);
        let raw = Self::rpm_to_raw(rpm);
        self.send_command(
            Self::CMD_CLASS_FAN,
            Self::CMD_ID_SET_FAN_SPEED,
            &[Self::FAN_CLASS_ID, Self::FAN_THERMAL_ID, raw],
        )
        .is_ok()
    }

    fn send_fan_auto(&mut self) -> bool {
        let mut buf = [0u8; Self::REPORT_LEN];
        buf[0] = 0x00;
        buf[1..].copy_from_slice(&[
            0x00, 0x02, 0x00, 0x00, 0x00, 0x03, 0x0D, 0x10, 0x01, 0x02, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x18, 0x00,
        ]);
        self.device.send_feature_report(&buf).is_ok()
    }

    fn set_brightness(&mut self, brightness: u8) -> bool {
        self.send_command(
            Self::CMD_CLASS_LED,
            Self::CMD_ID_SET_BRIGHTNESS,
            &[
                Self::LED_STORAGE_VARIABLE,
                Self::LED_ID_BACKLIGHT,
                brightness,
            ],
        )
        .is_ok()
    }

    fn set_effect(&mut self, name: &str, params: &[u8]) -> bool {
        let args: Vec<u8> = match name {
            "off" => vec![
                Self::LED_STORAGE_VARIABLE,
                Self::LED_ID_ALL,
                Self::EFFECT_OFF,
                0x00,
                0x00,
                0x00,
            ],
            "static" => {
                let [r, g, b] = Self::extract_color(params);
                vec![
                    Self::LED_STORAGE_VARIABLE,
                    Self::LED_ID_ALL,
                    Self::EFFECT_STATIC,
                    0x00,
                    0x00,
                    0x01,
                    r,
                    g,
                    b,
                ]
            }
            "breathing" => {
                let [r, g, b] = Self::extract_color(params);
                vec![
                    Self::LED_STORAGE_VARIABLE,
                    Self::LED_ID_ALL,
                    Self::EFFECT_BREATHING,
                    0x00,
                    0x00,
                    0x01,
                    r,
                    g,
                    b,
                ]
            }
            "wave" => vec![
                Self::LED_STORAGE_VARIABLE,
                Self::LED_ID_ALL,
                Self::EFFECT_WAVE,
                0x01,
                0x01,
                0x00,
            ],
            "spectrum" => vec![
                Self::LED_STORAGE_VARIABLE,
                Self::LED_ID_ALL,
                Self::EFFECT_SPECTRUM,
                0x00,
                0x00,
                0x00,
            ],
            _ => return false,
        };

        if name != "off" && !self.set_brightness(0xFF) {
            return false;
        }

        self.send_command(Self::CMD_CLASS_LED, Self::CMD_ID_SET_EFFECT, &args)
            .is_ok()
    }

    fn set_color(&mut self, params: &[u8]) -> bool {
        let [r, g, b] = Self::extract_color(params);
        self.send_command(
            Self::CMD_CLASS_LED,
            Self::CMD_ID_SET_COLOR,
            &[Self::LED_STORAGE_VARIABLE, Self::LED_ID_BACKLIGHT, r, g, b],
        )
        .is_ok()
    }

    fn extract_color(params: &[u8]) -> [u8; 3] {
        [
            *params.first().unwrap_or(&0xFF),
            *params.get(1).unwrap_or(&0x00),
            *params.get(2).unwrap_or(&0x00),
        ]
    }
}

pub struct RazerLaptop {
    name: String,
    features: Vec<String>,
    fan: Vec<u16>,
    device: RazerHidapi,
    power: u8,    // need for fan
    fan_rpm: u8,  // need for power
    ac_state: u8, // index config array
    screensaver: bool,
}
//
impl RazerLaptop {
    // LED STORAGE Options
    const NOSTORE: u8 = 0x00;
    const VARSTORE: u8 = 0x01;
    // LED definitions
    const LOGO_LED: u8 = 0x04;
    const BACKLIGHT_LED: u8 = 0x05;
    // effects
    pub const OFF: u8 = 0x00;
    pub const WAVE: u8 = 0x01;
    pub const REACTIVE: u8 = 0x02; // Afterglo
    pub const BREATHING: u8 = 0x03;
    pub const SPECTRUM: u8 = 0x04;
    pub const CUSTOMFRAME: u8 = 0x05;
    pub const STATIC: u8 = 0x06;
    pub const STARLIGHT: u8 = 0x19;

    pub fn new(
        name: String,
        features: Vec<String>,
        fan: Vec<u16>,
        device: RazerHidapi,
    ) -> RazerLaptop {
        RazerLaptop {
            name,
            features,
            fan,
            device,
            power: 0,
            fan_rpm: 0,
            ac_state: 0,
            screensaver: false,
        }
    }

    pub fn set_screensaver(&mut self, active: bool) {
        self.screensaver = active;
    }

    pub fn set_config(&mut self, config: config::PowerConfig) -> bool {
        let mut ret: bool = false;

        if !self.screensaver {
            ret |= self.set_brightness(config.brightness);
            ret |= self.set_logo_led_state(config.logo_state);
        } else {
            ret |= self.set_brightness(0);
            ret |= self.set_logo_led_state(0);
        }
        ret |= self.set_power_mode(config.power_mode, config.cpu_boost, config.gpu_boost);
        ret |= self.set_fan_rpm(config.fan_rpm as u16);

        ret
    }

    pub fn set_ac_state(&mut self, online: bool) -> usize {
        if online {
            self.ac_state = 1;
        } else {
            self.ac_state = 0;
        }

        self.ac_state as usize
    }

    pub fn get_ac_state(&mut self) -> usize {
        self.ac_state as usize
    }

    pub fn get_name(&self) -> String {
        self.name.clone()
    }

    pub fn have_feature(&mut self, fch: String) -> bool {
        self.features.contains(&fch)
    }

    fn clamp_fan(&mut self, rpm: u16) -> u8 {
        if rpm > self.fan[1] {
            return (self.fan[1] / 100) as u8;
        }
        if rpm < self.fan[0] {
            return (self.fan[0] / 100) as u8;
        }

        (rpm / 100) as u8
    }

    fn clamp_u8(&mut self, value: u8, min: u8, max: u8) -> u8 {
        if value > max {
            return max;
        }
        if value < min {
            return min;
        }

        value
    }

    pub fn set_standard_effect(&mut self, effect_id: u8, params: Vec<u8>) -> bool {
        let mut report: RazerPacket = RazerPacket::new(0x03, 0x0a, 80);
        report.args[0] = effect_id; // effect id
                                    // Extra parameters from a client must not overflow the report.
        let len = params.len().min(report.args.len() - 1);
        report.args[1..=len].copy_from_slice(&params[..len]);
        self.device.send_report(report).is_some()
    }

    pub fn set_custom_frame_data(&mut self, row: u8, mut data: Vec<u8>) -> bool {
        if row >= 6 || !matches!(data.len(), 45 | 48) {
            return false;
        }
        // Legacy effects store 15 columns; extend their final colour to the 16th LED.
        if data.len() == 45 {
            let last = [data[42], data[43], data[44]];
            data.extend_from_slice(&last);
        }
        let mut report = RazerPacket::new(0x03, 0x0b, 0x46);
        report.args[0] = 0xff;
        report.args[1] = row;
        report.args[2] = 0x00;
        report.args[3] = (data.len() / 3 - 1) as u8;
        report.args[4..4 + data.len()].copy_from_slice(&data);
        self.device.send_report(report).is_some()
    }

    pub fn set_device_mode(&mut self, mode: u8) -> bool {
        let mut report = RazerPacket::new(0x00, 0x04, 0x02);
        report.args[0] = mode;
        report.args[1] = 0x00;
        self.device.send_report(report).is_some()
    }

    /// Reports a connected accessory (the cooling pad) to the keyboard firmware:
    /// `00 58 [1, connected, pid high, pid low]`.
    pub fn set_accessory(&mut self, connected: bool, product_id: u16) -> bool {
        let mut report = RazerPacket::new(0x00, 0x58, 0x50);
        report.args[0] = 0x01;
        report.args[1] = u8::from(connected);
        report.args[2..4].copy_from_slice(&product_id.to_be_bytes());
        self.device.send_report(report).is_some()
    }

    pub fn set_custom_frame(&mut self) -> bool {
        let mut report: RazerPacket = RazerPacket::new(0x03, 0x0a, 0x02);
        report.args[0] = RazerLaptop::CUSTOMFRAME; // effect id
        report.args[1] = RazerLaptop::NOSTORE;
        self.device.send_report(report).is_some()
    }

    pub fn get_power_mode(&mut self, zone: u8) -> u8 {
        let mut report: RazerPacket = RazerPacket::new(0x0d, 0x82, 0x04);
        report.args[0] = 0x00;
        report.args[1] = zone;
        report.args[2] = 0x00;
        report.args[3] = 0x00;
        if let Some(response) = self.device.send_report(report) {
            return response.args[2];
        }
        0
    }

    fn set_power(&mut self, zone: u8) -> bool {
        let mut report: RazerPacket = RazerPacket::new(0x0d, 0x02, 0x04);
        report.args[0] = 0x00;
        report.args[1] = zone;
        report.args[2] = self.power;
        match self.fan_rpm {
            0 => report.args[3] = 0x00,
            _ => report.args[3] = 0x01,
        }
        self.device.send_report(report).is_some()
    }

    pub fn get_cpu_boost(&mut self) -> u8 {
        let mut report: RazerPacket = RazerPacket::new(0x0d, 0x87, 0x03);
        report.args[0] = 0x00;
        report.args[1] = 0x01;
        report.args[2] = 0x00;
        if let Some(response) = self.device.send_report(report) {
            return response.args[2];
        }
        0
    }

    fn set_cpu_boost(&mut self, mut boost: u8) -> bool {
        let mut report: RazerPacket = RazerPacket::new(0x0d, 0x07, 0x03);
        if boost == 3 && !self.have_feature("boost".to_string()) {
            boost = 2;
        }
        report.args[0] = 0x00;
        report.args[1] = 0x01;
        report.args[2] = boost;
        self.device.send_report(report).is_some()
    }

    fn get_gpu_boost(&mut self) -> u8 {
        let mut report: RazerPacket = RazerPacket::new(0x0d, 0x87, 0x03);
        report.args[0] = 0x00;
        report.args[1] = 0x02;
        report.args[2] = 0x00;
        if let Some(response) = self.device.send_report(report) {
            return response.args[2];
        }
        0
    }

    fn set_gpu_boost(&mut self, boost: u8) -> bool {
        let mut report: RazerPacket = RazerPacket::new(0x0d, 0x07, 0x03);
        report.args[0] = 0x00;
        report.args[1] = 0x02;
        report.args[2] = boost;
        self.device.send_report(report).is_some()
    }

    pub fn set_power_mode(&mut self, mode: u8, cpu_boost: u8, gpu_boost: u8) -> bool {
        // The firmware of these models only runs Balanced on battery.
        let mode = if self.ac_state == 0 && self.have_feature("battery_balanced_only".into()) {
            0
        } else {
            mode
        };
        if mode <= 3 || mode == 7 {
            self.power = mode;
            self.set_power(0x01);
            self.set_power(0x02);
        } else if mode == 4 {
            self.power = mode;
            self.fan_rpm = 0;
            self.get_power_mode(0x01);
            self.set_power(0x01);
            self.get_cpu_boost();
            self.set_cpu_boost(cpu_boost);
            self.get_gpu_boost();
            self.set_gpu_boost(gpu_boost);
            self.get_power_mode(0x02);
            self.set_power(0x02);
        }

        true
    }

    fn set_rpm(&mut self, zone: u8) -> bool {
        let mut report: RazerPacket = RazerPacket::new(0x0d, 0x01, 0x03);
        // Set fan RPM
        report.args[0] = 0x00;
        report.args[1] = zone;
        report.args[2] = self.fan_rpm;
        self.device.send_report(report).is_some()
    }

    pub fn set_fan_rpm(&mut self, value: u16) -> bool {
        if self.power != 4 {
            match value == 0 {
                true => self.fan_rpm = value as u8,
                false => self.fan_rpm = self.clamp_fan(value),
            }
            self.get_power_mode(0x01);
            self.set_power(0x01);
            if value != 0 {
                self.set_rpm(0x01);
            }
            self.get_power_mode(0x02);
            self.set_power(0x02);
            if value != 0 {
                self.set_rpm(0x02);
            }
        }

        true
    }

    pub fn get_fan_rpm(&mut self) -> u16 {
        let res: u16 = self.fan_rpm as u16;
        res * 100
    }

    pub fn set_logo_led_state(&mut self, mode: u8) -> bool {
        if mode > 0 {
            let mut report: RazerPacket = RazerPacket::new(0x03, 0x02, 0x03);
            report.args[0] = RazerLaptop::VARSTORE;
            report.args[1] = RazerLaptop::LOGO_LED;
            if mode == 1 {
                report.args[2] = 0x00;
            } else if mode == 2 {
                report.args[2] = 0x02;
            }
            self.device.send_report(report);
        }

        let mut report: RazerPacket = RazerPacket::new(0x03, 0x00, 0x03);
        report.args[0] = RazerLaptop::VARSTORE;
        report.args[1] = RazerLaptop::LOGO_LED;
        report.args[2] = self.clamp_u8(mode, 0x00, 0x01);
        self.device.send_report(report).is_some()
    }

    pub fn set_brightness(&mut self, brightness: u8) -> bool {
        let mut report: RazerPacket = RazerPacket::new(0x03, 0x03, 0x03);
        report.args[0] = RazerLaptop::VARSTORE;
        report.args[1] = RazerLaptop::BACKLIGHT_LED;
        report.args[2] = brightness;
        self.device.send_report(report).is_some()
    }

    pub fn get_brightness(&mut self) -> u8 {
        let mut report: RazerPacket = RazerPacket::new(0x03, 0x83, 0x03);
        report.args[0] = RazerLaptop::VARSTORE;
        report.args[1] = RazerLaptop::BACKLIGHT_LED;
        report.args[2] = 0x00;
        if let Some(response) = self.device.send_report(report) {
            return response.args[2];
        }
        0
    }

    pub fn get_bho(&mut self) -> Option<u8> {
        if !self.have_feature("bho".to_string()) {
            return None;
        }

        let mut report: RazerPacket = RazerPacket::new(0x07, 0x92, 0x01);
        report.args[0] = 0x00;

        self.device.send_report(report).map(|resp| resp.args[0])
    }

    pub fn set_bho(&mut self, is_on: bool, threshold: u8) -> bool {
        if !self.have_feature("bho".to_string())
            || !(50..=80).contains(&threshold)
            || !threshold.is_multiple_of(5)
        {
            return false;
        }

        let mut report = RazerPacket::new(0x07, 0x12, 0x01);
        report.args[0] = bho_to_byte(is_on, threshold);

        if self.device.send_report(report).is_none() {
            return false;
        }
        let actual = self.get_bho().map(byte_to_bho);
        if actual.is_some_and(|actual| bho_matches(actual, is_on, threshold)) {
            return true;
        }
        warn!(
            "Battery health optimizer was not confirmed: requested enabled={is_on}, \
             threshold={threshold}; firmware reported {actual:?}"
        );
        false
    }
}

// top bit flags whether battery health optimization is on or off
// bottom bits are the actual threshold that it is set to
fn byte_to_bho(u: u8) -> (bool, u8) {
    (u & (1 << 7) != 0, (u & 0b0111_1111))
}

fn bho_to_byte(is_on: bool, threshold: u8) -> u8 {
    if is_on {
        return threshold | 0b1000_0000;
    }
    threshold
}

/// The threshold only matters while the optimizer is on.
fn bho_matches((on, limit): (bool, u8), is_on: bool, threshold: u8) -> bool {
    on == is_on && (!on || limit == threshold)
}
