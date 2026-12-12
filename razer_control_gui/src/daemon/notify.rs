//! Desktop notifications for the FN shortcuts, sent over the session D-Bus.

use dbus::arg::PropMap;
use dbus::blocking::Connection;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

const APP_NAME: &str = "BladeControl";
const ICON: &str = "bladecontrol";
const TIMEOUT_MS: i32 = 2500;

static ENABLED: AtomicBool = AtomicBool::new(true);
static SENDER: OnceLock<Mutex<Sender<(String, String)>>> = OnceLock::new();

pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

/// Shows a notification unless they are turned off. Never blocks the caller: a worker thread
/// talks to the notification server, so a missing or slow one does not delay the shortcuts.
pub fn shortcut(summary: impl Into<String>, body: impl Into<String>) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let sender = SENDER.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<(String, String)>();
        thread::spawn(move || {
            let mut connection: Option<Connection> = None;
            // Each shortcut replaces the previous notification instead of stacking them.
            let mut last_id = 0u32;
            for (summary, body) in receiver {
                if connection.is_none() {
                    connection = Connection::new_session()
                        .map_err(|error| log::warn!("No session D-Bus for notifications: {error}"))
                        .ok();
                }
                let Some(conn) = &connection else { continue };
                match send(conn, last_id, &summary, &body) {
                    Ok(id) => last_id = id,
                    Err(error) => {
                        log::warn!("Could not show a notification: {error}");
                        connection = None;
                    }
                }
            }
        });
        Mutex::new(sender)
    });
    if let Ok(sender) = sender.lock() {
        let _ = sender.send((summary.into(), body.into()));
    }
}

fn send(
    connection: &Connection,
    replaces_id: u32,
    summary: &str,
    body: &str,
) -> Result<u32, dbus::Error> {
    let proxy = connection.with_proxy(
        "org.freedesktop.Notifications",
        "/org/freedesktop/Notifications",
        Duration::from_secs(2),
    );
    let actions: Vec<&str> = Vec::new();
    let hints = PropMap::new();
    let (id,): (u32,) = proxy.method_call(
        "org.freedesktop.Notifications",
        "Notify",
        (
            APP_NAME,
            replaces_id,
            ICON,
            summary,
            body,
            actions,
            hints,
            TIMEOUT_MS,
        ),
    )?;
    Ok(id)
}
