//! Typed client for the razer daemon socket.

use std::thread;
use std::time::Duration;

use service::comms::{
    self, DaemonCommand, DaemonEvent, DaemonResponse, RequestError, ShortcutNotifications,
};
pub use service::comms::{BatteryStatus, ChargeState, CustomizeSettings};

/// Fixed AC indexes used by the daemon protocol.
pub const AC_BATTERY: usize = 0;
pub const AC_PLUGGED: usize = 1;

pub fn ac_index(plugged_in: bool) -> usize {
    if plugged_in {
        AC_PLUGGED
    } else {
        AC_BATTERY
    }
}

fn send(command: DaemonCommand) -> Option<DaemonResponse> {
    comms::request(command).ok()
}

/// Whether the daemon can be used.
#[derive(Debug, Clone, PartialEq)]
pub enum Connection {
    Running(String),
    NotRunning,
    /// A daemon from another BladeControl version runs, often because it was not restarted after
    /// an upgrade.
    Incompatible,
}

pub fn connection() -> Connection {
    match comms::request(DaemonCommand::GetDeviceName) {
        Ok(DaemonResponse::GetDeviceName { name }) => Connection::Running(name),
        // Every daemon answers this request, so silence means it did not understand it.
        Err(RequestError::Incompatible | RequestError::NoAnswer) => Connection::Incompatible,
        _ => Connection::NotRunning,
    }
}

/// True if a daemon answers that speaks the same protocol version.
pub fn is_running() -> bool {
    device_name().is_some()
}

/// What `watch` reports.
#[derive(Debug, Clone, Copy)]
pub enum Event {
    Connected,
    Disconnected,
    Changed(DaemonEvent),
}

/// Follows the daemon on a background thread: when it starts or stops and what changes.
pub fn watch(on_event: impl Fn(Event) + Send + 'static) {
    // Connecting fails right away while the daemon is stopped, so retrying is cheap. A daemon
    // of another version logs each attempt, so it is asked less often.
    const RETRY: Duration = Duration::from_secs(2);
    const RETRY_INCOMPATIBLE: Duration = Duration::from_secs(30);
    thread::spawn(move || loop {
        let wait = match comms::subscribe() {
            Ok(mut stream) => {
                on_event(Event::Connected);
                while let Ok(event) = comms::read_message::<DaemonEvent>(&mut stream) {
                    on_event(Event::Changed(event));
                }
                on_event(Event::Disconnected);
                RETRY
            }
            Err(RequestError::Incompatible | RequestError::NoAnswer) => RETRY_INCOMPATIBLE,
            Err(_) => RETRY,
        };
        thread::sleep(wait);
    });
}

pub fn device_name() -> Option<String> {
    match connection() {
        Connection::Running(name) => Some(name),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PowerState {
    pub mode: u8,
    pub cpu: u8,
    pub gpu: u8,
}

pub fn get_power(ac: usize) -> Option<PowerState> {
    let mode = match send(DaemonCommand::GetPwrLevel { ac })? {
        DaemonResponse::GetPwrLevel { pwr } => pwr,
        _ => return None,
    };
    let cpu = match send(DaemonCommand::GetCPUBoost { ac })? {
        DaemonResponse::GetCPUBoost { cpu } => cpu,
        _ => return None,
    };
    let gpu = match send(DaemonCommand::GetGPUBoost { ac })? {
        DaemonResponse::GetGPUBoost { gpu } => gpu,
        _ => return None,
    };
    Some(PowerState { mode, cpu, gpu })
}

pub fn set_power(ac: usize, mode: u8, cpu: u8, gpu: u8) -> bool {
    matches!(
        send(DaemonCommand::SetPowerMode {
            ac,
            pwr: mode,
            cpu,
            gpu
        }),
        Some(DaemonResponse::SetPowerMode { result: true })
    )
}

pub fn get_fan_rpm(ac: usize) -> Option<i32> {
    match send(DaemonCommand::GetFanSpeed { ac })? {
        DaemonResponse::GetFanSpeed { rpm } => Some(rpm),
        _ => None,
    }
}

pub fn set_fan_rpm(ac: usize, rpm: i32) -> bool {
    matches!(
        send(DaemonCommand::SetFanSpeed { ac, rpm }),
        Some(DaemonResponse::SetFanSpeed { result: true })
    )
}

pub fn get_brightness(ac: usize) -> Option<u8> {
    match send(DaemonCommand::GetBrightness { ac })? {
        DaemonResponse::GetBrightness { result } => Some(result),
        _ => None,
    }
}

pub fn set_brightness(ac: usize, val: u8) -> bool {
    matches!(
        send(DaemonCommand::SetBrightness { ac, val }),
        Some(DaemonResponse::SetBrightness { result: true })
    )
}

pub fn set_global_shortcuts(enabled: bool) -> Result<(), String> {
    match comms::request(DaemonCommand::SetGlobalShortcuts { enabled }) {
        Ok(DaemonResponse::SetGlobalShortcuts { result: true, .. }) => Ok(()),
        Ok(DaemonResponse::SetGlobalShortcuts {
            result: false,
            error,
        }) => Err(error.unwrap_or_else(|| "The daemon could not update global shortcuts.".into())),
        Err(error) => Err(format!("{error:?}")),
        _ => Err("The daemon returned an unexpected response.".into()),
    }
}

pub fn set_customize(settings: CustomizeSettings) -> bool {
    matches!(
        send(DaemonCommand::SetCustomize { settings }),
        Some(DaemonResponse::SetCustomize { result: true })
    )
}

pub fn get_customize() -> Option<CustomizeSettings> {
    match send(DaemonCommand::GetCustomize)? {
        DaemonResponse::GetCustomize { settings } => Some(settings),
        _ => None,
    }
}

pub fn set_shortcut_notifications(backend: ShortcutNotifications) -> bool {
    matches!(
        send(DaemonCommand::SetShortcutNotifications { backend }),
        Some(DaemonResponse::SetShortcutNotifications { result: true })
    )
}

pub fn get_logo(ac: usize) -> Option<u8> {
    match send(DaemonCommand::GetLogoLedState { ac })? {
        DaemonResponse::GetLogoLedState { logo_state } => Some(logo_state),
        _ => None,
    }
}

pub fn set_logo(ac: usize, logo_state: u8) -> bool {
    matches!(
        send(DaemonCommand::SetLogoLedState { ac, logo_state }),
        Some(DaemonResponse::SetLogoLedState { result: true })
    )
}

pub fn set_effect(name: &str, params: Vec<u8>) -> bool {
    matches!(
        send(DaemonCommand::SetEffect {
            name: name.into(),
            params
        }),
        Some(DaemonResponse::SetEffect { result: true })
    )
}

pub fn get_battery_status() -> Option<BatteryStatus> {
    match send(DaemonCommand::GetBatteryStatus)? {
        DaemonResponse::GetBatteryStatus { status } => status,
        _ => None,
    }
}

pub fn get_bho() -> Option<(bool, u8)> {
    match send(DaemonCommand::GetBatteryHealthOptimizer())? {
        DaemonResponse::GetBatteryHealthOptimizer { is_on, threshold } => Some((is_on, threshold)),
        _ => None,
    }
}

pub fn set_bho(is_on: bool, threshold: u8) -> bool {
    matches!(
        send(DaemonCommand::SetBatteryHealthOptimizer { is_on, threshold }),
        Some(DaemonResponse::SetBatteryHealthOptimizer { result: true })
    )
}

pub fn set_full_charge_once(enabled: bool) -> bool {
    matches!(
        send(DaemonCommand::SetFullChargeOnce { enabled }),
        Some(DaemonResponse::SetFullChargeOnce { result: true })
    )
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CoolingPadState {
    pub present: bool,
    pub fan_rpm: i32,
    pub effect: String,
    pub effect_params: Vec<u8>,
}

pub fn get_cooling_pad() -> Option<CoolingPadState> {
    match send(DaemonCommand::GetCoolingPadState)? {
        DaemonResponse::GetCoolingPadState {
            present,
            fan_rpm,
            effect,
            effect_params,
        } => Some(CoolingPadState {
            present,
            fan_rpm,
            effect,
            effect_params,
        }),
        _ => None,
    }
}

pub fn set_cooling_pad_fan(rpm: i32) -> bool {
    matches!(
        send(DaemonCommand::SetCoolingPadFanSpeed { rpm }),
        Some(DaemonResponse::SetCoolingPadFanSpeed { result: true })
    )
}

pub fn set_cooling_pad_presets(rpms: [i32; 3], curves: [[u16; 7]; 3], active: Option<u8>) -> bool {
    matches!(
        send(DaemonCommand::SetCoolingPadPresets {
            rpms,
            curves,
            active
        }),
        Some(DaemonResponse::SetCoolingPadPresets { result: true })
    )
}

pub fn get_cooling_pad_preset() -> Option<u8> {
    match send(DaemonCommand::GetCoolingPadPreset)? {
        DaemonResponse::GetCoolingPadPreset { active } => active,
        _ => None,
    }
}

pub fn set_cooling_pad_curve(
    enabled: bool,
    sensor: u8,
    curve: [u16; 7],
    ramp_enabled: bool,
) -> bool {
    matches!(
        send(DaemonCommand::SetCoolingPadCurve {
            enabled,
            sensor,
            curve,
            ramp_enabled,
        }),
        Some(DaemonResponse::SetCoolingPadCurve { result: true })
    )
}

pub fn set_cooling_pad_effect(name: &str, params: Vec<u8>) -> bool {
    matches!(
        send(DaemonCommand::SetCoolingPadEffect {
            name: name.into(),
            params
        }),
        Some(DaemonResponse::SetCoolingPadEffect { result: true })
    )
}
