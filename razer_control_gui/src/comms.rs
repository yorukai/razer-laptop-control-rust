use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::Duration;

/// Razer laptop control socket path
pub const SOCKET_PATH: &str = "/tmp/razercontrol-socket";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutNotifications {
    Off,
    SwayOsd,
    #[default]
    System,
}

impl ShortcutNotifications {
    /// Accept the old on/off value in JSON settings without changing the wire format.
    pub fn deserialize_setting<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Setting {
            Backend(ShortcutNotifications),
            Enabled(bool),
        }

        Ok(match Setting::deserialize(deserializer)? {
            Setting::Backend(backend) => backend,
            Setting::Enabled(true) => Self::System,
            Setting::Enabled(false) => Self::Off,
        })
    }
}

/// Keyboard and touchpad behaviour that is not part of a power state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomizeSettings {
    /// The F1-F12 keys are the multimedia keys, and FN+F1-F12 are the plain function keys.
    pub media_keys_primary: bool,
    pub trackpad_enabled: bool,
    pub gaming_mode: bool,
    pub block_windows_key: bool,
    pub block_alt_tab: bool,
    pub block_alt_f4: bool,
}

impl Default for CustomizeSettings {
    fn default() -> Self {
        Self {
            media_keys_primary: false,
            trackpad_enabled: true,
            gaming_mode: false,
            block_windows_key: true,
            block_alt_tab: false,
            block_alt_f4: false,
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
/// Represents data sent TO the daemon
pub enum DaemonCommand {
    SetFanSpeed {
        ac: usize,
        rpm: i32,
    }, // Fan speed
    GetFanSpeed {
        ac: usize,
    }, // Get (Fan speed)
    SetPowerMode {
        ac: usize,
        pwr: u8,
        cpu: u8,
        gpu: u8,
    }, // Power mode
    GetPwrLevel {
        ac: usize,
    }, // Get (Power mode)
    GetCPUBoost {
        ac: usize,
    }, // Get (CPU boost)
    GetGPUBoost {
        ac: usize,
    }, // Get (GPU boost)
    SetLogoLedState {
        ac: usize,
        logo_state: u8,
    },
    GetLogoLedState {
        ac: usize,
    },
    GetKeyboardRGB {
        layer: i32,
    }, // Layer ID
    SetEffect {
        name: String,
        params: Vec<u8>,
    }, // Set keyboard colour
    SetStandardEffect {
        name: String,
        params: Vec<u8>,
    }, // Set keyboard colour
    SetBrightness {
        ac: usize,
        val: u8,
    },
    SetIdle {
        ac: usize,
        val: u32,
    },
    GetBrightness {
        ac: usize,
    },
    SetSync {
        sync: bool,
    },
    GetSync(),
    SetBatteryHealthOptimizer {
        is_on: bool,
        threshold: u8,
    },
    GetBatteryHealthOptimizer(),
    SetEnableLightControl {
        enable: bool,
    },
    SetGlobalShortcuts {
        enabled: bool,
    },
    /// Whether FN shortcuts show a desktop notification.
    SetShortcutNotifications {
        backend: ShortcutNotifications,
    },
    /// Lets the battery charge to 100 % once; the charge limit returns when it is full.
    SetFullChargeOnce {
        enabled: bool,
    },
    GetEnableLightControl,
    SetCustomize {
        settings: CustomizeSettings,
    },
    GetCustomize,
    GetDeviceName,
    GetCoolingPadState,
    SetCoolingPadFanSpeed {
        rpm: i32,
    },
    /// The fan presets FN+F cycles through: Low, Medium and High at a fixed speed, then the
    /// Quiet, Balanced and Performance curves. `active` is the index of the current one, if any.
    SetCoolingPadPresets {
        rpms: [i32; 3],
        curves: [[u16; 7]; 3],
        active: Option<u8>,
    },
    /// The preset FN+F last switched to, as an index into the presets.
    GetCoolingPadPreset,
    /// The daemon follows the curve on its own, also while no app is running.
    SetCoolingPadCurve {
        enabled: bool,
        /// 0 for the CPU, 1 for the GPU.
        sensor: u8,
        /// The fan speed at 40, 50, ... 100 °C.
        curve: [u16; 7],
        ramp_enabled: bool,
    },
    SetCoolingPadEffect {
        name: String,
        params: Vec<u8>,
    },
    /// Keeps the connection open: the daemon answers `Subscribed`, then sends a `DaemonEvent`
    /// whenever something a client shows changes.
    Subscribe,
    GetBatteryStatus,
}

#[derive(Serialize, Deserialize, Debug)]
/// Represents data sent back from Daemon after it receives
/// a command.
pub enum DaemonResponse {
    SetFanSpeed {
        result: bool,
    }, // Response
    GetFanSpeed {
        rpm: i32,
    }, // Get (Fan speed)
    SetPowerMode {
        result: bool,
    }, // Response
    GetPwrLevel {
        pwr: u8,
    }, // Get (Power mode)
    GetCPUBoost {
        cpu: u8,
    }, // Get (CPU boost)
    GetGPUBoost {
        gpu: u8,
    }, // Get (GPU boost)
    SetLogoLedState {
        result: bool,
    },
    GetLogoLedState {
        logo_state: u8,
    },
    GetKeyboardRGB {
        layer: i32,
        rgbdata: Vec<u8>,
    }, // Response (RGB) of 90 keys
    SetEffect {
        result: bool,
    }, // Set keyboard colour
    SetStandardEffect {
        result: bool,
    }, // Set keyboard colour
    SetBrightness {
        result: bool,
    },
    SetIdle {
        result: bool,
    },
    GetBrightness {
        result: u8,
    },
    SetSync {
        result: bool,
    },
    GetSync {
        sync: bool,
    },
    SetBatteryHealthOptimizer {
        result: bool,
    },
    GetBatteryHealthOptimizer {
        is_on: bool,
        threshold: u8,
    },
    SetEnableLightControl {
        result: bool,
    },
    SetGlobalShortcuts {
        result: bool,
        error: Option<String>,
    },
    SetFullChargeOnce {
        result: bool,
    },
    SetShortcutNotifications {
        result: bool,
    },
    GetEnableLightControl {
        enabled: bool,
    },
    SetCustomize {
        result: bool,
    },
    GetCustomize {
        settings: CustomizeSettings,
    },
    GetDeviceName {
        name: String,
    },
    GetCoolingPadState {
        present: bool,
        fan_rpm: i32,
        effect: String,
        effect_params: Vec<u8>,
    },
    SetCoolingPadFanSpeed {
        result: bool,
    },
    SetCoolingPadCurve {
        result: bool,
    },
    SetCoolingPadPresets {
        result: bool,
    },
    GetCoolingPadPreset {
        active: Option<u8>,
    },
    SetCoolingPadEffect {
        result: bool,
    },
    Subscribed,
    GetBatteryStatus {
        status: Option<BatteryStatus>,
    },
}

/// The laptop battery, as the kernel reports it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct BatteryStatus {
    pub percentage: u8,
    pub state: ChargeState,
    pub plugged_in: bool,
    /// Watts flowing into or out of the battery, if the kernel reports it.
    pub power_watts: Option<f32>,
    /// The last time the daemon found another charge limit in the firmware and restored it.
    pub limit_restored: Option<LimitRestore>,
    /// The charge limit is suspended until the battery is full.
    pub full_charge_once: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargeState {
    Charging,
    Discharging,
    /// Plugged in, but the battery is not charging, usually because of the charge limit.
    NotCharging,
    Full,
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitRestore {
    pub unix_time: u64,
    /// What the firmware had instead.
    pub found_enabled: bool,
    pub found_threshold: u8,
}

/// Sent to subscribed clients, which then ask for the new state.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaemonEvent {
    /// The cooling pad was connected or disconnected, or its settings changed.
    CoolingPadChanged,
    /// The battery charge limit was set or restored.
    BatteryHealthChanged,
    /// The battery level, charging state or power source changed.
    BatteryStatusChanged,
    /// A global shortcut changed the active power state.
    ShortcutsStateChanged,
    /// FN+F switched the cooling pad fan to another preset.
    CoolingPadPresetChanged,
}

pub fn bind() -> Option<UnixStream> {
    UnixStream::connect(SOCKET_PATH).ok()
}

/// We use this from the app, but it should replace bind
pub fn try_bind() -> std::io::Result<UnixStream> {
    UnixStream::connect(SOCKET_PATH)
}

pub fn create() -> Option<UnixListener> {
    if std::fs::metadata(SOCKET_PATH).is_ok() {
        if UnixStream::connect(SOCKET_PATH).is_ok() {
            eprintln!("UNIX Socket already exists. Is another daemon running?");
            return None;
        }
        // Nothing listens on it: a daemon that was killed left it behind.
        let _ = std::fs::remove_file(SOCKET_PATH);
    }
    if let Ok(listener) = UnixListener::bind(SOCKET_PATH) {
        use std::os::unix::fs::PermissionsExt;
        // Only the owner may control the hardware.
        if std::fs::set_permissions(SOCKET_PATH, std::fs::Permissions::from_mode(0o600)).is_err() {
            eprintln!("Could not set socket permissions");
            return None;
        }
        return Some(listener);
    }
    None
}

/// Starts every message, so a client or daemon of another version is rejected instead of misread.
const MAGIC: [u8; 4] = *b"RZLC";
/// Bump this whenever `DaemonCommand` or `DaemonResponse` change.
const PROTOCOL_VERSION: u32 = 11;
const MAX_MESSAGE_LEN: usize = 64 * 1024;
const HEADER_LEN: usize = 12;
/// How long a client waits for the daemon before giving up.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);

fn invalid(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// The other side speaks another protocol version.
#[derive(Debug)]
struct VersionMismatch(u32);

impl std::fmt::Display for VersionMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "protocol version {} does not match {PROTOCOL_VERSION}, update the daemon and the app together",
            self.0
        )
    }
}

impl std::error::Error for VersionMismatch {}

/// True if `error` came from a message of another protocol version.
pub fn is_version_mismatch(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<VersionMismatch>())
}

/// Answers a request of another protocol version with just this version, so the client can tell
/// the user to update instead of reporting that the daemon is not running.
pub fn write_version_reply(stream: &mut impl Write) -> io::Result<()> {
    let mut header = Vec::with_capacity(HEADER_LEN);
    header.extend_from_slice(&MAGIC);
    header.extend_from_slice(&PROTOCOL_VERSION.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    stream.write_all(&header)?;
    stream.flush()
}

/// Writes one message: magic, protocol version, payload length and the bincode payload.
pub fn write_message<T: Serialize>(stream: &mut impl Write, value: &T) -> io::Result<()> {
    let payload = razer_laptop::wire::serialize(value).map_err(|e| invalid(e.to_string()))?;
    if payload.len() > MAX_MESSAGE_LEN {
        return Err(invalid(format!(
            "message too large ({} bytes)",
            payload.len()
        )));
    }
    let mut message = Vec::with_capacity(HEADER_LEN + payload.len());
    message.extend_from_slice(&MAGIC);
    message.extend_from_slice(&PROTOCOL_VERSION.to_le_bytes());
    message.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    message.extend_from_slice(&payload);
    stream.write_all(&message)?;
    stream.flush()
}

/// Reads one complete message written by `write_message`. A connection that closes early,
/// a different protocol version or trailing bytes are errors.
pub fn read_message<T: DeserializeOwned>(stream: &mut impl Read) -> io::Result<T> {
    let mut header = [0u8; HEADER_LEN];
    stream.read_exact(&mut header)?;
    if header[0..4] != MAGIC {
        return Err(invalid("not a razercontrol message".into()));
    }
    let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    if version != PROTOCOL_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            VersionMismatch(version),
        ));
    }
    let len = u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
    if len > MAX_MESSAGE_LEN {
        return Err(invalid(format!("message too large ({len} bytes)")));
    }
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload)?;
    razer_laptop::wire::deserialize(&payload).map_err(|e| invalid(e.to_string()))
}

/// Why a request to the daemon got no response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestError {
    /// Nothing listens on the socket.
    NotRunning,
    /// The daemon speaks another protocol version.
    Incompatible,
    /// The daemon closed the connection without answering. Daemons before the version reply
    /// do this for requests of another version, other daemons for requests they cannot serve.
    NoAnswer,
    Failed,
}

/// Sends one request to the daemon and waits for its response.
pub fn request(command: DaemonCommand) -> Result<DaemonResponse, RequestError> {
    let mut sock = try_bind().map_err(|_| RequestError::NotRunning)?;
    exchange(&mut sock, &command)
}

/// Subscribes to `DaemonEvent`s. Read them with `read_message`, which blocks until one arrives
/// and fails once the daemon stops.
pub fn subscribe() -> Result<UnixStream, RequestError> {
    let mut sock = try_bind().map_err(|_| RequestError::NotRunning)?;
    match exchange(&mut sock, &DaemonCommand::Subscribe)? {
        DaemonResponse::Subscribed => {
            let _ = sock.set_read_timeout(None);
            Ok(sock)
        }
        _ => Err(RequestError::Failed),
    }
}

fn exchange(
    sock: &mut UnixStream,
    command: &DaemonCommand,
) -> Result<DaemonResponse, RequestError> {
    // A stalled daemon must not freeze the app or the CLI.
    let _ = sock.set_read_timeout(Some(CLIENT_TIMEOUT));
    let _ = sock.set_write_timeout(Some(CLIENT_TIMEOUT));
    if let Err(error) = write_message(sock, command) {
        eprintln!("Sending to the daemon failed: {error}");
        return Err(RequestError::Failed);
    }
    read_message::<DaemonResponse>(sock).map_err(|error| {
        if is_version_mismatch(&error) {
            RequestError::Incompatible
        } else if matches!(
            error.kind(),
            io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset
        ) {
            RequestError::NoAnswer
        } else {
            eprintln!("No valid response from the daemon: {error}");
            RequestError::Failed
        }
    })
}

pub fn send_to_daemon(command: DaemonCommand, mut sock: UnixStream) -> Option<DaemonResponse> {
    // A stalled daemon must not freeze the app or the CLI.
    let _ = sock.set_read_timeout(Some(CLIENT_TIMEOUT));
    let _ = sock.set_write_timeout(Some(CLIENT_TIMEOUT));
    if let Err(error) = write_message(&mut sock, &command) {
        eprintln!("Sending to the daemon failed: {error}");
        return None;
    }
    match read_message::<DaemonResponse>(&mut sock) {
        Ok(response) => Some(response),
        Err(error) => {
            eprintln!("No valid response from the daemon: {error}");
            None
        }
    }
}
