//! Temperature sensors for the cooling pad smart fan curve.

use std::fs;

const CURVE_TEMPS: [f64; 7] = [40.0, 50.0, 60.0, 70.0, 80.0, 90.0, 100.0];

fn hwmon_temp(names: &[&str]) -> Option<f64> {
    for entry in fs::read_dir("/sys/class/hwmon").ok()?.flatten() {
        let path = entry.path();
        let name = fs::read_to_string(path.join("name")).unwrap_or_default();
        if names.contains(&name.trim()) {
            let raw = fs::read_to_string(path.join("temp1_input")).ok()?;
            if let Ok(millidegrees) = raw.trim().parse::<f64>() {
                return Some(millidegrees / 1000.0);
            }
        }
    }
    None
}

/// The temperature in °C of the CPU (0) or the GPU (anything else).
pub fn read(sensor: u8) -> Option<f64> {
    match sensor {
        0 => hwmon_temp(&["coretemp", "k10temp", "zenpower", "cpu_thermal"]),
        _ => hwmon_temp(&["amdgpu", "nouveau"]).or_else(razer_laptop::nvidia::gpu_temp),
    }
}

/// The fan speed of a curve at a temperature, interpolated between its points.
pub fn curve_rpm_at(curve: &[u16; 7], temp: f64) -> i32 {
    if temp <= CURVE_TEMPS[0] {
        return i32::from(curve[0]);
    }
    for i in 1..CURVE_TEMPS.len() {
        if temp <= CURVE_TEMPS[i] {
            let (t0, t1) = (CURVE_TEMPS[i - 1], CURVE_TEMPS[i]);
            let (r0, r1) = (f64::from(curve[i - 1]), f64::from(curve[i]));
            return (r0 + (r1 - r0) * (temp - t0) / (t1 - t0)).round() as i32;
        }
    }
    i32::from(curve[6])
}
