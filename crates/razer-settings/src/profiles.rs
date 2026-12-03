//! Settings profiles: a named snapshot of every setting the app controls,
//! stored on disk and written to the daemon when applied. The power mode is
//! one setting of a profile, like the fan speed or the keyboard lighting.

use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::daemon;

const PROFILES_FILE: &str = ".local/share/razercontrol/profiles.json";

pub const POWER_MODE_CUSTOM: u8 = 4;
/// HyperBoost is the hardware "Performance" power mode.
pub const POWER_MODE_HYPERBOOST: u8 = 7;

pub const FAN_MIN_RPM: i32 = 500;
pub const FAN_MAX_RPM: i32 = 3200;
/// Temperatures (°C) of the points of a fan curve.
pub const CURVE_TEMPS: [i32; 7] = [40, 50, 60, 70, 80, 90, 100];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FanPreset {
    Low,
    Medium,
    High,
}

impl FanPreset {
    pub const ALL: [FanPreset; 3] = [FanPreset::Low, FanPreset::Medium, FanPreset::High];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        match self {
            FanPreset::Low => "Low",
            FanPreset::Medium => "Medium",
            FanPreset::High => "High",
        }
    }

    /// The rpm range a preset allows.
    pub fn range(self) -> (i32, i32) {
        match self {
            FanPreset::Low => (500, 2000),
            FanPreset::Medium => (1500, 2500),
            FanPreset::High => (2000, 3200),
        }
    }

    pub fn default_rpm(self) -> i32 {
        match self {
            FanPreset::Low => 1200,
            FanPreset::Medium => 2200,
            FanPreset::High => 2700,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CurvePreset {
    Quiet,
    Balanced,
    Performance,
}

impl CurvePreset {
    pub const ALL: [CurvePreset; 3] = [
        CurvePreset::Quiet,
        CurvePreset::Balanced,
        CurvePreset::Performance,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CurvePreset::Quiet => "Quiet",
            CurvePreset::Balanced => "Balanced",
            CurvePreset::Performance => "Performance",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn default_curve(self) -> [u16; 7] {
        match self {
            CurvePreset::Quiet => [500, 600, 800, 1000, 1300, 1600, 1600],
            CurvePreset::Balanced => [800, 1100, 1350, 1650, 1850, 2000, 2000],
            CurvePreset::Performance => [1200, 1600, 2000, 2400, 2800, 3200, 3200],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sensor {
    Cpu,
    Gpu,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerSettings {
    pub mode: u8,
    pub cpu_boost: u8,
    pub gpu_boost: u8,
    /// Whether the fan is controlled by the app; off means automatic.
    pub fan_enabled: bool,
    /// The fixed fan speed.
    pub fan_rpm: i32,
    /// Keyboard brightness in percent.
    pub brightness: u8,
    /// The brightness the switch turns back on to.
    pub brightness_saved: u8,
    pub logo: u8,
}

impl Default for PowerSettings {
    fn default() -> Self {
        Self {
            mode: 0,
            cpu_boost: 1,
            gpu_boost: 0,
            fan_enabled: false,
            fan_rpm: FanPreset::Medium.default_rpm(),
            brightness: 50,
            brightness_saved: 50,
            logo: 0,
        }
    }
}

/// The fan speed of a curve at a temperature, interpolated between its points.
pub fn curve_rpm_at(curve: &[u16; 7], temp: f64) -> i32 {
    let first = f64::from(CURVE_TEMPS[0]);
    if temp <= first {
        return i32::from(curve[0]);
    }
    for i in 1..CURVE_TEMPS.len() {
        let (t0, t1) = (f64::from(CURVE_TEMPS[i - 1]), f64::from(CURVE_TEMPS[i]));
        if temp <= t1 {
            let (r0, r1) = (f64::from(curve[i - 1]), f64::from(curve[i]));
            return (r0 + (r1 - r0) * (temp - t0) / (t1 - t0)).round() as i32;
        }
    }
    i32::from(curve[curve.len() - 1])
}

impl PowerSettings {
    /// The rpm to send to the daemon: 0 for automatic control.
    pub fn effective_fan_rpm(&self) -> i32 {
        if self.fan_enabled {
            self.fan_rpm
        } else {
            0
        }
    }

    /// The daemon cannot control the fan in its custom mode.
    pub fn fan_control_available(&self) -> bool {
        self.mode != POWER_MODE_CUSTOM
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectKind {
    Static,
    StaticGradient,
    WaveGradient,
    Breathing,
}

impl EffectKind {
    pub const ALL: [EffectKind; 4] = [
        EffectKind::Static,
        EffectKind::StaticGradient,
        EffectKind::WaveGradient,
        EffectKind::Breathing,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EffectKind::Static => "Static",
            EffectKind::StaticGradient => "Static Gradient",
            EffectKind::WaveGradient => "Wave Gradient",
            EffectKind::Breathing => "Breathing",
        }
    }

    pub fn uses_second_color(self) -> bool {
        matches!(self, EffectKind::StaticGradient | EffectKind::WaveGradient)
    }

    fn daemon_name(self) -> &'static str {
        match self {
            EffectKind::Static => "static",
            EffectKind::StaticGradient => "static_gradient",
            EffectKind::WaveGradient => "wave_gradient",
            EffectKind::Breathing => "breathing_single",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyboardSettings {
    pub effect: EffectKind,
    pub color1: [u8; 3],
    pub color2: [u8; 3],
}

impl Default for KeyboardSettings {
    fn default() -> Self {
        Self {
            effect: EffectKind::Static,
            color1: [0, 255, 0],
            color2: [0, 0, 255],
        }
    }
}

impl KeyboardSettings {
    pub fn apply(&self) -> bool {
        let [r, g, b] = self.color1;
        let [r2, g2, b2] = self.color2;
        let params = match self.effect {
            EffectKind::Static => vec![r, g, b],
            EffectKind::StaticGradient | EffectKind::WaveGradient => vec![r, g, b, r2, g2, b2],
            EffectKind::Breathing => vec![r, g, b, 10],
        };
        daemon::set_effect(self.effect.daemon_name(), params)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BatterySettings {
    pub health_optimizer: bool,
    pub threshold: u8,
}

impl Default for BatterySettings {
    fn default() -> Self {
        Self {
            health_optimizer: false,
            threshold: 80,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CoolingPadSettings {
    /// Whether the app controls the pad fan; off means automatic.
    pub fan_enabled: bool,
    /// Smart fan curve instead of a fixed speed.
    pub fan_curve: bool,
    pub fan_preset: FanPreset,
    /// The fixed fan speed.
    pub fan_rpm: i32,
    /// The fixed fan speed remembered for each of `FanPreset::ALL`.
    pub fan_rpms: [i32; 3],
    pub curve_preset: CurvePreset,
    /// The fan speed at each of `CURVE_TEMPS`, for each `CurvePreset`.
    pub curves: [[u16; 7]; 3],
    pub curve_sensor: Sensor,
    /// "off", "static", "breathing" or "wave".
    pub effect: String,
    pub color: [u8; 3],
}

impl Default for CoolingPadSettings {
    fn default() -> Self {
        Self {
            fan_enabled: false,
            fan_curve: false,
            fan_preset: FanPreset::Medium,
            fan_rpm: FanPreset::Medium.default_rpm(),
            fan_rpms: FanPreset::ALL.map(|p| p.default_rpm()),
            curve_preset: CurvePreset::Balanced,
            curves: [
                CurvePreset::Quiet.default_curve(),
                CurvePreset::Balanced.default_curve(),
                CurvePreset::Performance.default_curve(),
            ],
            curve_sensor: Sensor::Cpu,
            effect: "off".into(),
            color: [0, 255, 0],
        }
    }
}

impl CoolingPadSettings {
    pub fn curve(&self) -> &[u16; 7] {
        &self.curves[self.curve_preset.index()]
    }

    /// The rpm to send to the pad: 0 for automatic control.
    pub fn effective_fan_rpm(&self) -> i32 {
        if !self.fan_enabled {
            0
        } else if self.fan_curve {
            let temp = crate::sensors::read(self.curve_sensor).unwrap_or(f64::from(CURVE_TEMPS[0]));
            curve_rpm_at(self.curve(), temp)
        } else {
            self.fan_rpm
        }
    }

    pub fn effect_params(&self) -> Vec<u8> {
        match self.effect.as_str() {
            "static" | "breathing" => self.color.to_vec(),
            _ => vec![],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    pub plugged_in: PowerSettings,
    pub on_battery: PowerSettings,
    pub keyboard: KeyboardSettings,
    pub battery: BatterySettings,
    pub cooling_pad: CoolingPadSettings,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: "Default".into(),
            plugged_in: PowerSettings::default(),
            on_battery: PowerSettings::default(),
            keyboard: KeyboardSettings::default(),
            battery: BatterySettings::default(),
            cooling_pad: CoolingPadSettings::default(),
        }
    }
}

impl Profile {
    pub fn power(&self, plugged_in: bool) -> &PowerSettings {
        if plugged_in {
            &self.plugged_in
        } else {
            &self.on_battery
        }
    }

    pub fn power_mut(&mut self, plugged_in: bool) -> &mut PowerSettings {
        if plugged_in {
            &mut self.plugged_in
        } else {
            &mut self.on_battery
        }
    }

    /// Reads the current state of the daemon into a new profile.
    pub fn from_daemon(name: &str) -> Profile {
        let mut profile = Profile {
            name: name.into(),
            ..Profile::default()
        };
        for plugged_in in [true, false] {
            let ac = daemon::ac_index(plugged_in);
            let power = profile.power_mut(plugged_in);
            if let Some(state) = daemon::get_power(ac) {
                power.mode = state.mode;
                power.cpu_boost = state.cpu.min(3);
                power.gpu_boost = state.gpu;
            }
            if let Some(rpm) = daemon::get_fan_rpm(ac) {
                power.fan_enabled = rpm > 0;
                if rpm > 0 {
                    power.fan_rpm = rpm;
                }
            }
            if let Some(brightness) = daemon::get_brightness(ac) {
                power.brightness = brightness;
                if brightness > 0 {
                    power.brightness_saved = brightness;
                }
            }
            if let Some(logo) = daemon::get_logo(ac) {
                power.logo = logo.min(2);
            }
        }
        if let Some((on, threshold)) = daemon::get_bho() {
            profile.battery = BatterySettings {
                health_optimizer: on,
                threshold,
            };
        }
        profile
    }

    pub fn apply_power(&self, plugged_in: bool) -> bool {
        let ac = daemon::ac_index(plugged_in);
        let power = self.power(plugged_in);
        // HyperBoost needs the cooling pad's power budget, so it is never used on battery.
        let mode = if !plugged_in && power.mode == POWER_MODE_HYPERBOOST {
            0
        } else {
            power.mode
        };
        let mut ok = daemon::set_power(ac, mode, power.cpu_boost, power.gpu_boost);
        ok &= daemon::set_fan_rpm(ac, power.effective_fan_rpm());
        ok &= daemon::set_brightness(ac, power.brightness);
        ok &= daemon::set_logo(ac, power.logo);
        ok
    }

    pub fn apply_battery(&self) -> bool {
        daemon::set_bho(self.battery.health_optimizer, self.battery.threshold)
    }

    pub fn apply_cooling_pad(&self) -> bool {
        let mut ok = daemon::set_cooling_pad_fan(self.cooling_pad.effective_fan_rpm());
        ok &= daemon::set_cooling_pad_effect(
            &self.cooling_pad.effect,
            self.cooling_pad.effect_params(),
        );
        ok
    }

    /// Writes every setting of the profile to the daemon.
    pub fn apply_all(&self, has_battery_optimizer: bool, cooling_pad_present: bool) -> bool {
        let mut ok = self.apply_power(true);
        ok &= self.apply_power(false);
        ok &= self.keyboard.apply();
        if has_battery_optimizer {
            ok &= self.apply_battery();
        }
        if cooling_pad_present {
            ok &= self.apply_cooling_pad();
        }
        ok
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileStore {
    pub active: String,
    pub profiles: Vec<Profile>,
}

impl Default for ProfileStore {
    fn default() -> Self {
        Self {
            active: "Default".into(),
            profiles: vec![Profile::default()],
        }
    }
}

impl ProfileStore {
    fn path() -> PathBuf {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        home.join(PROFILES_FILE)
    }

    pub fn load() -> Option<ProfileStore> {
        let text = fs::read_to_string(Self::path()).ok()?;
        let mut store: ProfileStore = serde_json::from_str(&text).ok()?;
        if store.profiles.is_empty() {
            return None;
        }
        if store.get(&store.active).is_none() {
            store.active = store.profiles[0].name.clone();
        }
        Some(store)
    }

    pub fn save(&self) -> io::Result<()> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, json)
    }

    pub fn get(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name == name)
    }

    pub fn active_profile(&self) -> &Profile {
        self.get(&self.active).unwrap_or(&self.profiles[0])
    }

    pub fn active_profile_mut(&mut self) -> &mut Profile {
        let index = self
            .profiles
            .iter()
            .position(|p| p.name == self.active)
            .unwrap_or(0);
        &mut self.profiles[index]
    }

    pub fn names(&self) -> Vec<String> {
        self.profiles.iter().map(|p| p.name.clone()).collect()
    }

    /// `base` if it is free, else `base 2`, `base 3`, ...
    pub fn unique_name(&self, base: &str) -> String {
        let base = base.trim();
        let base = if base.is_empty() { "Profile" } else { base };
        if self.get(base).is_none() {
            return base.to_string();
        }
        (2..)
            .map(|n| format!("{base} {n}"))
            .find(|candidate| self.get(candidate).is_none())
            .expect("an unbounded range always yields a free name")
    }

    /// Adds `profile` under a unique name, makes it active and returns the name.
    pub fn add(&mut self, mut profile: Profile) -> String {
        profile.name = self.unique_name(&profile.name);
        let name = profile.name.clone();
        self.profiles.push(profile);
        self.active = name.clone();
        name
    }

    pub fn duplicate_active(&mut self) -> String {
        let mut copy = self.active_profile().clone();
        copy.name = format!("{} copy", copy.name);
        self.add(copy)
    }

    pub fn rename_active(&mut self, new_name: &str) {
        let new_name = new_name.trim();
        if new_name.is_empty() || new_name == self.active || self.get(new_name).is_some() {
            return;
        }
        self.active_profile_mut().name = new_name.to_string();
        self.active = new_name.to_string();
    }

    /// Removes the active profile; the last remaining profile cannot be removed.
    pub fn delete_active(&mut self) -> bool {
        if self.profiles.len() <= 1 {
            return false;
        }
        let index = self
            .profiles
            .iter()
            .position(|p| p.name == self.active)
            .unwrap_or(0);
        self.profiles.remove(index);
        self.active = self.profiles[index.min(self.profiles.len() - 1)]
            .name
            .clone();
        true
    }
}
