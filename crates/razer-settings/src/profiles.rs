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

/// The speed range of the cooling pad fan; the laptop fan range depends on the model.
pub const FAN_MIN_RPM: i32 = 500;
pub const FAN_MAX_RPM: i32 = 3200;
/// Temperatures (°C) of the points of a fan curve.
pub const CURVE_TEMPS: [i32; 7] = [40, 50, 60, 70, 80, 90, 100];

/// The name a new profile starts with: the hostname of this computer.
pub fn default_profile_name() -> String {
    fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|name| name.trim().to_string())
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Profile".into())
}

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
    AudioMeter,
    Breathing,
    Fire,
    Reactive,
    Ripple,
    SpectrumCycling,
    Starlight,
    Static,
    StaticGradient,
    Tidal,
    Wave,
    WaveGradient,
    Wheel,
}

impl EffectKind {
    /// In the order the effect list shows them.
    pub const ALL: [EffectKind; 13] = [
        EffectKind::AudioMeter,
        EffectKind::Breathing,
        EffectKind::Fire,
        EffectKind::Reactive,
        EffectKind::Ripple,
        EffectKind::SpectrumCycling,
        EffectKind::Starlight,
        EffectKind::Static,
        EffectKind::StaticGradient,
        EffectKind::Tidal,
        EffectKind::Wave,
        EffectKind::WaveGradient,
        EffectKind::Wheel,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EffectKind::AudioMeter => "Audio Meter",
            EffectKind::Breathing => "Breathing",
            EffectKind::Fire => "Fire",
            EffectKind::Reactive => "Reactive",
            EffectKind::Ripple => "Ripple",
            EffectKind::SpectrumCycling => "Spectrum Cycling",
            EffectKind::Starlight => "Starlight",
            EffectKind::Static => "Static",
            EffectKind::StaticGradient => "Static Gradient",
            EffectKind::Tidal => "Tidal",
            EffectKind::Wave => "Wave",
            EffectKind::WaveGradient => "Wave Gradient",
            EffectKind::Wheel => "Wheel",
        }
    }

    pub fn uses_color(self) -> bool {
        !matches!(
            self,
            EffectKind::AudioMeter
                | EffectKind::Fire
                | EffectKind::SpectrumCycling
                | EffectKind::Wave
                | EffectKind::Wheel
        )
    }

    pub fn uses_second_color(self) -> bool {
        matches!(
            self,
            EffectKind::StaticGradient
                | EffectKind::WaveGradient
                | EffectKind::Breathing
                | EffectKind::Starlight
                | EffectKind::Tidal
        )
    }

    /// Whether the effect can pick its own random colours instead of the chosen ones.
    pub fn uses_random(self) -> bool {
        matches!(
            self,
            EffectKind::Breathing | EffectKind::Starlight | EffectKind::Tidal
        )
    }

    /// Whether the effect has a duration (fade time) setting.
    pub fn uses_duration(self) -> bool {
        matches!(self, EffectKind::Reactive | EffectKind::Starlight)
    }

    /// The icons of the direction options: the default direction, then the reversed one.
    pub fn direction_icons(self) -> Option<([String; 2], f64)> {
        use crate::ui::icons::{
            direction_ccw, direction_cw, direction_inward, direction_left, direction_outward,
            direction_right,
        };
        match self {
            EffectKind::Tidal => Some(([direction_outward(), direction_inward()], 22.0)),
            EffectKind::Wave => Some(([direction_right(), direction_left()], 22.0)),
            EffectKind::Wheel => Some(([direction_cw(), direction_ccw()], 22.0)),
            _ => None,
        }
    }

    /// A short explanation for effects that depend on more than colours.
    pub fn note(self) -> Option<&'static str> {
        match self {
            EffectKind::AudioMeter => Some("An equalizer of the default audio output, bass on the left. Needs parec (PulseAudio or PipeWire-Pulse)."),
            EffectKind::Reactive | EffectKind::Ripple => Some("Lights up from the keys you press."),
            _ => None,
        }
    }

    fn daemon_name(self) -> &'static str {
        match self {
            EffectKind::AudioMeter => "audio_meter",
            EffectKind::Breathing => "breathing_single",
            EffectKind::Fire => "fire",
            EffectKind::Reactive => "reactive",
            EffectKind::Ripple => "ripple",
            EffectKind::SpectrumCycling => "spectrum_cycling",
            EffectKind::Starlight => "starlight",
            EffectKind::Static => "static",
            EffectKind::StaticGradient => "static_gradient",
            EffectKind::Tidal => "tidal",
            EffectKind::Wave => "wave",
            EffectKind::WaveGradient => "wave_gradient",
            EffectKind::Wheel => "wheel",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyboardSettings {
    pub effect: EffectKind,
    pub color1: [u8; 3],
    pub color2: [u8; 3],
    /// Use a random colour instead of the chosen ones, for effects that support it.
    pub random_color: bool,
    /// How long a key stays lit, in tenths of a second.
    pub duration: u8,
    /// Run in the reverse of the default direction.
    pub reverse: bool,
}

/// The duration range of the effects that have one, in tenths of a second.
pub const EFFECT_DURATION_RANGE: (u8, u8) = (5, 30);

impl Default for KeyboardSettings {
    fn default() -> Self {
        Self {
            effect: EffectKind::Static,
            color1: [0, 255, 0],
            color2: [0, 0, 255],
            random_color: false,
            duration: 16,
            reverse: false,
        }
    }
}

impl KeyboardSettings {
    pub fn apply(&self) -> bool {
        let [r, g, b] = self.color1;
        let [r2, g2, b2] = self.color2;
        let random = u8::from(self.random_color);
        let duration = self
            .duration
            .clamp(EFFECT_DURATION_RANGE.0, EFFECT_DURATION_RANGE.1);
        let reverse = u8::from(self.reverse);
        let params = match self.effect {
            EffectKind::Static | EffectKind::Ripple => vec![r, g, b],
            EffectKind::Reactive => vec![r, g, b, duration],
            EffectKind::StaticGradient | EffectKind::WaveGradient => vec![r, g, b, r2, g2, b2],
            EffectKind::Starlight => vec![r, g, b, r2, g2, b2, random, duration],
            EffectKind::Tidal => vec![r, g, b, r2, g2, b2, random, reverse],
            EffectKind::Breathing => vec![
                r,
                g,
                b,
                10,
                r2,
                g2,
                b2,
                if self.random_color { 2 } else { 1 },
            ],
            EffectKind::Wave | EffectKind::Wheel => vec![reverse],
            EffectKind::AudioMeter | EffectKind::Fire | EffectKind::SpectrumCycling => vec![],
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
    pub ramp_enabled: bool,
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
            ramp_enabled: true,
            effect: "off".into(),
            color: [0, 255, 0],
        }
    }
}

impl CoolingPadSettings {
    pub fn curve(&self) -> &[u16; 7] {
        &self.curves[self.curve_preset.index()]
    }

    /// Writes the fan settings to the daemon, which follows the smart fan curve itself.
    pub fn apply_fan(&self) -> bool {
        let curve_on = self.fan_enabled && self.fan_curve;
        let sensor = match self.curve_sensor {
            Sensor::Cpu => 0,
            Sensor::Gpu => 1,
        };
        let mut ok =
            daemon::set_cooling_pad_curve(curve_on, sensor, *self.curve(), self.ramp_enabled);
        if !curve_on {
            // 0 is automatic control.
            ok &= daemon::set_cooling_pad_fan(if self.fan_enabled { self.fan_rpm } else { 0 });
        }
        let mut rpms = self.fan_rpms;
        if self.fan_enabled && !self.fan_curve {
            rpms[self.fan_preset.index()] = self.fan_rpm;
        }
        ok &= daemon::set_cooling_pad_presets(rpms, self.curves, self.active_preset());
        ok
    }

    /// The index FN+F cycles with: the fixed speeds, then the curves.
    fn active_preset(&self) -> Option<u8> {
        if !self.fan_enabled {
            return None;
        }
        let index = if self.fan_curve {
            FanPreset::ALL.len() + self.curve_preset.index()
        } else {
            self.fan_preset.index()
        };
        u8::try_from(index).ok()
    }

    /// Follows a preset that FN+F switched the daemon to.
    pub fn select_preset(&mut self, index: u8) {
        let index = usize::from(index);
        self.fan_enabled = true;
        if let Some(preset) = FanPreset::ALL.get(index).copied() {
            self.fan_curve = false;
            self.fan_preset = preset;
            self.fan_rpm = self.fan_rpms[index].clamp(preset.range().0, preset.range().1);
        } else if let Some(preset) = CurvePreset::ALL.get(index - FanPreset::ALL.len()).copied() {
            self.fan_curve = true;
            self.curve_preset = preset;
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
    /// Plugged in and on battery share one keyboard brightness.
    pub lighting_linked: bool,
    pub customize: daemon::CustomizeSettings,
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
            lighting_linked: false,
            customize: daemon::CustomizeSettings::default(),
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
        let mut ok = self.cooling_pad.apply_fan();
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
        ok &= daemon::set_customize(self.customize);
        if has_battery_optimizer {
            ok &= self.apply_battery();
        }
        // The daemon keeps the cooling pad settings while the pad is unplugged and applies them
        // when it is connected again, so they are always sent, but only count when the pad is there.
        let pad_ok = self.apply_cooling_pad();
        if cooling_pad_present {
            ok &= pad_ok;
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

    /// `base` if it is free, else `base 1`, `base 2`, ...
    pub fn unique_name(&self, base: &str) -> String {
        let base = base.trim();
        let base = if base.is_empty() { "Profile" } else { base };
        if self.get(base).is_none() {
            return base.to_string();
        }
        (1..)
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
