//! Desktop feedback for the FN shortcuts.

use dbus::arg::PropMap;
use dbus::blocking::Connection;
use service::comms::ShortcutNotifications;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

const APP_NAME: &str = "BladeControl";
const ICON: &str = "bladecontrol";
const TIMEOUT_MS: i32 = 2500;

type Notification = (ShortcutNotifications, String);
static BACKEND: Mutex<ShortcutNotifications> = Mutex::new(ShortcutNotifications::System);
static SENDER: OnceLock<SyncSender<Notification>> = OnceLock::new();

pub fn set_backend(backend: ShortcutNotifications) {
    *BACKEND.lock().unwrap() = backend;
}

/// Shows a notification unless they are turned off. Never blocks the caller: a worker thread
/// talks to the notification server, so a missing or slow one does not delay the shortcuts.
pub fn shortcut(message: impl Into<String>) {
    let backend = *BACKEND.lock().unwrap();
    if backend == ShortcutNotifications::Off {
        return;
    }
    let sender = SENDER.get_or_init(|| {
        let (sender, receiver) = mpsc::sync_channel::<Notification>(8);
        thread::spawn(move || {
            let mut connection: Option<Connection> = None;
            // Each shortcut replaces the previous notification instead of stacking them.
            let mut last_id = 0u32;
            for (backend, message) in receiver {
                if backend != *BACKEND.lock().unwrap() {
                    continue;
                }
                match backend {
                    ShortcutNotifications::Off => continue,
                    ShortcutNotifications::SwayOsd => {
                        send_swayosd(&message);
                        continue;
                    }
                    ShortcutNotifications::System => {}
                }
                if connection.is_none() {
                    connection = Connection::new_session()
                        .map_err(|error| log::warn!("No session D-Bus for notifications: {error}"))
                        .ok();
                }
                let Some(conn) = &connection else { continue };
                match send_system(conn, last_id, &message) {
                    Ok(id) => last_id = id,
                    Err(error) => {
                        log::warn!("Could not show a notification: {error}");
                        connection = None;
                        last_id = 0;
                    }
                }
            }
        });
        sender
    });
    let _ = sender.try_send((backend, message.into()));
}

fn send_swayosd(message: &str) {
    match Command::new("swayosd-client")
        .arg(format!("--custom-message={message}"))
        .arg(format!("--custom-icon={ICON}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
    {
        Ok(status) if status.success() => {}
        Ok(status) => log::warn!("swayosd-client exited with {status}"),
        Err(error) => log::warn!("Could not run swayosd-client: {error}"),
    }
}

fn send_system(
    connection: &Connection,
    replaces_id: u32,
    summary: &str,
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
            "",
            actions,
            hints,
            TIMEOUT_MS,
        ),
    )?;
    Ok(id)
}
