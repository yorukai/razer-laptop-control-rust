//! System checks for the Status page: services and setup that BladeControl depends on.
//!
//! The checks run `systemctl`, so they run on a worker thread and are refreshed every 30 seconds
//! or on request.

use std::cell::RefCell;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::daemon::{self, Connection};

const RECHECK_EVERY: Duration = Duration::from_secs(30);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(3);
const UDEV_DIRS: [&str; 2] = ["/etc/udev/rules.d", "/usr/lib/udev/rules.d"];
const RAZER_VENDOR_ID: &str = "1532";
/// Other tools that change CPU power settings next to the power modes.
const POWER_MANAGERS: [(&str, &str); 5] = [
    ("tlp", "TLP"),
    ("auto-cpufreq", "auto-cpufreq"),
    ("power-profiles-daemon", "power-profiles-daemon"),
    ("tuned", "TuneD"),
    ("system76-power", "system76-power"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Ok,
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub name: &'static str,
    pub level: Level,
    pub detail: String,
    /// A command that fixes the problem.
    pub fix: Option<String>,
}

impl Check {
    fn new(name: &'static str, level: Level, detail: impl Into<String>) -> Check {
        Check {
            name,
            level,
            detail: detail.into(),
            fix: None,
        }
    }

    fn fix(mut self, command: impl Into<String>) -> Check {
        self.fix = Some(command.into());
        self
    }
}

/// The most severe level of the checks, used for the warning badges.
pub fn worst(checks: &[Check]) -> Level {
    checks.iter().map(|c| c.level).max().unwrap_or(Level::Ok)
}

struct Worker {
    requests: Sender<()>,
    results: Receiver<Vec<Check>>,
}

thread_local! {
    static WORKER: RefCell<Option<Worker>> = const { RefCell::new(None) };
}

/// Starts the worker thread that runs the checks; it runs them right away.
pub fn start() {
    let (request_tx, request_rx) = mpsc::channel::<()>();
    let (result_tx, result_rx) = mpsc::channel();
    thread::spawn(move || loop {
        if result_tx.send(collect()).is_err() {
            return;
        }
        match request_rx.recv_timeout(RECHECK_EVERY) {
            Ok(()) | Err(RecvTimeoutError::Timeout) => {
                // Answer a burst of requests with a single run.
                while request_rx.try_recv().is_ok() {}
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    });
    WORKER.with(|w| {
        *w.borrow_mut() = Some(Worker {
            requests: request_tx,
            results: result_rx,
        })
    });
}

/// Asks the worker to run the checks again soon.
pub fn refresh() {
    WORKER.with(|w| {
        if let Some(worker) = w.borrow().as_ref() {
            let _ = worker.requests.send(());
        }
    });
}

/// The newest results, if the worker finished a run since the last call.
pub fn take_results() -> Option<Vec<Check>> {
    WORKER.with(|w| w.borrow().as_ref()?.results.try_iter().last())
}

/// Runs every check.
pub fn collect() -> Vec<Check> {
    let nvidia = Path::new("/proc/driver/nvidia/version").exists();
    let mut checks = vec![daemon_check(), udev_check(), upower_check()];
    if nvidia {
        checks.push(dynamic_boost_check());
        checks.push(nvidia_sleep_check());
    }
    checks.push(openrazer_check());
    checks.push(power_manager_check());
    checks
}

fn daemon_check() -> Check {
    const NAME: &str = "BladeControl daemon";
    let enabled = systemctl(true, "is-enabled", "razercontrol").as_deref() == Some("enabled");
    match daemon::connection() {
        Connection::NotRunning => Check::new(
            NAME,
            Level::Error,
            "The daemon is not running, so no settings are applied.",
        )
        .fix("systemctl --user enable --now razercontrol"),
        Connection::Incompatible => Check::new(
            NAME,
            Level::Error,
            "The running daemon is from another BladeControl version, so no settings are \
             applied. Update the daemon and the app together, then restart the daemon.",
        )
        .fix("systemctl --user restart razercontrol"),
        Connection::Running(name) if name == "Unknown Device" => Check::new(
            NAME,
            Level::Error,
            "The daemon is running but found no supported laptop. Check that the udev rule is \
             installed and the laptop model is supported.",
        ),
        Connection::Running(name) if !enabled => Check::new(
            NAME,
            Level::Warning,
            format!("Running for the {name}, but it does not start when you log in."),
        )
        .fix("systemctl --user enable razercontrol"),
        Connection::Running(name) => {
            Check::new(NAME, Level::Ok, format!("Running for the {name}."))
        }
    }
}

fn udev_check() -> Check {
    const NAME: &str = "Device permissions (udev rule)";
    let installed = UDEV_DIRS
        .iter()
        .filter_map(|dir| fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .any(|entry| {
            fs::read_to_string(entry.path())
                .is_ok_and(|rules| rules.contains("hidraw") && rules.contains(RAZER_VENDOR_ID))
        });
    if installed {
        Check::new(NAME, Level::Ok, "Installed.")
    } else {
        Check::new(
            NAME,
            Level::Error,
            "No udev rule gives access to Razer devices, so the daemon cannot control the \
             laptop or the cooling pad. Install the rule, then reboot or replug the device.",
        )
        .fix(
            "sudo install -Dm644 99-hidraw-permissions.rules /etc/udev/rules.d/ && sudo udevadm \
             control --reload-rules",
        )
    }
}

fn upower_check() -> Check {
    const NAME: &str = "UPower";
    match unit_state(false, "upower") {
        UnitState::Active => Check::new(NAME, Level::Ok, "Running."),
        // UPower is started by D-Bus as soon as the daemon asks for it.
        UnitState::Inactive => Check::new(NAME, Level::Ok, "Installed, starts when needed."),
        UnitState::Missing => Check::new(
            NAME,
            Level::Warning,
            "Not installed. Switching between the plugged-in and battery settings may be delayed \
             or missed. Install the upower package.",
        ),
    }
}

fn dynamic_boost_check() -> Check {
    const NAME: &str = "NVIDIA Dynamic Boost (nvidia-powerd)";
    match unit_state(false, "nvidia-powerd") {
        UnitState::Active => Check::new(
            NAME,
            Level::Ok,
            "Running. The GPU gets the power limit of each power mode.",
        ),
        UnitState::Missing => Check::new(
            NAME,
            Level::Warning,
            "Not installed. The GPU stays at its default power limit in every mode, so Turbo \
             and HyperBoost cannot raise it. It is part of the NVIDIA driver utilities.",
        ),
        UnitState::Inactive => Check::new(
            NAME,
            Level::Warning,
            "Not running. The GPU stays at its default power limit in every mode, so Turbo and \
             HyperBoost cannot raise it.",
        )
        .fix("sudo systemctl enable --now nvidia-powerd"),
    }
}

fn nvidia_sleep_check() -> Check {
    const NAME: &str = "NVIDIA sleep services";
    const UNITS: [&str; 3] = ["nvidia-suspend", "nvidia-hibernate", "nvidia-resume"];
    let params = fs::read_to_string("/proc/driver/nvidia/params").unwrap_or_default();
    if !params
        .lines()
        .any(|line| line.trim() == "PreserveVideoMemoryAllocations: 1")
    {
        return Check::new(
            NAME,
            Level::Ok,
            "Not needed: the driver does not preserve video memory across sleep.",
        );
    }
    let disabled: Vec<&str> = UNITS
        .into_iter()
        .filter(|unit| systemctl(false, "is-enabled", unit).as_deref() != Some("enabled"))
        .collect();
    if disabled.is_empty() {
        return Check::new(NAME, Level::Ok, "Enabled.");
    }
    Check::new(
        NAME,
        Level::Warning,
        "The driver keeps video memory across sleep, which needs these services. Without them, \
         waking from sleep or hibernation can fail or corrupt the screen.",
    )
    .fix(format!(
        "sudo systemctl enable {}",
        disabled
            .iter()
            .map(|unit| format!("{unit}.service"))
            .collect::<Vec<_>>()
            .join(" ")
    ))
}

fn openrazer_check() -> Check {
    let service = unit_state(true, "openrazer-daemon") == UnitState::Active;
    let driver = Path::new("/sys/module/razerkbd").exists();
    if !service && !driver {
        return Check::new("Conflicting Razer software", Level::Ok, "None found.");
    }
    let check = Check::new(
        "OpenRazer",
        Level::Warning,
        "OpenRazer controls the same devices, so the two can override each other's lighting and \
         settings.",
    );
    if service {
        check.fix("systemctl --user disable --now openrazer-daemon")
    } else {
        check.fix("sudo modprobe -r razerkbd")
    }
}

fn power_manager_check() -> Check {
    const NAME: &str = "Other power managers";
    let running: Vec<&str> = POWER_MANAGERS
        .iter()
        .filter(|(unit, _)| unit_state(false, unit) == UnitState::Active)
        .map(|(_, label)| *label)
        .collect();
    if running.is_empty() {
        return Check::new(NAME, Level::Ok, "None running.");
    }
    Check::new(
        NAME,
        Level::Info,
        format!(
            "{} also changes CPU power settings. If the CPU stays slower than the power mode \
             should allow, check its configuration.",
            running.join(", ")
        ),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UnitState {
    Active,
    Inactive,
    Missing,
}

fn unit_state(user: bool, unit: &str) -> UnitState {
    if systemctl(user, "is-active", unit).as_deref() == Some("active") {
        return UnitState::Active;
    }
    // Older systemd prints nothing for units that do not exist, newer prints "not-found".
    match systemctl(user, "is-enabled", unit) {
        Some(state) if !state.is_empty() && state != "not-found" => UnitState::Inactive,
        _ => UnitState::Missing,
    }
}

/// The first line `systemctl` prints, or None if it could not run in time.
fn systemctl(user: bool, verb: &str, unit: &str) -> Option<String> {
    let mut command = Command::new("systemctl");
    if user {
        command.arg("--user");
    }
    let mut child = command
        .args([verb, unit])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < COMMAND_TIMEOUT => {
                thread::sleep(Duration::from_millis(20))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    Some(out.lines().next().unwrap_or_default().trim().to_string())
}
