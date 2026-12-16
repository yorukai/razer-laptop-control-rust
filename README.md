<div align="center">

<img src="assets/banner.svg" alt="BladeControl - Control, Optimize, Customize" width="100%">

**A Razer Synapse-style control centre for Razer laptops on Linux.**

![Rust](https://img.shields.io/badge/Rust-2021-orange?logo=rust&logoColor=white)
![UI](https://img.shields.io/badge/UI-FerroUI-44d62c)
![Platform](https://img.shields.io/badge/Linux-x86__64-blue?logo=linux&logoColor=white)
![License](https://img.shields.io/badge/license-GPL--2.0-lightgrey)
[![CI](https://github.com/yorukai/razer-laptop-control-rust/actions/workflows/ci.yml/badge.svg)](https://github.com/yorukai/razer-laptop-control-rust/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/yorukai/razer-laptop-control-rust?color=44d62c)](https://github.com/yorukai/razer-laptop-control-rust/releases/latest)

</div>

> [!WARNING]
> This is an unofficial, community project and is not affiliated with Razer.
> It talks to your hardware directly. Use it at your own risk.

## Features

| Area | What you get |
| --- | --- |
| Performance | Balanced, Silent, Custom (CPU/GPU levels) and HyperBoost (power mode 7, on AC with a cooling pad) |
| Fans | Auto or manual RPM per power state; each cooling pad preset (Low / Medium / High) remembers its own speed |
| FN shortcuts | Optional global FN+P/T/B shortcuts on the Blade 16 (2024); normal keyboard input is passed through |
| Smart Fan Curve | Drag-and-drop curve editor for the Razer Laptop Cooling Pad with an RPM / % toggle, CPU/GPU temperature smoothing, and optional fan speed ramping (on by default) |
| Lighting | Brightness, logo mode, preset and custom colours; effects: Audio Meter, Breathing, Fire, Reactive, Ripple, Spectrum Cycling, Starlight, Static, Static Gradient, Tidal, Wave, Wave Gradient, Wheel, with random colours, duration and direction options where they apply (Audio Meter needs `parec`); brightness can be linked between plugged in and on battery |
| Battery Health Optimizer | Fixed charge-limit steps (50 - 80 %), kept in the firmware after restarts; can allow one full charge (FN+B) |
| Battery status | Level, charging state and power, and a warning when charging stops below the limit |
| Profiles | Any number of named profiles; power, fan, lighting, battery and pad settings are all part of a profile |
| Theming | Choose your own primary colour instead of Razer green |
| System tray | Closes to the tray; switch performance mode and profile from the tray menu |
| Auto-launch | Optionally starts minimised in the tray on login |
| CLI | `razer-cli` for scripting and compositor key bindings |

The interface is written in Rust with [FerroUI](https://github.com/wieslawsoltes/FerroUI)
(Skia rendering, no icon font, all icons are vector paths) and includes an
animated splash screen.

## Screenshots

<table>
  <tr>
    <td><img src="docs/screenshots/performance.png" alt="Performance modes and fan speed"></td>
    <td><img src="docs/screenshots/lighting.png" alt="System and keyboard lighting"></td>
  </tr>
  <tr>
    <td align="center"><sub>Performance modes and fan speed</sub></td>
    <td align="center"><sub>System and keyboard lighting</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/cooling-pad.png" alt="Cooling pad smart fan curve"></td>
    <td><img src="docs/screenshots/battery.png" alt="Battery health optimizer"></td>
  </tr>
  <tr>
    <td align="center"><sub>Cooling pad smart fan curve</sub></td>
    <td align="center"><sub>Battery health optimizer</sub></td>
  </tr>
</table>

## Installation

### Arch Linux (AUR)

Two packages are available:

- [`razer-blade-control-bin`](https://aur.archlinux.org/packages/razer-blade-control-bin): installs the prebuilt release archive.
- [`razer-blade-control-git`](https://aur.archlinux.org/packages/razer-blade-control-git): builds the latest `master` from source.

```sh
yay -S razer-blade-control-bin
# or
yay -S razer-blade-control-git
```

### From a release

Download the latest archive from the
[releases page](https://github.com/yorukai/razer-laptop-control-rust/releases/latest), extract it and install the files:

```sh
tar xf razer-laptop-control-rust-*-x86_64-linux.tar.gz
cd razer-laptop-control-rust-*-x86_64-linux

sudo install -Dm755 razer-cli razer-settings -t /usr/bin
sudo install -Dm755 daemon /usr/share/razercontrol/daemon
sudo install -Dm644 laptops.json /usr/share/razercontrol/laptops.json
sudo install -Dm644 99-hidraw-permissions.rules /etc/udev/rules.d/99-hidraw-permissions.rules
sudo install -Dm644 razercontrol.service /etc/systemd/user/razercontrol.service
sudo install -Dm644 logo.svg /usr/share/icons/hicolor/scalable/apps/bladecontrol.svg
sudo install -Dm644 razer-settings.desktop /usr/share/applications/razer-settings.desktop

sudo udevadm control --reload-rules
sudo udevadm trigger --name-match=uinput
systemctl --user enable --now razercontrol
```

Reboot (or replug the device) once so the udev rule is applied.

### From source

Requirements:

- A recent stable Rust toolchain
- Development packages for `dbus`, `udev`, `fontconfig`, `freetype`, `libxkbcommon`, `wayland`, `libx11`, `vulkan` plus `clang` and `pkg-config`
  (on Debian/Ubuntu: `libdbus-1-dev libudev-dev libfontconfig1-dev libfreetype-dev libxkbcommon-dev libwayland-dev libx11-dev libvulkan-dev clang pkg-config`)

```sh
git clone https://github.com/yorukai/razer-laptop-control-rust.git
cd razer-laptop-control-rust
./install.sh install     # run as a normal user, it asks for sudo when needed
```

`./install.sh uninstall` removes everything again. The daemon runs as a
`systemd` user service (an unmaintained OpenRC script is included).

Global FN shortcuts are opt-in under Settings → App → Global shortcuts. While enabled,
BladeControl temporarily grabs the built-in Razer keyboard and forwards normal keys through
a virtual keyboard. The udev rule grants the active desktop user access to `/dev/uinput`;
systems without `uaccess` may require the daemon user to be in the `input` group. The
feature currently supports the Razer Blade 16 (2024) only.
Shortcut hints are shown beside the corresponding laptop controls when global shortcuts are
enabled. While they are enabled the keyboard runs in driver mode (like with Synapse), so the
firmware also lights R, T and P while FN is held, F while the cooling pad is connected and B while the
Battery Health Optimizer is on; it returns to standalone mode when they
are disabled or the daemon stops.
Choose **Off**, **SwayOSD**, or **System Notifications** in Settings -> App -> Global shortcuts.
System Notifications uses the desktop notification service and is the default.
SwayOSD requires `swayosd-client` on the daemon's `PATH` and a running SwayOSD server;
it uses the server's configured display duration.

| Shortcut | Action |
| --- | --- |
| FN+P | Cycle performance modes (HyperBoost only on AC) |
| FN+T | Disable / enable the built-in touchpad on any desktop (re-enabled when shortcuts are turned off or the daemon stops) |
| FN+B | Allow a full charge once while the Battery Health Optimizer is on |
| FN+F | Cycle the cooling pad fan: Low, Medium, High, then the Quiet, Balanced and Performance curves |
| FN+R | Reserved; suppressed while global shortcuts are enabled |
| FN+F1-F12, Del, arrows | Mute, volume, previous/play/next, screen and keyboard brightness, Print Screen, Insert, Page Up/Down, Home/End |

The **Customize** page of the settings app (per profile, needs global shortcuts) can make the
multimedia keys the primary function of F1-F12, disable the touchpad, and turn on Gaming Mode,
which swallows the Windows key, Alt+Tab and Alt+F4.

The **Display** page has a **GPU Mode** switch (NVIDIA Optimus or Dedicated GPU only). The firmware MUX has no
known Linux interface, so this needs `supergfxctl` or `envycontrol` installed, and a reboot applies it.
Every card has a `?` icon with a short description on hover.

Builds from a git checkout, including `./install.sh` and `razer-blade-control-git`,
carry the commit in their version (for example `1.2.0+git.6f56a27`), while release
builds show the plain version. Check what is installed with `razer-settings --version`,
`razer-cli --version` or `/usr/share/razercontrol/daemon --version`.

> [!TIP]
> FerroUI downloads prebuilt Skia binaries during the build. If that fails on
> your network, download the matching `skia-binaries` archive manually and set
> `SKIA_BINARIES_URL=file:///path/to/archive.tar.gz`.

## Usage

Start **BladeControl** from your application menu, or run `razer-settings`.

```sh
razer-settings --minimized        # start hidden in the tray
razer-settings --list             # list profiles
razer-settings --apply "Gaming"   # apply a profile without opening the window
```

Profiles live in `~/.local/share/razercontrol/profiles.json` and are managed
from the **PROFILE** drop-down (rename, new, duplicate, delete).

The CLI talks to the same daemon:

```sh
razer-cli device-info
razer-cli write power ac 1        # set a power mode
razer-cli read fan ac
razer-cli --help
```

> [!NOTE]
> Hardware `Fn` hotkeys are not reported to applications on Linux. Bind keys in
> your desktop environment or compositor to `razer-cli` commands instead.

## Supported models

Support is community-driven; each model was at least partially tested by the
contributor who added it, so features may vary between devices.

| Model                         | VID  | PID  | Features                  |
| ----------------------------- | ---- | ---- | ------------------------- |
| Blade 15 2016                 | 1532 | 0224 | logo                      |
| Blade 2018 15 advanced        | 1532 | 0233 | logo                      |
| Blade 2018 15 base            | 1532 | 023B | logo                      |
| Blade 2018 15 Mercury edition | 1532 | 0240 | logo                      |
| Blade 2019 15 base            | 1532 | 0246 | logo                      |
| Blade 2019 15 advanced        | 1532 | 023A | logo, creator_mode        |
| Blade 2019 15 Mercury edition | 1532 | 0245 | logo, creator_mode        |
| Blade 2020 15 base            | 1532 | 0255 | logo                      |
| Blade 2020 15 advanced        | 1532 | 0253 | logo, creator_mode, boost |
| Blade 2017 stealth            | 1532 | 022D | logo                      |
| late Blade 2017 stealth       | 1532 | 0232 | logo                      |
| Blade 2019 stealth            | 1532 | 0239 | logo                      |
| Blade 2019 stealth (With GTX) | 1532 | 024A | logo                      |
| Blade 2020 stealth            | 1532 | 0252 | logo                      |
| Blade 2020 pro                | 1532 | 0256 | logo                      |
| Blade 2019 pro                | 1532 | 0234 | logo                      |
| Blade 2018 pro FHD            | 1532 | 022F | logo                      |
| Blade 2017 pro                | 1532 | 0225 | logo                      |
| Blade 2017 pro                | 1532 | 0210 | logo                      |
| Blade QHD                     | 1532 | 020F | logo                      |
| Book 2020 13                  | 1532 | 026A |                           |
| Blade 2021 15 base            | 1532 | 026F | logo                      |
| Blade 14 2021                 | 1532 | 0270 | logo                      |
| Blade 2021 15 advanced        | 1532 | 0276 | logo, boost               |
| Blade late 2021 15 advanced   | 1532 | 026D | logo, boost               |
| Blade late 2021 15 base       | 1532 | 027A | logo                      |
| Blade early 2022 15 advanced  | 1532 | 028A | logo, boost, bho          |
| Blade 2022 17                 | 1532 | 028B | logo, boost               |
| Blade 2022 14                 | 1532 | 028C | logo, boost, bho          |
| Blade late 2020 stealth       | 1532 | 0259 | logo                      |
| Blade late 16                 | 1532 | 029F | logo, boost, bho          |
| Blade 2023 14                 | 1532 | 029D | logo, boost, bho          |
| Blade Early 2021 17 pro       | 1532 | 026E | logo, boost               |
| Blade 2024 14                 | 1532 | 02b6 | logo, boost, bho          |
| Blade Mid 2021 17 pro         | 1532 | 0279 | logo, boost               |
| Razer Blade 18 2023           | 1532 | 02a0 | logo, boost, bho          |
| Razer Blade 16 2024           | 1532 | 02b7 | logo, boost, bho          |
| Razer Blade 18 2024           | 1532 | 02b8 | logo, boost, bho          |
| Razer Laptop Cooling Pad      | 1532 | 0F43 |                           |

### Adding a new model

Open an issue with the output of `razer-cli device-info`. Be prepared to
provide details about your device (fan limits, available features) and to help
test changes.

## Troubleshooting

Open **Settings → Status** in the app first. It checks the daemon, the udev
rule, UPower, NVIDIA Dynamic Boost and sleep services, conflicting Razer software
such as OpenRazer and other power managers, and shows the command that fixes each
problem. The Settings tab gets a badge while something needs attention.

### NVIDIA GPU power limit does not change with the power mode

The NVIDIA GPU power limit (TDP) of each power mode, especially the higher
limits of Turbo and HyperBoost, is only applied when NVIDIA Dynamic Boost is
running. Without it, the GPU stays at its default limit in every mode. Enable it
once:

```bash
sudo systemctl enable --now nvidia-powerd
```

Then put load on the GPU and check the limit with `nvidia-smi -q -d POWER`.
Look at `Current Power Limit` under `GPU Ceiling Power Limit`. The limit can
change while running, as power is shifted between the CPU and the GPU.

### Reporting a problem

Please include the following when reporting a problem:

- `journalctl --user-unit razercontrol > razercontrol.journal.log`
- `razer-cli device-info`
- `systemctl --user status razercontrol`

## Project layout

| Path | Description |
| --- | --- |
| `assets` | Logo and banner (SVG) |
| `docs/screenshots` | Screenshots used in this README |
| `crates/razer-settings` | FerroUI settings app, profiles and tray |
| `razer_control_gui` | Daemon (`daemon`) and CLI (`razer-cli`) |
| `crates/razer-laptop` | Low-level HID access to the devices |

Debug helper: `RAZER_SETTINGS_PAGE=fan|lighting|battery|pad|settings|general|status`
opens the GUI on a given page.

## License

GPL-2.0, see [LICENSE](LICENSE).
