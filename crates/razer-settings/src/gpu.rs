//! GPU mode switching through an installed tool: supergfxctl or EnvyControl.
//! The Blade's firmware MUX has no documented Linux interface, so these tools
//! are the only way to change the mode; they apply it on the next boot.

use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuMode {
    /// NVIDIA Optimus: the integrated GPU drives the display, the NVIDIA GPU renders on demand.
    Optimus,
    /// The NVIDIA GPU drives the display.
    Dedicated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Supergfxctl,
    EnvyControl,
}

impl Backend {
    pub fn detect() -> Option<Backend> {
        if on_path("supergfxctl") {
            Some(Backend::Supergfxctl)
        } else if on_path("envycontrol") {
            Some(Backend::EnvyControl)
        } else {
            None
        }
    }

    pub fn current(self) -> Option<GpuMode> {
        let output = match self {
            Backend::Supergfxctl => Command::new("supergfxctl").arg("-g").output(),
            Backend::EnvyControl => Command::new("envycontrol").arg("--query").output(),
        }
        .ok()?;
        let text = String::from_utf8_lossy(&output.stdout).to_lowercase();
        if text.contains("hybrid") {
            Some(GpuMode::Optimus)
        } else if text.contains("dedicated") || text.contains("nvidia") {
            Some(GpuMode::Dedicated)
        } else {
            None
        }
    }

    pub fn set(self, mode: GpuMode) -> Result<(), String> {
        let output = match (self, mode) {
            (Backend::Supergfxctl, GpuMode::Optimus) => {
                Command::new("supergfxctl").args(["-m", "Hybrid"]).output()
            }
            (Backend::Supergfxctl, GpuMode::Dedicated) => Command::new("supergfxctl")
                .args(["-m", "Dedicated"])
                .output(),
            (Backend::EnvyControl, GpuMode::Optimus) => Command::new("pkexec")
                .args(["envycontrol", "-s", "hybrid"])
                .output(),
            (Backend::EnvyControl, GpuMode::Dedicated) => Command::new("pkexec")
                .args(["envycontrol", "-s", "nvidia"])
                .output(),
        }
        .map_err(|error| error.to_string())?;
        if output.status.success() {
            Ok(())
        } else {
            let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(if message.is_empty() {
                "The GPU mode could not be changed.".into()
            } else {
                message
            })
        }
    }
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}
