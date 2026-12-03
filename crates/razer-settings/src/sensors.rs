//! Temperature sensors for the smart fan curve.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::profiles::Sensor;

fn hwmon_temp(names: &[&str]) -> Option<f64> {
    for entry in fs::read_dir("/sys/class/hwmon").ok()?.flatten() {
        let path = entry.path();
        let name = fs::read_to_string(path.join("name")).unwrap_or_default();
        if names.contains(&name.trim()) {
            if let Some(temp) = read_millidegrees(&path.join("temp1_input")) {
                return Some(temp);
            }
        }
    }
    None
}

fn read_millidegrees(path: &Path) -> Option<f64> {
    fs::read_to_string(path)
        .ok()?
        .trim()
        .parse::<f64>()
        .ok()
        .map(|v| v / 1000.0)
}

fn nvidia_temp() -> Option<f64> {
    let out = Command::new("nvidia-smi")
        .args(["--query-gpu=temperature.gpu", "--format=csv,noheader"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()?
        .trim()
        .parse()
        .ok()
}

/// Whether the laptop is plugged in, from the power supply class.
pub fn ac_online() -> Option<bool> {
    for entry in fs::read_dir("/sys/class/power_supply").ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let mains =
            fs::read_to_string(entry.path().join("type")).is_ok_and(|t| t.trim() == "Mains");
        if mains || name.starts_with("AC") || name.starts_with("ADP") {
            if let Ok(text) = fs::read_to_string(entry.path().join("online")) {
                return Some(text.trim() == "1");
            }
        }
    }
    None
}

/// The temperature of a sensor in °C, if it can be read.
pub fn read(sensor: Sensor) -> Option<f64> {
    match sensor {
        Sensor::Cpu => hwmon_temp(&["coretemp", "k10temp", "zenpower", "cpu_thermal"]),
        Sensor::Gpu => hwmon_temp(&["amdgpu", "nouveau"]).or_else(nvidia_temp),
    }
}
