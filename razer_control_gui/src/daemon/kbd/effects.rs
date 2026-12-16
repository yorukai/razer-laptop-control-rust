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
#[derive(Clone)]
pub struct BreathSingle {
    /// Colour, duration, and optionally a second colour and a mode (0 one colour, 1 two, 2 random).
    args: Vec<u8>,
    kbd: board::KeyboardData,
    step_duration_ms: u128,
    static_start_ms: u128,
    curr_step: u8, // Step 0 = Off, 1 = increasing, 2 = On, 3 = decreasing
    cycle: u32,
    random: Random,
    target_colour: board::AnimatorKeyColour,
    current_colour: board::AnimatorKeyColour,
    animator_step_colour: board::AnimatorKeyColour,
}

impl BreathSingle {
    /// Picks the colour of the breath that starts now.
    fn start_cycle(&mut self) {
        let mode = self.args.get(7).copied().unwrap_or(0);
        let (r, g, b) = match mode {
            2 => hue_colour(self.random.next()),
            1 if self.cycle % 2 == 1 => colour_arg(&self.args, 4),
            _ => colour_arg(&self.args, 0),
        };
        let steps = self.step_duration_ms as f32 / ANIMATION_SLEEP_MS as f32;
        self.target_colour = board::AnimatorKeyColour::new_u(r, g, b);
        self.animator_step_colour = board::AnimatorKeyColour::new_f(
            f32::from(r) / steps,
            f32::from(g) / steps,
            f32::from(b) / steps,
        );
    }
}

impl Effect for BreathSingle {
    fn create(args: Vec<u8>) -> Option<Box<dyn Effect>> {
        if args.len() != 4 && args.len() != 8 {
            return None;
        }
        // A zero duration would divide by zero below and stall the animation.
        if args[3] == 0 {
            return None;
        }
        let mut k = board::KeyboardData::new();
        let cycle_duration_ms = args[3] as f32 * 100.0;
        k.set_kbd_colour(0, 0, 0); // Sets all keyboard lights off initially
        let mut effect = BreathSingle {
            args,
            kbd: k,
            step_duration_ms: cycle_duration_ms as u128,
            static_start_ms: get_millis(),
            curr_step: 0,
            cycle: 0,
            random: Random::new(),
            target_colour: board::AnimatorKeyColour::new_u(0, 0, 0),
            current_colour: board::AnimatorKeyColour::new_u(0, 0, 0),
            animator_step_colour: board::AnimatorKeyColour::new_u(0, 0, 0),
        };
        effect.start_cycle();
        Some(Box::new(effect))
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
                    self.cycle = self.cycle.wrapping_add(1);
                    self.start_cycle();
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
            args: self.args.clone(),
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
#[derive(Clone, Copy)]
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

/// No arguments, or one direction flag (0 or 1); older saves have none.
fn direction_args(args: &[u8]) -> Option<(Vec<u8>, bool)> {
    match args {
        [] => Some((Vec::new(), false)),
        [flag @ (0 | 1)] => Some((args.to_vec(), *flag == 1)),
        _ => None,
    }
}

/// A colour for the n-th step of a random sequence, spread evenly around the hues.
fn random_hue(n: f32) -> Rgb {
    hue_colour(n * 0.618_034)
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
    reverse: bool,
    start_ms: u128,
}

impl Wave {
    fn new(args: &[u8]) -> Option<Self> {
        let (args, reverse) = direction_args(args)?;
        Some(Self {
            kbd: board::KeyboardData::new(),
            args,
            reverse,
            start_ms: get_millis(),
        })
    }

    fn render(&mut self) {
        let shift = elapsed(self.start_ms) / if self.reverse { -4.0 } else { 4.0 };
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
    counter_clockwise: bool,
    start_ms: u128,
}

impl Wheel {
    fn new(args: &[u8]) -> Option<Self> {
        let (args, counter_clockwise) = direction_args(args)?;
        Some(Self {
            kbd: board::KeyboardData::new(),
            args,
            counter_clockwise,
            start_ms: get_millis(),
        })
    }

    fn render(&mut self) {
        let turn = elapsed(self.start_ms) / if self.counter_clockwise { -3.0 } else { 3.0 };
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
    /// Two colours, then optionally a random-colours flag and a direction (1 = outside in).
    args: Vec<u8>,
    start_ms: u128,
}

impl Tidal {
    fn new(args: &[u8]) -> Option<Self> {
        if args.len() != 6 && args.len() != 8 {
            return None;
        }
        Some(Self {
            kbd: board::KeyboardData::new(),
            args: args.to_vec(),
            start_ms: get_millis(),
        })
    }

    fn render(&mut self) {
        let (first, second) = (colour_arg(&self.args, 0), colour_arg(&self.args, 3));
        let random = self.args.get(6) == Some(&1);
        let inward = self.args.get(7) == Some(&1);
        let time = elapsed(self.start_ms);
        for row in 0..ROWS {
            for col in 0..COLS {
                let (x, y) = centre_offset(row, col);
                let phase = x.hypot(y) / 5.0 - if inward { -time } else { time } / 2.0;
                let t = 0.5 + 0.5 * (phase * TAU).sin();
                let (first, second) = if random {
                    let wave = phase.floor();
                    (random_hue(wave), random_hue(wave + 0.5))
                } else {
                    (first, second)
                };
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
    duration_ms: u128,
}

const STAR_MS: u128 = 1600;

impl Starlight {
    /// Two colours, then optionally a random-colours flag and a duration in 0.1 s.
    fn new(args: &[u8]) -> Option<Self> {
        if args.len() != 6 && args.len() != 8 {
            return None;
        }
        let duration_ms = match args.get(7) {
            Some(0) => return None,
            Some(tenths) => u128::from(*tenths) * 100,
            None => STAR_MS,
        };
        Some(Self {
            kbd: board::KeyboardData::new(),
            args: args.to_vec(),
            duration_ms,
            stars: [[None; COLS]; ROWS],
            random: Random::new(),
        })
    }

    fn render(&mut self) {
        let now = get_millis();
        let duration_ms = self.duration_ms;
        let colours = [colour_arg(&self.args, 0), colour_arg(&self.args, 3)];
        for row in 0..ROWS {
            for col in 0..COLS {
                let star = &mut self.stars[row][col];
                if star.is_some_and(|(start, _)| now - start >= duration_ms) {
                    *star = None;
                }
                if star.is_none() && self.random.next() < 0.015 {
                    let colour = if self.args.get(6) == Some(&1) {
                        hue_colour(self.random.next())
                    } else {
                        colours[usize::from(self.random.next() < 0.5)]
                    };
                    *star = Some((now, colour));
                }
                let colour = star.map_or((0, 0, 0), |(start, colour)| {
                    let age = (now - start) as f32 / duration_ms as f32;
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
    fade_ms: f32,
    _listening: keys::Listening,
}

const REACTIVE_MS: f32 = 1000.0;

impl Reactive {
    /// A colour, then optionally the fade duration in 0.1 s.
    fn new(args: &[u8]) -> Option<Self> {
        let fade_ms = match args {
            [_, _, _] => REACTIVE_MS,
            [_, _, _, 0] => return None,
            [_, _, _, tenths] => f32::from(*tenths) * 100.0,
            _ => return None,
        };
        Some(Self {
            kbd: board::KeyboardData::new(),
            args: args.to_vec(),
            fade_ms,
            _listening: keys::listen(),
        })
    }

    fn render(&mut self) {
        let now = get_millis();
        let colour = colour_arg(&self.args, 0);
        let mut level = [[0.0f32; COLS]; ROWS];
        for press in keys::recent() {
            let fade = 1.0 - (now - press.at_ms) as f32 / self.fade_ms;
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
/// An equalizer of the default output: one frequency band per column, bass on the left
///
pub struct AudioMeter {
    kbd: board::KeyboardData,
    args: Vec<u8>,
    capture: audio::Capture,
    /// The shown level (0 - 1) of each band, which falls back slowly.
    levels: [f32; COLS],
}

/// The lowest and highest band centre in Hz; the bands are spaced evenly in octaves.
const METER_LOW_HZ: f32 = 50.0;
const METER_HIGH_HZ: f32 = 7000.0;
/// The quietest level that still lights a key, and the level that fills a column, in dB.
const METER_FLOOR_DB: f32 = -60.0;
const METER_CEILING_DB: f32 = -10.0;
/// How much a bar falls per frame, so it does not flicker.
const METER_FALL: f32 = 0.12;

impl AudioMeter {
    fn new(args: &[u8]) -> Option<Self> {
        Some(Self {
            kbd: board::KeyboardData::new(),
            args: no_args(args)?,
            capture: audio::Capture::start()?,
            levels: [0.0; COLS],
        })
    }

    fn render(&mut self) {
        let amplitudes = band_amplitudes(&self.capture.recent());
        for (shown, amplitude) in self.levels.iter_mut().zip(amplitudes) {
            // Wider bands collect more bins, which evens out music's weaker treble.
            let db = 20.0 * amplitude.max(1e-6).log10();
            let level =
                ((db - METER_FLOOR_DB) / (METER_CEILING_DB - METER_FLOOR_DB)).clamp(0.0, 1.0);
            *shown = level.max(*shown - METER_FALL);
        }
        for (col, level) in self.levels.iter().enumerate() {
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

/// The amplitude (0 - 1) of each column's frequency band. The bands are spaced evenly in
/// octaves; each covers the bins up to the midpoints to its neighbours.
fn band_amplitudes(samples: &[f32]) -> [f32; COLS] {
    let mut bands = [0.0; COLS];
    let count = samples.len();
    if count < 2 || !count.is_power_of_two() {
        return bands;
    }
    let mut re: Vec<f32> = samples
        .iter()
        .enumerate()
        .map(|(index, sample)| {
            sample * (0.5 - 0.5 * (TAU * index as f32 / (count - 1) as f32).cos())
        })
        .collect();
    let mut im = vec![0.0; count];
    fft(&mut re, &mut im);
    let bin_hz = audio::RATE as f32 / count as f32;
    let centre =
        |col: f32| METER_LOW_HZ * (METER_HIGH_HZ / METER_LOW_HZ).powf(col / (COLS as f32 - 1.0));
    for (col, band) in bands.iter_mut().enumerate() {
        let low = centre(col as f32 - 0.5) / bin_hz;
        let high = centre(col as f32 + 0.5) / bin_hz;
        let first = (low.ceil() as usize).max(1);
        let last = (high.floor() as usize).clamp(first, count / 2 - 1);
        let power: f32 = (first..=last)
            .map(|bin| re[bin] * re[bin] + im[bin] * im[bin])
            .sum();
        // A full-scale sine reaches N / 4 through the Hann window.
        *band = power.sqrt() / (count as f32 / 4.0);
    }
    bands
}

/// An in-place radix-2 FFT; the length must be a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let count = re.len();
    let mut j = 0;
    for i in 1..count {
        let mut bit = count >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut length = 2;
    while length <= count {
        let angle = -TAU / length as f32;
        for start in (0..count).step_by(length) {
            for k in 0..length / 2 {
                let (sin, cos) = (angle * k as f32).sin_cos();
                let (a, b) = (start + k, start + k + length / 2);
                let (tr, ti) = (re[b] * cos - im[b] * sin, re[b] * sin + im[b] * cos);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        length <<= 1;
    }
}

mod audio {
    use std::collections::VecDeque;
    use std::io::Read;
    use std::process::{Child, Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::thread;

    pub const RATE: u32 = 16000;
    /// The samples analysed per frame: 64 ms, enough to tell 50 Hz from 70 Hz.
    const WINDOW: usize = 1024;

    /// Records the monitor of the default output with `parec`, keeping the latest samples.
    pub struct Capture {
        child: Child,
        samples: Arc<Mutex<VecDeque<f32>>>,
    }

    impl Capture {
        pub fn start() -> Option<Self> {
            let mut child = Command::new("parec")
                .args([
                    "--raw",
                    "--format=s16le",
                    &format!("--rate={RATE}"),
                    "--channels=1",
                    "--latency-msec=30",
                    "--device=@DEFAULT_MONITOR@",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|error| log::warn!("Audio meter needs parec: {error}"))
                .ok()?;
            let mut stdout = child.stdout.take()?;
            let samples = Arc::new(Mutex::new(VecDeque::with_capacity(WINDOW)));
            let thread_samples = Arc::clone(&samples);
            thread::spawn(move || {
                // Whole blocks keep the 2-byte samples aligned.
                let mut buffer = [0u8; 512];
                while stdout.read_exact(&mut buffer).is_ok() {
                    let Ok(mut recent) = thread_samples.lock() else {
                        return;
                    };
                    for sample in buffer.as_chunks::<2>().0 {
                        if recent.len() == WINDOW {
                            recent.pop_front();
                        }
                        recent.push_back(f32::from(i16::from_le_bytes(*sample)) / 32768.0);
                    }
                }
            });
            Some(Self { child, samples })
        }

        /// The latest samples (-1 - 1), oldest first.
        pub fn recent(&self) -> Vec<f32> {
            self.samples
                .lock()
                .map(|recent| recent.iter().copied().collect())
                .unwrap_or_default()
        }
    }

    impl Drop for Capture {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
