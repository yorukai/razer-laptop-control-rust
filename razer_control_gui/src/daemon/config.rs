use serde::{Deserialize, Serialize};
use service::comms::{CustomizeSettings, ShortcutNotifications};
use std::io::prelude::*;
use std::{env, fs, fs::File, io};

const SETTINGS_FILE: &str = "/.local/share/razercontrol/daemon.json";
const EFFECTS_FILE: &str = "/.local/share/razercontrol/effects.json";

#[derive(Serialize, Deserialize, Copy, Clone)]
pub struct PowerConfig {
    pub power_mode: u8,
    pub cpu_boost: u8,
    pub gpu_boost: u8,
    pub fan_rpm: i32,
    pub brightness: u8,
    pub logo_state: u8,
    pub screensaver: bool, // turno of keyboard light if screen is blank
    pub idle: u32,
}

impl PowerConfig {
    pub fn new() -> PowerConfig {
        PowerConfig {
            power_mode: 0,
            cpu_boost: 1,
            gpu_boost: 0,
            fan_rpm: 0,
            brightness: 128,
            logo_state: 0,
            screensaver: false,
            idle: 0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct CoolingPadConfig {
    pub fan_rpm: i32,
    pub effect: String,
    pub effect_params: Vec<u8>,
    pub curve_enabled: bool,
    pub curve_sensor: u8,
    pub curve: [u16; 7],
    pub ramp_enabled: bool,
    /// The fixed speeds and curves FN+F cycles through, as the app last sent them.
    pub preset_rpms: [i32; 3],
    pub preset_curves: [[u16; 7]; 3],
    /// Index into the fixed speeds, then the curves; None while the fan is automatic.
    pub active_preset: Option<u8>,
}

/// The number of fan presets FN+F cycles through.
pub const PAD_PRESETS: u8 = 6;

impl CoolingPadConfig {
    pub fn new() -> CoolingPadConfig {
        CoolingPadConfig {
            fan_rpm: 0,
            effect: "off".into(),
            effect_params: vec![],
            curve_enabled: false,
            curve_sensor: 0,
            curve: [0; 7],
            ramp_enabled: true,
            // The app's defaults, until it sends the profile's own.
            preset_rpms: [1200, 2200, 2700],
            preset_curves: [
                [500, 600, 800, 1000, 1300, 1600, 1600],
                [800, 1100, 1350, 1650, 1850, 2000, 2000],
                [1200, 1600, 2000, 2400, 2800, 3200, 3200],
            ],
            active_preset: None,
        }
    }
}

impl Default for CoolingPadConfig {
    fn default() -> Self {
        Self::new()
    }
}

/// The battery charge limit last set by a client.
#[derive(Serialize, Deserialize, Copy, Clone, Debug, PartialEq)]
pub struct BatteryHealthConfig {
    pub enabled: bool,
    pub threshold: u8,
}

fn default_light_control() -> bool {
    true
}

#[derive(Serialize, Deserialize)]
pub struct Configuration {
    /// Alows using razer-laptop-control without control over the keyboard light
    #[serde(default = "default_light_control")]
    pub enable_light_control: bool,
    pub power: [PowerConfig; 2],
    /// Sync light settings between ac and battery
    pub sync: bool,
    // No light bellow this percentage of battery
    pub no_light: f64,
    pub standard_effect: u8,
    pub standard_effect_params: Vec<u8>,
    #[serde(default)]
    pub cooling_pad: CoolingPadConfig,
    /// None until a client sets it, so the limit stored in the firmware is left alone.
    #[serde(default)]
    pub battery_health: Option<BatteryHealthConfig>,
    /// Whether FN global shortcuts are enabled for the supported Blade 16 keyboard.
    #[serde(default)]
    pub global_shortcuts: bool,
    /// The charge limit is suspended until the battery is full.
    #[serde(default)]
    pub full_charge_once: bool,
    #[serde(
        default,
        deserialize_with = "ShortcutNotifications::deserialize_setting"
    )]
    pub shortcut_notifications: ShortcutNotifications,
    #[serde(default)]
    pub customize: CustomizeSettings,
}

impl Configuration {
    pub fn new() -> Configuration {
        Configuration {
            enable_light_control: true,
            power: [PowerConfig::new(), PowerConfig::new()],
            sync: false,
            no_light: 0.0,
            standard_effect: 0, // off
            standard_effect_params: vec![],
            cooling_pad: CoolingPadConfig::new(),
            battery_health: None,
            global_shortcuts: false,
            full_charge_once: false,
            shortcut_notifications: ShortcutNotifications::default(),
            customize: CustomizeSettings::default(),
        }
    }

    pub fn write_to_file(&mut self) -> io::Result<()> {
        let j: String = serde_json::to_string_pretty(&self)?;
        File::create(get_home_directory() + SETTINGS_FILE)?.write_all(j.as_bytes())?;
        Ok(())
    }

    pub fn read_from_config() -> io::Result<Configuration> {
        let str = fs::read_to_string(get_home_directory() + SETTINGS_FILE)?;
        let res: Configuration = serde_json::from_str(str.as_str())?;
        Ok(res)
    }

    pub fn write_effects_save(json: serde_json::Value) -> io::Result<()> {
        let j: String = serde_json::to_string_pretty(&json)?;
        File::create(get_home_directory() + EFFECTS_FILE)?.write_all(j.as_bytes())?;
        Ok(())
    }

    pub fn read_effects_file() -> io::Result<serde_json::Value> {
        let str = fs::read_to_string(get_home_directory() + EFFECTS_FILE)?;
        let res: serde_json::Value = serde_json::from_str(str.as_str())?;
        Ok(res)
    }
}

fn get_home_directory() -> String {
    env::var("HOME").expect("The \"HOME\" environment variable must be set to a valid directory")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooling_pad_ramping_defaults_on_for_existing_configs_but_can_be_saved_off() {
        let mut pad: CoolingPadConfig = serde_json::from_str(r#"{"curve_enabled":true}"#).unwrap();
        assert!(pad.ramp_enabled);

        pad.ramp_enabled = false;
        let saved = serde_json::to_string(&pad).unwrap();
        let restored: CoolingPadConfig = serde_json::from_str(&saved).unwrap();
        assert!(!restored.ramp_enabled);
        assert!(restored.curve_enabled);
    }
}
