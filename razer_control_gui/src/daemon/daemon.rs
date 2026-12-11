use std::os::unix::net::UnixStream;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time;

use dbus::blocking::Connection;
use dbus::{arg, Message};
use log::*;
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

use service::comms;

mod config;
mod dbus_generated;
mod device;
mod events;
mod kbd;
mod sensors;

use dbus_generated::*;
use device::DeviceManager;
use kbd::{Effect, EffectManager};

static EFFECT_MANAGER: LazyLock<Mutex<EffectManager>> = LazyLock::new(init_effect_manager);
static DEV_MANAGER: LazyLock<Mutex<DeviceManager>> = LazyLock::new(init_dev_manager);

fn init_effect_manager() -> Mutex<EffectManager> {
    Mutex::new(EffectManager::new())
}

fn init_dev_manager() -> Mutex<DeviceManager> {
    match DeviceManager::read_laptops_file() {
        Ok(c) => Mutex::new(c),
        Err(_) => Mutex::new(device::DeviceManager::new()),
    }
}

/// Returns a locked MutexGuard with the effect manager
fn effect_manager() -> MutexGuard<'static, EffectManager> {
    EFFECT_MANAGER
        .lock()
        .expect("code should not panic while holding the effect manager guard")
}

/// Returns a locked MutexGuard with the device manager
fn dev_manager() -> MutexGuard<'static, DeviceManager> {
    DEV_MANAGER
        .lock()
        .expect("code should not panic while holding the device manager guard")
}

// Main function for daemon
fn main() {
    if std::env::args()
        .nth(1)
        .is_some_and(|arg| arg == "--version" || arg == "-V")
    {
        println!("daemon {}", env!("BLADECONTROL_VERSION"));
        return;
    }
    setup_panic_hook();
    init_logging();
    info!("BladeControl daemon {}", env!("BLADECONTROL_VERSION"));

    {
        let mut d = dev_manager();
        d.discover_devices();
        if let Some(laptop) = d.get_device() {
            println!("supported device: {:?}", laptop.get_name());
        } else {
            println!("no supported device found");
            std::process::exit(1);
        }
    }

    {
        let mut d = dev_manager();
        // Without UPower (early at boot) sysfs answers; if neither does, assume AC until the
        // power monitor connects and reports the real state.
        let online = device::ac_online().unwrap_or_else(|| {
            warn!("Could not read the power state, assuming AC");
            true
        });
        info!("AC0 online: {:?}", online);
        d.set_ac_state(online);
        d.restore_bho();
        d.refresh_cooling_pad();
        d.restore_standard_effect();
        if let Ok(json) = config::Configuration::read_effects_file() {
            effect_manager().load_from_save(json);
        } else {
            println!("No effects save, creating a new one");
            // No effects found, start with a green static layer, just like synapse
            if let Some(effect) = kbd::effects::Static::create(vec![0, 255, 0]) {
                effect_manager().push_effect(effect, [true; 90]);
            }
        }
    }

    start_keyboard_animator_task();
    start_cooling_pad_monitor_task();
    start_screensaver_monitor_task();
    start_battery_monitor_task();
    let clean_thread = start_shutdown_task();

    if let Some(listener) = comms::create() {
        for stream in listener.incoming().flatten() {
            // A client that is slow to send must not hold up the others.
            thread::spawn(move || handle_data(stream));
        }
    } else {
        eprintln!("Could not create Unix socket!");
        std::process::exit(1);
    }
    clean_thread.join().unwrap();
}

/// Installs a custom panic hook to perform cleanup when the daemon crashes
fn setup_panic_hook() {
    let default_panic_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        error!("Something went wrong! Removing the socket path");
        if std::fs::metadata(comms::SOCKET_PATH).is_ok() {
            let _ = std::fs::remove_file(comms::SOCKET_PATH);
        }
        default_panic_hook(info);
    }));
}

fn init_logging() {
    let mut builder = env_logger::Builder::from_default_env();
    builder.target(env_logger::Target::Stderr);
    builder.filter_level(log::LevelFilter::Info);
    builder.format_timestamp_millis();
    builder.parse_env("RAZER_LAPTOP_CONTROL_LOG");
    builder.init();
}

/// Handles keyboard animations
pub fn start_keyboard_animator_task() -> JoinHandle<()> {
    // Start the keyboard animator thread,
    thread::spawn(|| loop {
        let light_control_enabled = dev_manager().get_light_control();

        if light_control_enabled {
            if let Some(laptop) = dev_manager().get_device() {
                effect_manager().update(laptop);
            }
        }

        thread::sleep(std::time::Duration::from_millis(kbd::ANIMATION_SLEEP_MS));
    })
}

pub fn start_cooling_pad_monitor_task() -> JoinHandle<()> {
    thread::spawn(|| loop {
        if let Some((hid_api, candidates)) = device::scan_cooling_pads() {
            dev_manager().apply_cooling_pad_scan(&hid_api, candidates);
        }
        // Reading a sensor can be slow (nvidia-smi), so it happens without the lock.
        let request = dev_manager().fan_curve_request();
        if let Some((generation, sensor)) = request {
            let temp = sensors::read(sensor);
            dev_manager().apply_fan_curve(generation, temp);
        }
        thread::sleep(std::time::Duration::from_secs(2));
    })
}

fn start_screensaver_monitor_task() -> JoinHandle<()> {
    thread::spawn(move || {
        let dbus_session = match Connection::new_session() {
            Ok(connection) => connection,
            Err(error) => {
                error!(
                    "No session D-Bus, screen saver and idle handling disabled: {}",
                    error
                );
                return;
            }
        };
        let proxy = dbus_session.with_proxy(
            "org.gnome.Mutter.DisplayConfig",
            "/org/gnome/Mutter/DisplayConfig",
            time::Duration::from_millis(5000),
        );
        let _id = proxy.match_signal(
            |h: dbus_mutter_displayconfig::OrgFreedesktopDBusPropertiesPropertiesChanged,
             _: &Connection,
             _: &Message| {
                let online: Option<&i32> = arg::prop_cast(&h.changed_properties, "PowerSaveMode");
                if let Some(online) = online {
                    if *online == 3 {
                        dev_manager().light_off();
                    } else if *online == 0 {
                        dev_manager().restore_light();
                    }
                }
                true
            },
        );
        let proxy_idle = dbus_session.with_proxy(
            "org.gnome.Mutter.IdleMonitor",
            "/org/gnome/Mutter/IdleMonitor/Core",
            time::Duration::from_millis(5000),
        );
        let _id = proxy_idle.match_signal(
            |h: dbus_mutter_idlemonitor::OrgGnomeMutterIdleMonitorWatchFired,
             _: &Connection,
             _: &Message| {
                {
                    let mut d = dev_manager();
                    if d.idle_id == h.id {
                        println!("idle trigger {:?}", h.id);
                        d.light_off();
                    } else if d.active_id == h.id {
                        println!("active trigger {:?}", h.id);
                        d.restore_light();
                    }
                }
                true
            },
        );
        let proxy = dbus_session.with_proxy(
            "org.freedesktop.ScreenSaver",
            "/org/freedesktop/ScreenSaver",
            time::Duration::from_millis(5000),
        );
        let _id = proxy.match_signal(
            |h: screensaver::OrgFreedesktopScreenSaverActiveChanged,
             _: &Connection,
             _: &Message| {
                println!("ActiveChanged {:?}", h.arg0);
                {
                    let mut d = dev_manager();
                    if h.arg0 {
                        d.light_off();
                    } else {
                        d.restore_light();
                    }
                }
                true
            },
        );

        loop {
            if let Ok(res) = dbus_session.process(time::Duration::from_millis(1000)) {
                if res {
                    dev_manager().add_active_watch(&proxy_idle);
                }
                dev_manager().add_idle_watch(&proxy_idle);
            }
        }
    })
}

fn start_battery_monitor_task() -> JoinHandle<()> {
    thread::spawn(move || loop {
        // The system bus can restart or be unavailable early at boot, so reconnect instead of dying.
        if let Err(error) = run_battery_monitor() {
            error!("Power monitor stopped: {}", error);
        }
        thread::sleep(time::Duration::from_secs(5));
    })
}

fn run_battery_monitor() -> Result<(), dbus::Error> {
    {
        let dbus_system = Connection::new_system()?;
        info!("Connected to the system D-Bus");

        let proxy_ac = dbus_system.with_proxy(
            "org.freedesktop.UPower",
            device::upower_paths().0.as_str(),
            time::Duration::from_millis(5000),
        );

        let proxy_battery = dbus_system.with_proxy(
            "org.freedesktop.UPower",
            device::upower_paths().1.as_str(),
            time::Duration::from_millis(5000),
        );

        let proxy_login = dbus_system.with_proxy(
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            time::Duration::from_millis(5000),
        );

        let _id = proxy_ac.match_signal(
            |h: battery::OrgFreedesktopDBusPropertiesPropertiesChanged,
             _: &Connection,
             _: &Message| {
                let online: Option<&bool> = arg::prop_cast(&h.changed_properties, "Online");
                if let Some(online) = online {
                    dev_manager().sync_ac_state(*online);
                }
                true
            },
        )?;
        // The power state may have changed while UPower was not available.
        {
            use battery::OrgFreedesktopUPowerDevice;
            if let Ok(online) = proxy_ac.online() {
                dev_manager().sync_ac_state(online);
            }
        }

        let _id = proxy_battery.match_signal(
            |h: battery::OrgFreedesktopDBusPropertiesPropertiesChanged,
             _: &Connection,
             _: &Message| {
                let perc: Option<&f64> = arg::prop_cast(&h.changed_properties, "Percentage");
                if let Some(perc) = perc {
                    info!("Battery percentage: {:.1}", perc);
                }
                if ["Percentage", "State", "EnergyRate"]
                    .iter()
                    .any(|name| h.changed_properties.contains_key(*name))
                {
                    events::notify(comms::DaemonEvent::BatteryStatusChanged);
                }
                true
            },
        )?;

        let _id = proxy_login.match_signal(
            |h: login1::OrgFreedesktopLogin1ManagerPrepareForSleep, _: &Connection, _: &Message| {
                info!("PrepareForSleep {:?}", h.start);
                if h.start {
                    dev_manager().light_off();
                } else {
                    // The EC and USB devices are not ready right after waking up and drop commands, so
                    // the settings are written back after a delay, and once more in case that was too early.
                    thread::spawn(|| {
                        for delay in [2, 5] {
                            thread::sleep(time::Duration::from_secs(delay));
                            dev_manager().restore_after_resume();
                        }
                    });
                }
                true
            },
        )?;

        loop {
            dbus_system.process(time::Duration::from_millis(1000))?;
        }
    }
}

/// Monitors signals and stops the daemon when receiving one
pub fn start_shutdown_task() -> JoinHandle<()> {
    thread::spawn(|| {
        let mut signals = Signals::new([SIGINT, SIGTERM]).unwrap();
        let _ = signals.forever().next();

        // If we reach this point, we have a signal and it is time to exit
        println!("Received signal, cleaning up");
        let json = effect_manager().save();
        if let Err(error) = config::Configuration::write_effects_save(json) {
            error!("Error writing config {}", error);
        }
        if std::fs::metadata(comms::SOCKET_PATH).is_ok() {
            let _ = std::fs::remove_file(comms::SOCKET_PATH);
        }
        std::process::exit(0);
    })
}

fn handle_data(mut stream: UnixStream) {
    // A client that connects and stays silent must not block the daemon.
    let timeout = Some(time::Duration::from_secs(2));
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);
    let cmd = match comms::read_message::<comms::DaemonCommand>(&mut stream) {
        Ok(cmd) => cmd,
        // Connecting without sending anything is how clients check that the daemon runs.
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return,
        Err(error) if comms::is_version_mismatch(&error) => {
            warn!("Ignoring a request from another version: {error}");
            let _ = comms::write_version_reply(&mut stream);
            return;
        }
        Err(error) => {
            warn!("Ignoring an invalid request: {error}");
            return;
        }
    };
    debug!("REQ: {:?}", cmd);
    if matches!(cmd, comms::DaemonCommand::Subscribe) {
        if comms::write_message(&mut stream, &comms::DaemonResponse::Subscribed).is_ok() {
            events::add(stream);
        }
        return;
    }
    if let Some(response) = process_client_request(cmd) {
        if let Err(error) = comms::write_message(&mut stream, &response) {
            println!("Client disconnected with error: {error}");
        }
    }
}

pub fn process_client_request(cmd: comms::DaemonCommand) -> Option<comms::DaemonResponse> {
    let mut d = dev_manager();
    match cmd {
        comms::DaemonCommand::SetPowerMode { ac, pwr, cpu, gpu } => {
            Some(comms::DaemonResponse::SetPowerMode {
                result: d.set_power_mode(ac, pwr, cpu, gpu),
            })
        }
        comms::DaemonCommand::SetFanSpeed { ac, rpm } => Some(comms::DaemonResponse::SetFanSpeed {
            result: d.set_fan_rpm(ac, rpm),
        }),
        comms::DaemonCommand::SetLogoLedState { ac, logo_state } => {
            Some(comms::DaemonResponse::SetLogoLedState {
                result: d.set_logo_led_state(ac, logo_state),
            })
        }
        comms::DaemonCommand::SetBrightness { ac, val } => {
            Some(comms::DaemonResponse::SetBrightness {
                result: d.set_brightness(ac, val),
            })
        }
        comms::DaemonCommand::SetIdle { ac, val } => Some(comms::DaemonResponse::SetIdle {
            result: d.change_idle(ac, val),
        }),
        comms::DaemonCommand::SetSync { sync } => Some(comms::DaemonResponse::SetSync {
            result: d.set_sync(sync),
        }),
        comms::DaemonCommand::GetBrightness { ac } => Some(comms::DaemonResponse::GetBrightness {
            result: d.get_brightness(ac),
        }),
        comms::DaemonCommand::GetLogoLedState { ac } => {
            Some(comms::DaemonResponse::GetLogoLedState {
                logo_state: d.get_logo_led_state(ac),
            })
        }
        comms::DaemonCommand::GetKeyboardRGB { layer } => {
            let map = effect_manager().get_map(layer);
            Some(comms::DaemonResponse::GetKeyboardRGB {
                layer,
                rgbdata: map,
            })
        }
        comms::DaemonCommand::GetSync() => {
            Some(comms::DaemonResponse::GetSync { sync: d.get_sync() })
        }
        comms::DaemonCommand::GetFanSpeed { ac } => Some(comms::DaemonResponse::GetFanSpeed {
            rpm: d.get_fan_rpm(ac),
        }),
        comms::DaemonCommand::GetPwrLevel { ac } => Some(comms::DaemonResponse::GetPwrLevel {
            pwr: d.get_power_mode(ac),
        }),
        comms::DaemonCommand::GetCPUBoost { ac } => Some(comms::DaemonResponse::GetCPUBoost {
            cpu: d.get_cpu_boost(ac),
        }),
        comms::DaemonCommand::GetGPUBoost { ac } => Some(comms::DaemonResponse::GetGPUBoost {
            gpu: d.get_gpu_boost(ac),
        }),
        comms::DaemonCommand::SetEffect { name, params } => {
            let mut res;
            {
                let mut k = effect_manager();
                res = true;
                let effect = match name.as_str() {
                    "static" => kbd::effects::Static::create(params),
                    "static_gradient" => kbd::effects::StaticGradient::create(params),
                    "wave_gradient" => kbd::effects::WaveGradient::create(params),
                    "breathing_single" => kbd::effects::BreathSingle::create(params),
                    _ => None,
                };

                if let Some(laptop) = d.get_device() {
                    if let Some(e) = effect {
                        k.pop_effect(laptop); // Remove old layer
                        k.push_effect(e, [true; 90]);
                    } else {
                        res = false
                    }
                } else {
                    res = false;
                }
            }
            Some(comms::DaemonResponse::SetEffect { result: res })
        }

        comms::DaemonCommand::SetStandardEffect { name, params } => {
            // TODO save standart effect may be struct ?
            let res;
            if let Some(laptop) = d.get_device() {
                {
                    let mut k = effect_manager();
                    k.pop_effect(laptop); // Remove old layer
                    let _res = match name.as_str() {
                        "off" => d.set_standard_effect(device::RazerLaptop::OFF, params),
                        "wave" => d.set_standard_effect(device::RazerLaptop::WAVE, params),
                        "reactive" => d.set_standard_effect(device::RazerLaptop::REACTIVE, params),
                        "breathing" => {
                            d.set_standard_effect(device::RazerLaptop::BREATHING, params)
                        }
                        "spectrum" => d.set_standard_effect(device::RazerLaptop::SPECTRUM, params),
                        "static" => d.set_standard_effect(device::RazerLaptop::STATIC, params),
                        "starlight" => {
                            d.set_standard_effect(device::RazerLaptop::STARLIGHT, params)
                        }
                        _ => false,
                    };
                    res = _res;
                }
            } else {
                res = false;
            }
            Some(comms::DaemonResponse::SetStandardEffect { result: res })
        }
        comms::DaemonCommand::SetBatteryHealthOptimizer { is_on, threshold } => {
            Some(comms::DaemonResponse::SetBatteryHealthOptimizer {
                result: d.set_bho_handler(is_on, threshold),
            })
        }
        comms::DaemonCommand::GetBatteryHealthOptimizer() => {
            d.get_bho_handler()
                .map(|result| comms::DaemonResponse::GetBatteryHealthOptimizer {
                    is_on: (result.0),
                    threshold: (result.1),
                })
        }
        comms::DaemonCommand::GetDeviceName => {
            let name = match &d.device {
                Some(device) => device.get_name(),
                None => "Unknown Device".into(),
            };
            Some(comms::DaemonResponse::GetDeviceName { name })
        }

        comms::DaemonCommand::SetEnableLightControl { enable } => {
            Some(comms::DaemonResponse::SetEnableLightControl {
                result: d.set_light_control(enable),
            })
        }
        comms::DaemonCommand::GetEnableLightControl => {
            Some(comms::DaemonResponse::GetEnableLightControl {
                enabled: d.get_light_control(),
            })
        }
        comms::DaemonCommand::GetCoolingPadState => {
            let (present, fan_rpm, effect, effect_params) = d.get_cooling_pad_state();
            Some(comms::DaemonResponse::GetCoolingPadState {
                present,
                fan_rpm,
                effect,
                effect_params,
            })
        }

        comms::DaemonCommand::SetCoolingPadFanSpeed { rpm } => {
            Some(comms::DaemonResponse::SetCoolingPadFanSpeed {
                result: d.set_cooling_pad_fan_rpm(rpm),
            })
        }
        comms::DaemonCommand::SetCoolingPadCurve {
            enabled,
            sensor,
            curve,
        } => Some(comms::DaemonResponse::SetCoolingPadCurve {
            result: d.set_cooling_pad_curve(enabled, sensor, curve),
        }),
        comms::DaemonCommand::SetCoolingPadEffect { name, params } => {
            Some(comms::DaemonResponse::SetCoolingPadEffect {
                result: d.set_cooling_pad_effect(name, params),
            })
        }
        // Handled by handle_data, since it keeps the connection.
        comms::DaemonCommand::Subscribe => None,
        comms::DaemonCommand::GetBatteryStatus => Some(comms::DaemonResponse::GetBatteryStatus {
            status: d.battery_status(),
        }),
    }
}
