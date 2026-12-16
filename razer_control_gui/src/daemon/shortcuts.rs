use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::mem::{size_of, zeroed};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, LazyLock, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use service::comms::CustomizeSettings;

use crate::kbd::keys;
use crate::notify;

const RAZER_VENDOR: u16 = 0x1532;
const BLADE_16_2024_PRODUCT: u16 = 0x02b7;
const FN_REPORT_ID: u8 = 0x04;
const FN_DOWN_VALUE: u8 = 0x0b;
const KEY_RESERVED: u16 = 0;
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const SYN_REPORT: u16 = 0;
const BUS_USB: u16 = 0x03;
const KEY_MAX: u16 = 0x2ff;
const INPUT_EVENT_BYTES: usize = size_of::<InputEvent>();
const PENDING_SHORTCUT_TIMEOUT: Duration = Duration::from_millis(60);

static CUSTOMIZE: LazyLock<Mutex<CustomizeSettings>> =
    LazyLock::new(|| Mutex::new(CustomizeSettings::default()));

/// The settings the input worker follows; it picks up changes within 10 ms.
pub fn customize() -> CustomizeSettings {
    *CUSTOMIZE.lock().unwrap_or_else(|error| error.into_inner())
}

pub fn set_customize(settings: CustomizeSettings) {
    *CUSTOMIZE.lock().unwrap_or_else(|error| error.into_inner()) = settings;
}

const KEY_LEFTALT: u16 = 56;
const KEY_RIGHTALT: u16 = 100;
const KEY_LEFTMETA: u16 = 125;
const KEY_RIGHTMETA: u16 = 126;
const KEY_TAB: u16 = 15;
const KEY_F4: u16 = 62;

#[derive(Clone, Copy, Debug)]
pub enum Shortcut {
    Performance,
    Touchpad,
    FullCharge,
    PadFan,
    Reserved,
    KeyboardBrightnessDown,
    KeyboardBrightnessUp,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    time: libc::timeval,
    event_type: u16,
    code: u16,
    value: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [libc::c_char; 80],
    ff_effects_max: u32,
}

pub struct Task {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Task {
    pub fn start(on_shortcut: fn(Shortcut)) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("bladecontrol-shortcuts".into())
            .spawn(move || {
                let mut ready = false;
                while !thread_stop.load(Ordering::Relaxed) {
                    match Worker::new(Arc::clone(&thread_stop), on_shortcut) {
                        Ok(mut worker) => {
                            if !ready {
                                let _ = ready_tx.send(Ok(()));
                                ready = true;
                            }
                            worker.run();
                        }
                        Err(error) if !ready => {
                            let _ = ready_tx.send(Err(error.to_string()));
                            return;
                        }
                        Err(error) => {
                            log::warn!("Could not reconnect shortcut input devices: {error}");
                        }
                    }
                    if !thread_stop.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_secs(2));
                    }
                }
            })
            .map_err(|error| format!("Could not start shortcut thread: {error}"))?;

        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(())) => Ok(Self {
                stop,
                thread: Some(thread),
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(error) => {
                stop.store(true, Ordering::Relaxed);
                let _ = thread.join();
                Err(format!(
                    "Timed out while opening shortcut input devices: {error}"
                ))
            }
        }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Worker {
    stop: Arc<AtomicBool>,
    keyboard: File,
    raw: File,
    virtual_keyboard: File,
    on_shortcut: fn(Shortcut),
    /// The grabbed built-in touchpad while FN+T has disabled it.
    disabled_touchpad: Option<File>,
    touchpad_retry: Instant,
    /// Alt keys currently held, for the gaming mode key blocks.
    alts_down: HashSet<u16>,
    /// Keys whose press gaming mode swallowed, so their release is swallowed too.
    blocked_keys: HashSet<u16>,
    fn_down: bool,
    passed_keys: HashSet<u16>,
    /// Keys held with FN that are sent as another key, by original code.
    translated_keys: HashMap<u16, u16>,
    pending: Option<PendingKey>,
    deferred: Vec<InputEvent>,
}

struct PendingKey {
    code: u16,
    press: InputEvent,
    release: Option<InputEvent>,
    deadline: Instant,
    fn_seen: bool,
}

impl Worker {
    fn new(stop: Arc<AtomicBool>, on_shortcut: fn(Shortcut)) -> io::Result<Self> {
        let raw_path = find_fn_interface()?;
        let raw = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(raw_path)?;
        let virtual_keyboard = create_virtual_keyboard()?;
        let keyboard = find_keyboard()?;
        set_grab(&keyboard, true)?;

        Ok(Self {
            stop,
            keyboard,
            raw,
            virtual_keyboard,
            on_shortcut,
            disabled_touchpad: None,
            touchpad_retry: Instant::now(),
            alts_down: HashSet::new(),
            blocked_keys: HashSet::new(),
            fn_down: false,
            passed_keys: HashSet::new(),
            translated_keys: HashMap::new(),
            pending: None,
            deferred: Vec::new(),
        })
    }

    fn run(&mut self) {
        while !self.stop.load(Ordering::Relaxed) {
            let mut fds = [
                libc::pollfd {
                    fd: self.raw.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: self.keyboard.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let result = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 10) };
            if result < 0 {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    log::error!("Shortcut input polling failed: {error}");
                    break;
                }
            }
            if fds[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
                || fds[1].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
            {
                log::warn!("Shortcut input device disconnected");
                break;
            }

            if fds[0].revents & libc::POLLIN != 0 {
                if let Err(error) = self.read_fn_reports() {
                    log::error!("Reading Razer FN reports failed: {error}");
                    break;
                }
            }
            if fds[1].revents & libc::POLLIN != 0 {
                if let Err(error) = self.read_keyboard_events() {
                    log::error!("Reading keyboard events failed: {error}");
                    break;
                }
            }
            self.sync_touchpad();
            if let Err(error) = self.flush_pending() {
                log::error!("Forwarding keyboard events failed: {error}");
                break;
            }
        }

        self.fn_down = false;
        if let Some(pending) = self.pending.take() {
            let _ = self.write_key(pending.press);
            let _ = self.write_key(syn_event());
            if let Some(release) = pending.release {
                let _ = self.write_key(release);
            } else {
                let _ = self.write_key(key_event(pending.code, 0));
            }
            let _ = self.write_key(syn_event());
        }
        for event in std::mem::take(&mut self.deferred) {
            if event.event_type == EV_KEY {
                if event.value == 1 {
                    self.passed_keys.insert(event.code);
                } else if event.value == 0 {
                    self.passed_keys.remove(&event.code);
                }
            }
            let _ = self.write_key(event);
        }
        let passed_keys: Vec<_> = self.passed_keys.drain().collect();
        for code in passed_keys {
            let _ = self.write_key(key_event(code, 0));
            let _ = self.write_key(syn_event());
        }
        let _ = self.virtual_keyboard.flush();
        self.disabled_touchpad = None;
        let _ = set_grab(&self.keyboard, false);
    }

    fn read_fn_reports(&mut self) -> io::Result<()> {
        let mut report = [0u8; 128];
        loop {
            match self.raw.read(&mut report) {
                Ok(0) => break,
                Ok(length) => {
                    if report[0] == FN_REPORT_ID {
                        let down = length > 1 && report[1] == FN_DOWN_VALUE;
                        if down != self.fn_down {
                            self.fn_down = down;
                            if down {
                                if let Some(pending) = &mut self.pending {
                                    pending.fn_seen = true;
                                }
                            }
                        }
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn read_keyboard_events(&mut self) -> io::Result<()> {
        let mut bytes = [0u8; INPUT_EVENT_BYTES * 64];
        loop {
            let count = match self.keyboard.read(&mut bytes) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "keyboard closed",
                    ))
                }
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            for chunk in bytes[..count].as_chunks::<INPUT_EVENT_BYTES>().0 {
                let event =
                    unsafe { std::ptr::read_unaligned(chunk.as_ptr().cast::<InputEvent>()) };
                if event.event_type == EV_KEY && event.value == 1 {
                    keys::key_pressed(event.code);
                }
                if self.blocks_in_gaming_mode(&event) {
                    continue;
                }
                self.handle_event(event)?;
            }
        }
        Ok(())
    }

    /// Whether gaming mode swallows this key event (Windows key, Alt+Tab, Alt+F4).
    fn blocks_in_gaming_mode(&mut self, event: &InputEvent) -> bool {
        if event.event_type != EV_KEY {
            return false;
        }
        if matches!(event.code, KEY_LEFTALT | KEY_RIGHTALT) {
            if event.value == 0 {
                self.alts_down.remove(&event.code);
            } else {
                self.alts_down.insert(event.code);
            }
            return false;
        }
        if event.value == 0 && self.blocked_keys.remove(&event.code) {
            return true;
        }
        if event.value != 0 && self.blocked_keys.contains(&event.code) {
            return true;
        }
        let settings = customize();
        if !settings.gaming_mode {
            return false;
        }
        let alt = !self.alts_down.is_empty();
        let blocked = match event.code {
            KEY_LEFTMETA | KEY_RIGHTMETA => settings.block_windows_key,
            KEY_TAB => alt && settings.block_alt_tab,
            KEY_F4 => alt && settings.block_alt_f4,
            _ => false,
        };
        if blocked && event.value != 0 {
            self.blocked_keys.insert(event.code);
        }
        blocked
    }

    /// Whether the key is sent as its FN function, given whether FN is held. With the media
    /// keys as primary, the F row is reversed: FN+F1-F12 are the plain function keys.
    fn wants_translation(&self, code: u16, fn_active: bool) -> bool {
        if customize().media_keys_primary && is_function_row(code) {
            !fn_active
        } else {
            fn_active
        }
    }

    fn handle_event(&mut self, event: InputEvent) -> io::Result<()> {
        if let Some(pending) = &mut self.pending {
            if event.event_type == EV_KEY && event.code == pending.code {
                if event.value == 0 {
                    pending.release = Some(event);
                }
            } else {
                self.deferred.push(event);
            }
            return Ok(());
        }

        if event.event_type != EV_KEY {
            if event.event_type == EV_SYN && event.code == SYN_REPORT {
                self.write_key(syn_event())?;
            }
            return Ok(());
        }

        if let Some(&mapped) = self.translated_keys.get(&event.code) {
            if event.value == 0 {
                self.translated_keys.remove(&event.code);
            }
            if event.value == 2 {
                if let Some(
                    shortcut @ (Shortcut::KeyboardBrightnessDown | Shortcut::KeyboardBrightnessUp),
                ) = shortcut_for_key(event.code)
                {
                    self.run_shortcut(shortcut)?;
                }
            }
            return self.write_key(InputEvent {
                code: mapped,
                ..event
            });
        }
        if self.passed_keys.contains(&event.code) {
            if event.value == 0 {
                self.passed_keys.remove(&event.code);
            }
            self.write_key(event)?;
            return Ok(());
        }

        if is_fn_combo_key(event.code) && event.value == 1 {
            if !self.fn_down {
                self.pending = Some(PendingKey {
                    code: event.code,
                    press: event,
                    release: None,
                    deadline: Instant::now() + PENDING_SHORTCUT_TIMEOUT,
                    fn_seen: false,
                });
                return Ok(());
            }
            if self.wants_translation(event.code, true) && self.start_fn_combo(event.code)? {
                return self.write_key(InputEvent {
                    code: self.translated_keys[&event.code],
                    ..event
                });
            }
        }

        if event.value == 1 {
            self.passed_keys.insert(event.code);
        }
        self.write_key(event)
    }

    fn flush_pending(&mut self) -> io::Result<()> {
        let is_ready = self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.deadline <= Instant::now());
        if !is_ready {
            return Ok(());
        }
        if let Some(pending) = self.pending.take() {
            let mut press = pending.press;
            if self.wants_translation(pending.code, pending.fn_seen || self.fn_down)
                && self.start_fn_combo(pending.code)?
            {
                press.code = self.translated_keys[&pending.code];
                if pending.release.is_some() {
                    self.translated_keys.remove(&pending.code);
                }
            }
            // The original key is passed through unless it was translated.
            let translated =
                self.translated_keys.contains_key(&pending.code) || press.code != pending.code;
            if pending.release.is_none() && !translated {
                self.passed_keys.insert(pending.code);
            }
            self.write_key(press)?;
            self.write_key(syn_event())?;
            if let Some(mut release) = pending.release {
                self.passed_keys.remove(&pending.code);
                release.code = press.code;
                self.write_key(release)?;
                self.write_key(syn_event())?;
            }
        }
        for event in std::mem::take(&mut self.deferred) {
            self.handle_event(event)?;
        }
        Ok(())
    }

    /// Runs the FN shortcut for the key, or starts sending it as its FN media function.
    /// Returns whether the key is now translated.
    fn start_fn_combo(&mut self, code: u16) -> io::Result<bool> {
        if let Some(shortcut) = shortcut_for_key(code) {
            self.run_shortcut(shortcut)?;
        }
        if let Some(mapped) = fn_function_key(code) {
            self.translated_keys.insert(code, mapped);
            return Ok(true);
        }
        Ok(false)
    }

    fn run_shortcut(&mut self, shortcut: Shortcut) -> io::Result<()> {
        match shortcut {
            Shortcut::Touchpad => self.toggle_touchpad(),
            Shortcut::Reserved => {}
            _ => (self.on_shortcut)(shortcut),
        }
        Ok(())
    }

    /// FN+T: flips the setting; `sync_touchpad` applies it.
    fn toggle_touchpad(&mut self) {
        let mut settings = customize();
        settings.trackpad_enabled = !settings.trackpad_enabled;
        set_customize(settings);
        let message = if settings.trackpad_enabled {
            "Touchpad enabled"
        } else {
            "Touchpad disabled"
        };
        log::info!("{message}");
        notify::shortcut(message);
        (self.on_shortcut)(Shortcut::Touchpad);
    }

    /// Disables the touchpad by grabbing it exclusively, so no desktop receives its input.
    /// Closing the grabbed device enables it again.
    fn sync_touchpad(&mut self) {
        if customize().trackpad_enabled {
            self.disabled_touchpad = None;
        } else if self.disabled_touchpad.is_none() && self.touchpad_retry <= Instant::now() {
            match find_touchpad().and_then(|touchpad| {
                set_grab(&touchpad, true)?;
                Ok(touchpad)
            }) {
                Ok(touchpad) => self.disabled_touchpad = Some(touchpad),
                Err(error) => {
                    log::warn!("Could not disable the touchpad: {error}");
                    self.touchpad_retry = Instant::now() + Duration::from_secs(2);
                }
            }
        }
    }

    fn write_key(&mut self, event: InputEvent) -> io::Result<()> {
        if event.event_type == EV_KEY && event.code == KEY_RESERVED {
            return Ok(());
        }
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&event as *const InputEvent).cast::<u8>(),
                INPUT_EVENT_BYTES,
            )
        };
        self.virtual_keyboard.write_all(bytes)
    }
}

/// Reads key presses for effects that react to typing, without grabbing the keyboard. While
/// global shortcuts grab it, the shortcut worker reports the presses instead.
pub fn start_key_listener() -> JoinHandle<()> {
    thread::spawn(|| loop {
        if !keys::wanted() {
            thread::sleep(Duration::from_millis(500));
            continue;
        }
        match find_razer_keyboards() {
            Ok(keyboards) if !keyboards.is_empty() => listen_for_keys(&keyboards),
            Ok(_) => log::debug!("No Razer keyboard event device for reactive lighting"),
            Err(error) => log::debug!("Reactive lighting cannot read the keyboard: {error}"),
        }
        thread::sleep(Duration::from_secs(2));
    })
}

fn listen_for_keys(keyboards: &[File]) {
    let mut fds: Vec<_> = keyboards
        .iter()
        .map(|file| libc::pollfd {
            fd: file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    let mut bytes = [0u8; INPUT_EVENT_BYTES * 64];
    while keys::wanted() {
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 250) } < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        for (fd, mut file) in fds.iter_mut().zip(keyboards) {
            if fd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                return;
            }
            if fd.revents & libc::POLLIN == 0 {
                continue;
            }
            while let Ok(count @ 1..) = file.read(&mut bytes) {
                for chunk in bytes[..count].as_chunks::<INPUT_EVENT_BYTES>().0 {
                    let event =
                        unsafe { std::ptr::read_unaligned(chunk.as_ptr().cast::<InputEvent>()) };
                    if event.event_type == EV_KEY && event.value == 1 {
                        keys::key_pressed(event.code);
                    }
                }
            }
        }
    }
}

/// Every Razer keyboard event device, opened for reading only.
fn find_razer_keyboards() -> io::Result<Vec<File>> {
    let mut keyboards = Vec::new();
    for entry in fs::read_dir("/dev/input")?.flatten() {
        if !entry.file_name().to_string_lossy().starts_with("event") {
            continue;
        }
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(entry.path())
        else {
            continue;
        };
        let mut id = InputId::default();
        if unsafe {
            libc::ioctl(
                file.as_raw_fd(),
                ev_ior(0x02, size_of::<InputId>()),
                &mut id,
            )
        } < 0
            || id.vendor != RAZER_VENDOR
        {
            continue;
        }
        if device_name(file.as_raw_fd()).is_ok_and(|name| name.contains("Keyboard")) {
            keyboards.push(file);
        }
    }
    Ok(keyboards)
}

fn shortcut_for_key(code: u16) -> Option<Shortcut> {
    match code {
        25 => Some(Shortcut::Performance),            // KEY_P
        20 => Some(Shortcut::Touchpad),               // KEY_T
        48 => Some(Shortcut::FullCharge),             // KEY_B
        33 => Some(Shortcut::PadFan),                 // KEY_F
        19 => Some(Shortcut::Reserved),               // KEY_R
        68 => Some(Shortcut::KeyboardBrightnessDown), // F10
        87 => Some(Shortcut::KeyboardBrightnessUp),   // F11
        _ => None,
    }
}

fn is_function_row(code: u16) -> bool {
    matches!(code, 59..=68 | 87 | 88)
}

fn is_fn_combo_key(code: u16) -> bool {
    shortcut_for_key(code).is_some() || fn_function_key(code).is_some()
}

/// The Razer Blade FN functions on the F row, Delete and the arrow keys.
fn fn_function_key(code: u16) -> Option<u16> {
    match code {
        59 => Some(113), // F1: KEY_MUTE
        60 => Some(114), // F2: KEY_VOLUMEDOWN
        61 => Some(115), // F3: KEY_VOLUMEUP
        62 => Some(227), // F4: KEY_SWITCHVIDEOMODE
        63 => Some(165), // F5: KEY_PREVIOUSSONG
        64 => Some(164), // F6: KEY_PLAYPAUSE
        65 => Some(163), // F7: KEY_NEXTSONG
        66 => Some(224), // F8: KEY_BRIGHTNESSDOWN
        67 => Some(225), // F9: KEY_BRIGHTNESSUP
        // F10 and F11 adjust the keyboard backlight in the daemon, so no key is sent.
        68 | 87 => Some(KEY_RESERVED),
        88 => Some(99),   // F12: KEY_SYSRQ (Print Screen)
        111 => Some(110), // Delete: KEY_INSERT
        103 => Some(104), // Up: KEY_PAGEUP
        108 => Some(109), // Down: KEY_PAGEDOWN
        105 => Some(102), // Left: KEY_HOME
        106 => Some(107), // Right: KEY_END
        _ => None,
    }
}

fn find_keyboard() -> io::Result<File> {
    let entries = fs::read_dir("/dev/input")?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("event") {
            continue;
        }
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(entry.path())
        {
            Ok(file) => file,
            Err(_) => continue,
        };
        let mut id = InputId::default();
        if unsafe {
            libc::ioctl(
                file.as_raw_fd(),
                ev_ior(0x02, size_of::<InputId>()),
                &mut id,
            )
        } < 0
            || id.vendor != RAZER_VENDOR
            || id.product != BLADE_16_2024_PRODUCT
        {
            continue;
        }
        let name = device_name(file.as_raw_fd())?;
        if name.contains("Keyboard") {
            return Ok(file);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "Razer Blade keyboard event device was not found",
    ))
}

fn find_touchpad() -> io::Result<File> {
    for entry in fs::read_dir("/dev/input")?.flatten() {
        if !entry.file_name().to_string_lossy().starts_with("event") {
            continue;
        }
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(entry.path())
        else {
            continue;
        };
        let mut id = InputId::default();
        if unsafe {
            libc::ioctl(
                file.as_raw_fd(),
                ev_ior(0x02, size_of::<InputId>()),
                &mut id,
            )
        } < 0
            || id.bustype == BUS_USB
        {
            continue;
        }
        if device_name(file.as_raw_fd())?
            .to_lowercase()
            .contains("touchpad")
        {
            return Ok(file);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "built-in touchpad event device was not found",
    ))
}

fn set_grab(file: &File, grab: bool) -> io::Result<()> {
    if unsafe {
        libc::ioctl(
            file.as_raw_fd(),
            ev_iow(0x90, size_of::<libc::c_int>()),
            libc::c_int::from(grab),
        )
    } < 0
    {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn device_name(fd: RawFd) -> io::Result<String> {
    let mut buffer = [0i8; 256];
    if unsafe { libc::ioctl(fd, ev_ior(0x06, buffer.len()), buffer.as_mut_ptr()) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { CStr::from_ptr(buffer.as_ptr()) }
        .to_string_lossy()
        .into_owned())
}

fn find_fn_interface() -> io::Result<PathBuf> {
    let api = hidapi::HidApi::new().map_err(|error| io::Error::other(error.to_string()))?;
    let device = api
        .device_list()
        .find(|device| {
            device.vendor_id() == RAZER_VENDOR
                && device.product_id() == BLADE_16_2024_PRODUCT
                && device.interface_number() == 1
                && device.usage_page() == 0x01
                && device.usage() == 0x06
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Razer Blade keyboard FN-report interface was not found",
            )
        })?;
    Ok(PathBuf::from(device.path().to_string_lossy().into_owned()))
}

fn create_virtual_keyboard() -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_CLOEXEC)
        .open("/dev/uinput")?;
    ioctl_int(&file, 100, EV_KEY as libc::c_int)?;
    for key in 0..=KEY_MAX {
        ioctl_int(&file, 101, key as libc::c_int)?;
    }

    let mut setup: UinputSetup = unsafe { zeroed() };
    setup.id = InputId {
        bustype: 0x03,
        vendor: 0x0001,
        product: 0x0001,
        version: 1,
    };
    let name = b"BladeControl Virtual Keyboard\0";
    for (dst, src) in setup.name.iter_mut().zip(name) {
        *dst = *src as libc::c_char;
    }
    if unsafe { libc::ioctl(file.as_raw_fd(), u_iow(3, size_of::<UinputSetup>()), &setup) } < 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::ioctl(file.as_raw_fd(), u_io(1)) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(file)
}

fn ioctl_int(file: &File, nr: u8, value: libc::c_int) -> io::Result<()> {
    if unsafe { libc::ioctl(file.as_raw_fd(), u_iow(nr, size_of::<libc::c_int>()), value) } < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn key_event(code: u16, value: i32) -> InputEvent {
    InputEvent {
        time: libc::timeval {
            tv_sec: 0,
            tv_usec: 0,
        },
        event_type: EV_KEY,
        code,
        value,
    }
}

fn syn_event() -> InputEvent {
    InputEvent {
        time: libc::timeval {
            tv_sec: 0,
            tv_usec: 0,
        },
        event_type: EV_SYN,
        code: SYN_REPORT,
        value: 0,
    }
}

const fn ioc(direction: u64, type_: u8, nr: u8, size: usize) -> libc::c_ulong {
    ((direction << 30) | ((size as u64) << 16) | ((type_ as u64) << 8) | nr as u64) as libc::c_ulong
}

const fn ev_iow(nr: u8, size: usize) -> libc::c_ulong {
    ioc(1, b'E', nr, size)
}

const fn ev_ior(nr: u8, size: usize) -> libc::c_ulong {
    ioc(2, b'E', nr, size)
}

const fn u_io(nr: u8) -> libc::c_ulong {
    ioc(0, b'U', nr, 0)
}

const fn u_iow(nr: u8, size: usize) -> libc::c_ulong {
    ioc(1, b'U', nr, size)
}
