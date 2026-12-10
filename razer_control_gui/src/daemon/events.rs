//! Clients subscribed to changes, such as the settings app.

use std::os::unix::net::UnixStream;
use std::sync::Mutex;

use service::comms::{self, DaemonEvent};

static SUBSCRIBERS: Mutex<Vec<UnixStream>> = Mutex::new(Vec::new());

pub fn add(stream: UnixStream) {
    // Writes must never block the daemon: a client that stops reading is dropped instead.
    if stream.set_nonblocking(true).is_ok() {
        lock().push(stream);
    }
}

/// Tells every subscriber about `event`, dropping the ones that went away.
pub fn notify(event: DaemonEvent) {
    lock().retain_mut(|stream| comms::write_message(stream, &event).is_ok());
}

fn lock() -> std::sync::MutexGuard<'static, Vec<UnixStream>> {
    SUBSCRIBERS.lock().unwrap_or_else(|e| e.into_inner())
}
