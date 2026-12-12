use super::*;
use std::convert::TryInto;

/// Takes exactly `N` parameters; any other count is rejected.
fn args_array<const N: usize>(args: &[u8]) -> Option<[u8; N]> {
    args.try_into().ok()
}

///
/// STATIC KEYBOARD EFFECT
/// 1 colour, simple
///

#[derive(Copy, Clone)]
pub struct Static {
    kbd: board::KeyboardData,
    args: [u8; 3],
}

impl Effect for Static {
    fn create(args: Vec<u8>) -> Option<Box<dyn Effect>>
    where
        Self: Sized,
    {
        let args: [u8; 3] = args_array(&args)?;
        let mut kbd = board::KeyboardData::new();
        kbd.set_kbd_colour(args[0], args[1], args[2]);
        Some(Box::new(Static { kbd, args }))
    }

    fn update(&mut self) -> board::KeyboardData {
        self.kbd
    }

    fn save(&mut self) -> EffectSave {
        EffectSave {
            args: self.args.to_vec(),
            name: String::from("Static"),
        }
    }

    fn get_state(&mut self) -> Vec<u8> {
        self.kbd.get_curr_state()
    }
}

///
/// STATIC_BLEND KEYBOARD EFFECT
/// 2 colours forming a gradient
///

#[derive(Copy, Clone)]
pub struct StaticGradient {
    kbd: board::KeyboardData,
    args: [u8; 6],
}

impl Effect for StaticGradient {
    fn create(args: Vec<u8>) -> Option<Box<dyn Effect>>
    where
        Self: Sized,
    {
        let args: [u8; 6] = args_array(&args)?;
        let mut kbd = board::KeyboardData::new();
        let mut c1 = board::AnimatorKeyColour::new_u(args[0], args[1], args[2]);
        let c2 = board::AnimatorKeyColour::new_u(args[3], args[4], args[5]);
        let delta = (c2 - c1).divide(14.0);
        for i in 0..15 {
            let clamped = c1.get_clamped_colour();
            kbd.set_col_colour(i, clamped.red, clamped.green, clamped.blue);
            c1 += delta;
        }

        Some(Box::new(StaticGradient { kbd, args }))
    }

    fn update(&mut self) -> board::KeyboardData {
        self.kbd // Nothing to update
    }

    fn save(&mut self) -> EffectSave {
        EffectSave {
            args: self.args.to_vec(),
            name: String::from("Static Gradient"),
        }
    }

    fn get_state(&mut self) -> Vec<u8> {
        self.kbd.get_curr_state()
    }
}

///
/// STATIC_BLEND KEYBOARD EFFECT
/// 2 colours forming a gradient, animated across the keyboard
///
pub struct WaveGradient {
    kbd: board::KeyboardData,
    args: [u8; 6],
    colour_band: Vec<board::AnimatorKeyColour>,
}

impl Effect for WaveGradient {
    fn create(args: Vec<u8>) -> Option<Box<dyn Effect>>
    where
        Self: Sized,
    {
        let args: [u8; 6] = args_array(&args)?;
        let mut wave = WaveGradient {
            kbd: board::KeyboardData::new(),
            args,
            colour_band: vec![],
        };
        let mut c1 = board::AnimatorKeyColour::new_u(args[0], args[1], args[2]);
        let mut c2 = board::AnimatorKeyColour::new_u(args[3], args[4], args[5]);
        let c_delta = (c2 - c1).divide(15.0);
        for _ in 0..15 {
            wave.colour_band.push(c1);
            c1 += c_delta;
        }
        for _ in 0..15 {
            wave.colour_band.push(c2);
            c2 -= c_delta;
        }
        Some(Box::new(wave))
    }

    fn update(&mut self) -> board::KeyboardData {
        for i in 0..15 {
            let c = self.colour_band[i].get_clamped_colour();
            self.kbd.set_col_colour(i, c.red, c.green, c.blue);
        }
        self.colour_band.rotate_right(1);
        self.kbd
    }

    fn save(&mut self) -> EffectSave {
        EffectSave {
            args: self.args.to_vec(),
            name: String::from("Wave Gradient"),
        }
    }

    fn get_state(&mut self) -> Vec<u8> {
        self.kbd.get_curr_state()
    }
}

impl Clone for WaveGradient {
    fn clone(&self) -> Self {
        WaveGradient {
            kbd: self.kbd,
            args: self.args,
            colour_band: self.colour_band.to_vec(),
        }
    }
}

///
/// BREATHING (1 Colour) KEYBOARD EFFECT
/// 1 colour, fading in and out
///
#[derive(Copy, Clone)]
pub struct BreathSingle {
    args: [u8; 4],
    kbd: board::KeyboardData,
    step_duration_ms: u128,
    static_start_ms: u128,
    curr_step: u8, // Step 0 = Off, 1 = increasing, 2 = On, 3 = decreasing
    target_colour: board::AnimatorKeyColour,
    current_colour: board::AnimatorKeyColour,
    animator_step_colour: board::AnimatorKeyColour,
}

impl Effect for BreathSingle {
    fn create(args: Vec<u8>) -> Option<Box<dyn Effect>> {
        let args: [u8; 4] = args_array(&args)?;
        // A zero duration would divide by zero below and stall the animation.
        if args[3] == 0 {
            return None;
        }
        let mut k = board::KeyboardData::new();
        let cycle_duration_ms = args[3] as f32 * 100.0;
        k.set_kbd_colour(0, 0, 0); // Sets all keyboard lights off initially
        Some(Box::new(BreathSingle {
            args,
            kbd: k,
            step_duration_ms: cycle_duration_ms as u128,
            static_start_ms: get_millis(),
            curr_step: 0,
            target_colour: board::AnimatorKeyColour::new_u(args[0], args[1], args[2]),
            current_colour: board::AnimatorKeyColour::new_u(0, 0, 0),
            animator_step_colour: board::AnimatorKeyColour::new_f(
                args[0] as f32 / (cycle_duration_ms / ANIMATION_SLEEP_MS as f32),
                args[1] as f32 / (cycle_duration_ms / ANIMATION_SLEEP_MS as f32),
                args[2] as f32 / (cycle_duration_ms / ANIMATION_SLEEP_MS as f32),
            ),
        }))
    }

    fn update(&mut self) -> board::KeyboardData {
        match self.curr_step {
            0 => {
                self.current_colour = board::AnimatorKeyColour::new_u(0, 0, 0);
                if get_millis() - self.static_start_ms >= self.step_duration_ms {
                    self.curr_step += 1;
                }
            }
            1 => {
                // Increasing
                self.current_colour += self.animator_step_colour;
                if self.current_colour >= self.target_colour {
                    self.curr_step += 1;
                    self.static_start_ms = get_millis();
                }
            }
            2 => {
                self.current_colour = self.target_colour;
                if get_millis() - self.static_start_ms >= self.step_duration_ms {
                    self.curr_step += 1;
                }
            }
            3 => {
                // Decreasing
                self.current_colour -= self.animator_step_colour;
                let target = board::AnimatorKeyColour::new_u(0, 0, 0);
                if self.current_colour <= target {
                    self.curr_step = 0;
                    self.static_start_ms = get_millis();
                }
            }
            _ => {} // Unknown state? Ignore
        }
        let col = self.current_colour.get_clamped_colour();
        self.kbd.set_kbd_colour(col.red, col.green, col.blue); // Cast back to u8
        self.kbd
    }

    fn save(&mut self) -> EffectSave {
        EffectSave {
            args: self.args.to_vec(),
            name: String::from("Breathing Single"),
        }
    }

    fn get_state(&mut self) -> Vec<u8> {
        self.kbd.get_curr_state()
    }
}

// -- Animated effects --
// Each renders the whole board from the elapsed time, so the frame rate does not change speed.

use board::{KEYS_PER_ROW as COLS, ROWS};
use std::f32::consts::TAU;

/// Implements `Effect` for a struct with `kbd`, `args`, `fn new(&[u8]) -> Option<Self>` and
/// `fn render(&mut self)`.
macro_rules! animated_effect {
    ($ty:ident, $name:literal) => {
        impl Effect for $ty {
            fn create(args: Vec<u8>) -> Option<Box<dyn Effect>> {
                Some(Box::new($ty::new(&args)?))
            }

            fn update(&mut self) -> board::KeyboardData {
                self.render();
                self.kbd
            }

            fn save(&mut self) -> EffectSave {
                EffectSave {
                    args: self.args.clone(),
                    name: String::from($name),
                }
            }

            fn get_state(&mut self) -> Vec<u8> {
                self.kbd.get_curr_state()
            }
        }
    };
}

type Rgb = (u8, u8, u8);

/// A fully saturated colour; `hue` wraps around at 1.0.
fn hue_colour(hue: f32) -> Rgb {
    let h = hue.rem_euclid(1.0) * 6.0;
    let x = 1.0 - (h % 2.0 - 1.0).abs();
    let (r, g, b) = match h as u8 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    scale_f(r, g, b)
}

fn scale_f(r: f32, g: f32, b: f32) -> Rgb {
    (
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
    )
}

fn scale((r, g, b): Rgb, factor: f32) -> Rgb {
    let factor = factor.clamp(0.0, 1.0);
    scale_f(
        f32::from(r) / 255.0 * factor,
        f32::from(g) / 255.0 * factor,
        f32::from(b) / 255.0 * factor,
    )
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let lerp = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    (lerp(a.0, b.0), lerp(a.1, b.1), lerp(a.2, b.2))
}

fn colour_arg(args: &[u8], index: usize) -> Rgb {
    (args[index], args[index + 1], args[index + 2])
}

/// Seconds since the effect started.
fn elapsed(start_ms: u128) -> f32 {
    (get_millis() - start_ms) as f32 / 1000.0
}

/// The distance of a key from the keyboard centre, in keys.
fn centre_offset(row: usize, col: usize) -> (f32, f32) {
    (
        col as f32 - (COLS as f32 - 1.0) / 2.0,
        row as f32 - (ROWS as f32 - 1.0) / 2.0,
    )
}

/// A small xorshift generator; the effects only need visual randomness.
struct Random(u64);

impl Random {
    fn new() -> Self {
        Random(get_millis() as u64 | 1)
    }

    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn no_args(args: &[u8]) -> Option<Vec<u8>> {
    args.is_empty().then(Vec::new)
}

///
/// SPECTRUM CYCLING
/// The whole keyboard fades through all colours
///
pub struct SpectrumCycling {
    kbd: board::KeyboardData,
    args: Vec<u8>,
    start_ms: u128,
}

impl SpectrumCycling {
    fn new(args: &[u8]) -> Option<Self> {
        Some(Self {
            kbd: board::KeyboardData::new(),
            args: no_args(args)?,
            start_ms: get_millis(),
        })
    }

    fn render(&mut self) {
        let (r, g, b) = hue_colour(elapsed(self.start_ms) / 10.0);
        self.kbd.set_kbd_colour(r, g, b);
    }
}
animated_effect!(SpectrumCycling, "Spectrum Cycling");

///
/// WAVE
/// A rainbow moving across the keyboard
///
pub struct Wave {
    kbd: board::KeyboardData,
    args: Vec<u8>,
    start_ms: u128,
}

impl Wave {
    fn new(args: &[u8]) -> Option<Self> {
        Some(Self {
            kbd: board::KeyboardData::new(),
            args: no_args(args)?,
            start_ms: get_millis(),
        })
    }

    fn render(&mut self) {
        let shift = elapsed(self.start_ms) / 4.0;
        for col in 0..COLS {
            let (r, g, b) = hue_colour(col as f32 / COLS as f32 - shift);
            self.kbd.set_col_colour(col, r, g, b);
        }
    }
}
animated_effect!(Wave, "Wave");

///
/// WHEEL
/// A rainbow turning around the keyboard centre
///
pub struct Wheel {
    kbd: board::KeyboardData,
    args: Vec<u8>,
    start_ms: u128,
}

impl Wheel {
    fn new(args: &[u8]) -> Option<Self> {
        Some(Self {
            kbd: board::KeyboardData::new(),
            args: no_args(args)?,
            start_ms: get_millis(),
        })
    }

    fn render(&mut self) {
        let turn = elapsed(self.start_ms) / 3.0;
        for row in 0..ROWS {
            for col in 0..COLS {
                let (x, y) = centre_offset(row, col);
                let colour = hue_colour(y.atan2(x) / TAU - turn);
                self.kbd.set_key_colour(row, col, colour);
            }
        }
    }
}
animated_effect!(Wheel, "Wheel");

///
/// TIDAL
/// Waves of two colours flowing out of the keyboard centre
///
pub struct Tidal {
    kbd: board::KeyboardData,
    args: Vec<u8>,
    start_ms: u128,
}

impl Tidal {
    fn new(args: &[u8]) -> Option<Self> {
        let args: [u8; 6] = args_array(args)?;
        Some(Self {
            kbd: board::KeyboardData::new(),
            args: args.to_vec(),
            start_ms: get_millis(),
        })
    }

    fn render(&mut self) {
        let (first, second) = (colour_arg(&self.args, 0), colour_arg(&self.args, 3));
        let time = elapsed(self.start_ms);
        for row in 0..ROWS {
            for col in 0..COLS {
                let (x, y) = centre_offset(row, col);
                let phase = x.hypot(y) / 5.0 - time / 2.0;
                let t = 0.5 + 0.5 * (phase * TAU).sin();
                self.kbd.set_key_colour(row, col, mix(first, second, t));
            }
        }
    }
}
animated_effect!(Tidal, "Tidal");

///
/// FIRE
/// Flames rising from the bottom row
///
pub struct Fire {
    kbd: board::KeyboardData,
    args: Vec<u8>,
    heat: [[f32; COLS]; ROWS],
    random: Random,
}

impl Fire {
    fn new(args: &[u8]) -> Option<Self> {
        Some(Self {
            kbd: board::KeyboardData::new(),
            args: no_args(args)?,
            heat: [[0.0; COLS]; ROWS],
            random: Random::new(),
        })
    }

    fn render(&mut self) {
        for col in 0..COLS {
            self.heat[ROWS - 1][col] = 0.55 + 0.45 * self.random.next();
        }
        for row in 0..ROWS - 1 {
            for col in 0..COLS {
                let below = &self.heat[row + 1];
                let left = below[col.saturating_sub(1)];
                let right = below[(col + 1).min(COLS - 1)];
                let rising = (left + 2.0 * below[col] + right) / 4.0;
                self.heat[row][col] = rising * (0.62 + 0.3 * self.random.next());
            }
        }
        for row in 0..ROWS {
            for col in 0..COLS {
                let heat = self.heat[row][col];
                let colour = if heat < 0.5 {
                    scale((255, 0, 0), heat * 2.0)
                } else {
                    mix((255, 0, 0), (255, 200, 0), (heat - 0.5) * 2.0)
                };
                self.kbd.set_key_colour(row, col, colour);
            }
        }
    }
}
animated_effect!(Fire, "Fire");

///
/// STARLIGHT
/// Keys light up and fade out at random, in one of two colours
///
pub struct Starlight {
    kbd: board::KeyboardData,
    args: Vec<u8>,
    /// Start time and colour of the star on each key.
    stars: [[Option<(u128, Rgb)>; COLS]; ROWS],
    random: Random,
}

const STAR_MS: u128 = 1600;

impl Starlight {
    fn new(args: &[u8]) -> Option<Self> {
        let args: [u8; 6] = args_array(args)?;
        Some(Self {
            kbd: board::KeyboardData::new(),
            args: args.to_vec(),
            stars: [[None; COLS]; ROWS],
            random: Random::new(),
        })
    }

    fn render(&mut self) {
        let now = get_millis();
        let colours = [colour_arg(&self.args, 0), colour_arg(&self.args, 3)];
        for row in 0..ROWS {
            for col in 0..COLS {
                let star = &mut self.stars[row][col];
                if star.is_some_and(|(start, _)| now - start >= STAR_MS) {
                    *star = None;
                }
                if star.is_none() && self.random.next() < 0.015 {
                    let colour = colours[usize::from(self.random.next() < 0.5)];
                    *star = Some((now, colour));
                }
                let colour = star.map_or((0, 0, 0), |(start, colour)| {
                    let age = (now - start) as f32 / STAR_MS as f32;
                    scale(colour, 1.0 - (2.0 * age - 1.0).abs())
                });
                self.kbd.set_key_colour(row, col, colour);
            }
        }
    }
}
animated_effect!(Starlight, "Starlight");

///
/// REACTIVE
/// Pressed keys light up and fade out
///
pub struct Reactive {
    kbd: board::KeyboardData,
    args: Vec<u8>,
    _listening: keys::Listening,
}

const REACTIVE_MS: f32 = 1000.0;

impl Reactive {
    fn new(args: &[u8]) -> Option<Self> {
        let args: [u8; 3] = args_array(args)?;
        Some(Self {
            kbd: board::KeyboardData::new(),
            args: args.to_vec(),
            _listening: keys::listen(),
        })
    }

    fn render(&mut self) {
        let now = get_millis();
        let colour = colour_arg(&self.args, 0);
        let mut level = [[0.0f32; COLS]; ROWS];
        for press in keys::recent() {
            let fade = 1.0 - (now - press.at_ms) as f32 / REACTIVE_MS;
            level[press.row][press.col] = level[press.row][press.col].max(fade);
        }
        for (row, levels) in level.iter().enumerate() {
            for (col, level) in levels.iter().enumerate() {
                self.kbd.set_key_colour(row, col, scale(colour, *level));
            }
        }
    }
}
animated_effect!(Reactive, "Reactive");

///
/// RIPPLE
/// A ring spreads out from each pressed key
///
pub struct Ripple {
    kbd: board::KeyboardData,
    args: Vec<u8>,
    _listening: keys::Listening,
}

const RIPPLE_KEYS_PER_SECOND: f32 = 12.0;

impl Ripple {
    fn new(args: &[u8]) -> Option<Self> {
        let args: [u8; 3] = args_array(args)?;
        Some(Self {
            kbd: board::KeyboardData::new(),
            args: args.to_vec(),
            _listening: keys::listen(),
        })
    }

    fn render(&mut self) {
        let now = get_millis();
        let colour = colour_arg(&self.args, 0);
        let presses = keys::recent();
        let lifetime = keys::MEMORY_MS as f32 / 1000.0;
        for row in 0..ROWS {
            for col in 0..COLS {
                let level = presses
                    .iter()
                    .map(|press| {
                        let age = (now - press.at_ms) as f32 / 1000.0;
                        let radius = age * RIPPLE_KEYS_PER_SECOND;
                        let distance =
                            (col as f32 - press.col as f32).hypot(row as f32 - press.row as f32);
                        (1.0 - (distance - radius).abs() / 1.2).max(0.0) * (1.0 - age / lifetime)
                    })
                    .fold(0.0f32, f32::max);
                self.kbd.set_key_colour(row, col, scale(colour, level));
            }
        }
    }
}
animated_effect!(Ripple, "Ripple");

///
/// AUDIO METER
/// The sound level of the default output, scrolling across the keyboard as bars
///
pub struct AudioMeter {
    kbd: board::KeyboardData,
    args: Vec<u8>,
    capture: audio::Capture,
    history: [f32; COLS],
}

impl AudioMeter {
    fn new(args: &[u8]) -> Option<Self> {
        Some(Self {
            kbd: board::KeyboardData::new(),
            args: no_args(args)?,
            capture: audio::Capture::start()?,
            history: [0.0; COLS],
        })
    }

    fn render(&mut self) {
        self.history.rotate_left(1);
        // Quiet sound still shows: the level is a square root of the peak.
        self.history[COLS - 1] = self.capture.take_peak().sqrt();
        for (col, level) in self.history.iter().enumerate() {
            let lit = level * ROWS as f32;
            for row in 0..ROWS {
                let height = (ROWS - row) as f32;
                let on = (lit - height + 1.0).clamp(0.0, 1.0);
                // Green at the bottom, through yellow, to red at the top.
                let t = (height - 1.0) / (ROWS as f32 - 1.0);
                let colour = if t < 0.5 {
                    mix((0, 255, 0), (255, 220, 0), t * 2.0)
                } else {
                    mix((255, 220, 0), (255, 0, 0), (t - 0.5) * 2.0)
                };
                self.kbd.set_key_colour(row, col, scale(colour, on));
            }
        }
    }
}
animated_effect!(AudioMeter, "Audio Meter");

mod audio {
    use std::io::Read;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;
    use std::thread;

    /// Records the monitor of the default output with `parec`, keeping the loudest sample.
    pub struct Capture {
        child: Child,
        peak: Arc<AtomicU32>,
    }

    impl Capture {
        pub fn start() -> Option<Self> {
            let mut child = Command::new("parec")
                .args([
                    "--raw",
                    "--format=s16le",
                    "--rate=8000",
                    "--channels=1",
                    "--latency-msec=50",
                    "--device=@DEFAULT_MONITOR@",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|error| log::warn!("Audio meter needs parec: {error}"))
                .ok()?;
            let mut stdout = child.stdout.take()?;
            let peak = Arc::new(AtomicU32::new(0));
            let thread_peak = Arc::clone(&peak);
            thread::spawn(move || {
                let mut buffer = [0u8; 800];
                while let Ok(count @ 1..) = stdout.read(&mut buffer) {
                    let (samples, _) = buffer[..count].as_chunks::<2>();
                    let loudest = samples
                        .iter()
                        .map(|sample| i16::from_le_bytes(*sample).unsigned_abs())
                        .max()
                        .unwrap_or(0);
                    // Non-negative floats keep their order as bits, so fetch_max works.
                    let level = f32::from(loudest) / f32::from(i16::MAX as u16);
                    thread_peak.fetch_max(level.to_bits(), Ordering::Relaxed);
                }
            });
            Some(Self { child, peak })
        }

        /// The loudest level (0 - 1) since the last call.
        pub fn take_peak(&self) -> f32 {
            f32::from_bits(self.peak.swap(0, Ordering::Relaxed)).min(1.0)
        }
    }

    impl Drop for Capture {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
