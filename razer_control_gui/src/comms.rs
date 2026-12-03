use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::Duration;

/// Razer laptop control socket path
pub const SOCKET_PATH: &str = "/tmp/razercontrol-socket";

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
    GetEnableLightControl,
    GetDeviceName,
    GetCoolingPadState,
    SetCoolingPadFanSpeed {
        rpm: i32,
    },
    /// The daemon follows the curve on its own, also while no app is running.
    SetCoolingPadCurve {
        enabled: bool,
        /// 0 for the CPU, 1 for the GPU.
        sensor: u8,
        /// The fan speed at 40, 50, ... 100 °C.
        curve: [u16; 7],
    },
    SetCoolingPadEffect {
        name: String,
        params: Vec<u8>,
    },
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
    GetEnableLightControl {
        enabled: bool,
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
    SetCoolingPadEffect {
        result: bool,
    },
}

#[allow(dead_code)]
pub fn bind() -> Option<UnixStream> {
    UnixStream::connect(SOCKET_PATH).ok()
}

#[allow(dead_code)]
/// We use this from the app, but it should replace bind
pub fn try_bind() -> std::io::Result<UnixStream> {
    UnixStream::connect(SOCKET_PATH)
}

#[allow(dead_code)]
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
const PROTOCOL_VERSION: u32 = 2;
const MAX_MESSAGE_LEN: usize = 64 * 1024;
const HEADER_LEN: usize = 12;
/// How long a client waits for the daemon before giving up.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);

fn invalid(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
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
        return Err(invalid(format!(
            "protocol version {version} does not match {PROTOCOL_VERSION}, update the daemon and the app together"
        )));
    }
    let len = u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
    if len > MAX_MESSAGE_LEN {
        return Err(invalid(format!("message too large ({len} bytes)")));
    }
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload)?;
    razer_laptop::wire::deserialize(&payload).map_err(|e| invalid(e.to_string()))
}

#[allow(dead_code)]
pub fn send_to_daemon(command: DaemonCommand, mut sock: UnixStream) -> Option<DaemonResponse> {
    // A stalled daemon must not freeze the app or the CLI.
    let _ = sock.set_read_timeout(Some(CLIENT_TIMEOUT));
    let _ = sock.set_write_timeout(Some(CLIENT_TIMEOUT));
    if let Err(error) = write_message(&mut sock, &command) {
        eprintln!("Sending to the daemon failed: {error}");
        return None;
    }
    match read_message::<DaemonResponse>(&mut sock) {
        Ok(response) => {
            println!("RES: {:?}", response);
            Some(response)
        }
        Err(error) => {
            eprintln!("No valid response from the daemon: {error}");
            None
        }
    }
}
