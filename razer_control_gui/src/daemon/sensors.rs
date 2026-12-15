//! Temperature sensors for the cooling pad smart fan curve.

use std::fs;
use std::time::{Duration, Instant};

/// How often the smart fan curve decides on and writes a pad fan speed (start to start). A tick
/// that overruns it is not caught up; smoothing and ramping use the real elapsed time instead.
pub const DECISION_INTERVAL: Duration = Duration::from_secs(2);
/// How often temperatures that are cheap to read (hwmon) feed the smoothing. The CPU package
/// temperature jumps by 30 °C within a second, so reading it only at every decision would let
/// the average follow whichever peak or dip a reading happened to catch.
pub const FAST_SAMPLE_INTERVAL: Duration = Duration::from_millis(500);
/// Time constant of the temperature smoothing. A short boost spike barely moves the smoothed
/// value, while a sustained load reaches 63% of its temperature after this long.
const TEMP_TIME_CONSTANT_SECS: f64 = 20.0;
/// After a gap this long (suspend, unreadable sensor) the old average no longer means anything.
const SMOOTHING_RESET_AFTER: Duration = Duration::from_secs(30);
/// How fast the pad fan may speed up and slow down, in RPM per second. Speeding up is quicker so
/// heat is handled, slowing down is gentle so the fan does not audibly pump.
const FAN_ACCEL_RPM_PER_SEC: f64 = 100.0;
const FAN_DECEL_RPM_PER_SEC: f64 = 25.0;
/// How far the curve speed must be above or below the fan before a ramp starts. Once started,
/// the ramp runs all the way to the curve speed. The larger gap downward keeps the fan from
/// going down and straight back up.
const RAMP_START_UP_RPM: i32 = 100;
const RAMP_START_DOWN_RPM: i32 = 200;
/// The longest step of a ramp: one decision interval, so a late tick moves the fan no further
/// than an on-time one (at most 200 RPM up or 50 RPM down per write).
const MAX_RAMP_STEP: Duration = DECISION_INTERVAL;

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

/// Whether a sensor is cheap enough to read every `FAST_SAMPLE_INTERVAL`. GPU readings may
/// start `nvidia-smi`, so they only happen every `DECISION_INTERVAL`.
pub fn is_fast(sensor: u8) -> bool {
    sensor == 0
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

/// Exponential moving average of a sensor, weighted by the time between readings.
#[derive(Default)]
pub struct TempSmoother {
    last: Option<(u8, f64, Instant)>,
}

impl TempSmoother {
    /// Adds a reading and returns the smoothed temperature. Switching sensors or a long gap
    /// starts over from the reading.
    pub fn update(&mut self, sensor: u8, temp: f64, now: Instant) -> f64 {
        let smoothed = match self.last {
            Some((last_sensor, average, at))
                if last_sensor == sensor && now.duration_since(at) < SMOOTHING_RESET_AFTER =>
            {
                let elapsed = now.duration_since(at).as_secs_f64();
                let alpha = 1.0 - (-elapsed / TEMP_TIME_CONSTANT_SECS).exp();
                average + alpha * (temp - average)
            }
            _ => temp,
        };
        self.last = Some((sensor, smoothed, now));
        smoothed
    }
}

/// The next pad fan speed on the way to the curve speed `target`, `elapsed` after the last one.
/// `ramping` carries the hysteresis between calls.
pub fn curve_step(current: i32, target: i32, elapsed: Duration, ramping: &mut bool) -> i32 {
    let gap = target - current;
    if !*ramping {
        *ramping = gap >= RAMP_START_UP_RPM || -gap >= RAMP_START_DOWN_RPM;
    }
    if !*ramping {
        return current;
    }
    let secs = elapsed.min(MAX_RAMP_STEP).as_secs_f64();
    let (current, target) = (f64::from(current), f64::from(target));
    let next = if target > current {
        (current + FAN_ACCEL_RPM_PER_SEC * secs).min(target)
    } else {
        (current - FAN_DECEL_RPM_PER_SEC * secs).max(target)
    };
    let next = next.round() as i32;
    if next == target as i32 {
        *ramping = false;
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoothing_damps_a_short_spike() {
        let start = Instant::now();
        let mut smoother = TempSmoother::default();
        assert_eq!(smoother.update(0, 50.0, start), 50.0);
        let spike = smoother.update(0, 95.0, start + DECISION_INTERVAL);
        assert!(spike < 60.0, "{}", spike);
        // A different sensor starts over.
        assert_eq!(
            smoother.update(1, 70.0, start + DECISION_INTERVAL * 2),
            70.0
        );
    }

    #[test]
    fn ramp_is_asymmetric_with_hysteresis() {
        let step = Duration::from_secs(2);
        let mut ramping = false;
        // Small gaps do not start a ramp, and downward needs a larger one.
        assert_eq!(curve_step(1000, 1090, step, &mut ramping), 1000);
        assert_eq!(curve_step(1000, 850, step, &mut ramping), 1000);
        assert!(!ramping);
        assert_eq!(curve_step(1000, 3000, step, &mut ramping), 1200);
        // A late tick moves no further than an on-time one.
        assert_eq!(
            curve_step(1200, 3000, Duration::from_secs(60), &mut ramping),
            1400
        );
        assert_eq!(
            curve_step(3000, 1000, Duration::from_secs(60), &mut false),
            2950
        );
        // A started ramp finishes even once the gap is small.
        assert_eq!(curve_step(2950, 3000, step, &mut ramping), 3000);
        assert!(!ramping);
        assert_eq!(curve_step(3000, 1000, step, &mut ramping), 2950);
    }
}
