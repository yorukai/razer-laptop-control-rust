//! Settings of the app itself, as opposed to the settings of a profile.

use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

const SETTINGS_FILE: &str = ".local/share/razercontrol/settings.json";
const AUTOSTART_FILE: &str = ".config/autostart/razer-settings.desktop";
pub const CUSTOM_COLOR_SLOTS: usize = 14;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Offer HyperBoost even when no cooling pad is connected.
    pub always_show_hyperboost: bool,
    pub fahrenheit: bool,
    /// Show fan speeds as a percentage of the pad range instead of rpm.
    pub fan_percent: bool,
    /// Enable system-wide FN shortcuts handled by the daemon.
    pub global_shortcuts: bool,
    /// Show a desktop notification when an FN shortcut is used.
    pub shortcut_notifications: bool,
    /// The primary color of the UI.
    pub accent: [u8; 3],
    pub custom_colors: Vec<[u8; 3]>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            always_show_hyperboost: false,
            fahrenheit: false,
            fan_percent: false,
            global_shortcuts: false,
            shortcut_notifications: true,
            accent: crate::ui::theme::DEFAULT_ACCENT,
            custom_colors: Vec::new(),
        }
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

impl AppSettings {
    pub fn load() -> AppSettings {
        fs::read_to_string(home().join(SETTINGS_FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> io::Result<()> {
        let path = home().join(SETTINGS_FILE);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(
            path,
            serde_json::to_string_pretty(self).map_err(io::Error::other)?,
        )
    }
}

pub fn autostart_enabled() -> bool {
    home().join(AUTOSTART_FILE).exists()
}

/// Rewrites an autostart entry made by an older version so it starts in the tray.
pub fn ensure_autostart_minimized() {
    let outdated = fs::read_to_string(home().join(AUTOSTART_FILE))
        .is_ok_and(|text| !text.contains("--minimized"));
    if outdated {
        let _ = set_autostart(true);
    }
}

pub fn set_autostart(enabled: bool) -> io::Result<()> {
    let path = home().join(AUTOSTART_FILE);
    if !enabled {
        return match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "razer-settings".into());
    fs::write(path, format!("[Desktop Entry]\nType=Application\nName=BladeControl\nExec={exe} --minimized\nTerminal=false\n"))
}
