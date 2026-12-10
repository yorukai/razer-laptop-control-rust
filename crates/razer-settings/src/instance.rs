//! Single instance: a second launch asks the running instance to show its window and exits.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

/// A request that arrived before the window was ready to handle it.
static SHOW_REQUESTED: AtomicBool = AtomicBool::new(false);
static ON_SHOW: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    dir.join("bladecontrol.sock")
}

/// Returns false if another instance is already running (it was asked to show its window, unless
/// `quiet`); otherwise starts listening for such requests and returns true.
pub fn claim(quiet: bool) -> bool {
    let path = socket_path();
    if let Ok(mut stream) = UnixStream::connect(&path) {
        if !quiet {
            let _ = stream.write_all(b"show");
        }
        return false;
    }
    // Nobody is listening, so any file left over is stale.
    let _ = std::fs::remove_file(&path);
    if let Ok(listener) = UnixListener::bind(&path) {
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                // A quiet launch (autostart with --minimized) connects without asking to show.
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let mut request = Vec::new();
                let _ = (&mut stream).take(16).read_to_end(&mut request);
                if request == b"show" {
                    match ON_SHOW.get() {
                        Some(on_show) => on_show(),
                        None => SHOW_REQUESTED.store(true, Ordering::SeqCst),
                    }
                }
            }
        });
    }
    true
}

/// Calls `on_show`, from the listener thread, for each request from a second launch.
pub fn on_show_request(on_show: impl Fn() + Send + Sync + 'static) {
    if ON_SHOW.set(Box::new(on_show)).is_ok() && SHOW_REQUESTED.swap(false, Ordering::SeqCst) {
        if let Some(on_show) = ON_SHOW.get() {
            on_show();
        }
    }
}
