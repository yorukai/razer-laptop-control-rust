//! Reads the temperature of Nvidia GPUs, which have no hwmon sensor with the proprietary driver.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// `nvidia-smi` can hang while the GPU wakes up or the driver is stuck.
const TIMEOUT: Duration = Duration::from_secs(3);

/// The GPU temperature in °C, or None if `nvidia-smi` is missing, fails or takes too long.
pub fn gpu_temp() -> Option<f64> {
    let mut child = Command::new("nvidia-smi")
        .args(["--query-gpu=temperature.gpu", "--format=csv,noheader"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(None) if start.elapsed() < TIMEOUT => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    out.lines().next()?.trim().parse().ok()
}
