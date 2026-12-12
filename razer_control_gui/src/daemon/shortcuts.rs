use std::collections::HashSet;
use std::ffi::CStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::mem::{size_of, zeroed};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::kbd::keys;
use crate::notify;

const RAZER_VENDOR: u16 = 0x1532;
const BLADE_16_2024_PRODUCT: u16 = 0x02b7;
const FN_REPORT_ID: u8 = 0x04;
const FN_DOWN_VALUE: u8 = 0x0b;
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const SYN_REPORT: u16 = 0;
const BUS_USB: u16 = 0x03;
const KEY_MAX: u16 = 0x2ff;
const INPUT_EVENT_BYTES: usize = size_of::<InputEvent>();
const PENDING_SHORTCUT_TIMEOUT: Duration = Duration::from_millis(60);

#[derive(Clone, Copy, Debug)]
pub enum Shortcut {
    Performance,
    Touchpad,
    FullCharge,
    PadFan,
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
    fn_down: bool,
    down_shortcuts: HashSet<u16>,
    passed_keys: HashSet<u16>,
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
            fn_down: false,
            down_shortcuts: HashSet::new(),
            passed_keys: HashSet::new(),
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
        self.down_shortcuts.clear();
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
            let count = count - count % INPUT_EVENT_BYTES;
            for chunk in bytes[..count].chunks_exact(INPUT_EVENT_BYTES) {
                let event =
                    unsafe { std::ptr::read_unaligned(chunk.as_ptr().cast::<InputEvent>()) };
                if event.event_type == EV_KEY && event.value == 1 {
                    keys::key_pressed(event.code);
                }
                self.handle_event(event)?;
            }
        }
        Ok(())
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

        if self.down_shortcuts.contains(&event.code) {
            if event.value == 0 {
                self.down_shortcuts.remove(&event.code);
            }
            return Ok(());
        }
        if self.passed_keys.contains(&event.code) {
            if event.value == 0 {
                self.passed_keys.remove(&event.code);
            }
            self.write_key(event)?;
            return Ok(());
        }

        if let Some(shortcut) = shortcut_for_key(event.code) {
            if event.value == 1 {
                if self.fn_down {
                    self.down_shortcuts.insert(event.code);
                    self.run_shortcut(shortcut)?;
                } else {
                    self.pending = Some(PendingKey {
                        code: event.code,
                        press: event,
                        release: None,
                        deadline: Instant::now() + PENDING_SHORTCUT_TIMEOUT,
                        fn_seen: false,
                    });
                }
                return Ok(());
            }
            if event.value == 2 && self.fn_down {
                return Ok(());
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
            if pending.fn_seen || self.fn_down {
                if pending.release.is_none() {
                    self.down_shortcuts.insert(pending.code);
                }
                if let Some(shortcut) = shortcut_for_key(pending.code) {
                    self.run_shortcut(shortcut)?;
                }
            } else {
                if pending.release.is_none() {
                    self.passed_keys.insert(pending.code);
                }
                self.write_key(pending.press)?;
                self.write_key(syn_event())?;
                if let Some(release) = pending.release {
                    self.passed_keys.remove(&pending.code);
                    self.write_key(release)?;
                    self.write_key(syn_event())?;
                }
            }
        }
        for event in std::mem::take(&mut self.deferred) {
            self.handle_event(event)?;
        }
        Ok(())
    }

    fn run_shortcut(&mut self, shortcut: Shortcut) -> io::Result<()> {
        if matches!(shortcut, Shortcut::Touchpad) {
            self.toggle_touchpad();
        } else {
            (self.on_shortcut)(shortcut);
        }
        Ok(())
    }

    /// Disables the touchpad by grabbing it exclusively, so no desktop receives its input.
    /// Closing the grabbed device enables it again.
    fn toggle_touchpad(&mut self) {
        if self.disabled_touchpad.take().is_some() {
            log::info!("Touchpad enabled");
            notify::shortcut("Touchpad enabled", "");
            return;
        }
        match find_touchpad().and_then(|touchpad| {
            set_grab(&touchpad, true)?;
            Ok(touchpad)
        }) {
            Ok(touchpad) => {
                log::info!("Touchpad disabled");
                notify::shortcut("Touchpad disabled", "Press FN+T to enable it again.");
                self.disabled_touchpad = Some(touchpad);
            }
            Err(error) => log::warn!("Could not disable the touchpad: {error}"),
        }
    }

    fn write_key(&mut self, event: InputEvent) -> io::Result<()> {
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
                let count = count - count % INPUT_EVENT_BYTES;
                for chunk in bytes[..count].chunks_exact(INPUT_EVENT_BYTES) {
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
        25 => Some(Shortcut::Performance), // KEY_P
        20 => Some(Shortcut::Touchpad),    // KEY_T
        48 => Some(Shortcut::FullCharge),  // KEY_B
        33 => Some(Shortcut::PadFan),      // KEY_F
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
