//! Recent key presses as matrix positions, for effects that react to typing.
//! Only the position and time of a press are kept, and only for a moment.

use super::board::{KEYS_PER_ROW, ROWS};
use super::get_millis;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Presses older than this no longer affect any effect.
pub const MEMORY_MS: u128 = 2000;
const MAX_PRESSES: usize = 64;

static PRESSES: Mutex<VecDeque<Press>> = Mutex::new(VecDeque::new());
static LISTENERS: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy)]
pub struct Press {
    pub at_ms: u128,
    pub row: usize,
    pub col: usize,
}

/// Key presses are collected while at least one of these exists.
pub struct Listening(());

pub fn listen() -> Listening {
    LISTENERS.fetch_add(1, Ordering::Relaxed);
    Listening(())
}

impl Drop for Listening {
    fn drop(&mut self) {
        if LISTENERS.fetch_sub(1, Ordering::Relaxed) == 1 {
            if let Ok(mut presses) = PRESSES.lock() {
                presses.clear();
            }
        }
    }
}

pub fn wanted() -> bool {
    LISTENERS.load(Ordering::Relaxed) > 0
}

/// Records a key press given as an evdev key code.
pub fn key_pressed(code: u16) {
    if !wanted() {
        return;
    }
    let Some((row, col)) = position(code) else {
        return;
    };
    let Ok(mut presses) = PRESSES.lock() else {
        return;
    };
    let now = get_millis();
    presses.push_back(Press {
        at_ms: now,
        row,
        col,
    });
    while presses
        .front()
        .is_some_and(|press| now - press.at_ms > MEMORY_MS)
        || presses.len() > MAX_PRESSES
    {
        presses.pop_front();
    }
}

pub fn recent() -> Vec<Press> {
    PRESSES
        .lock()
        .map(|presses| presses.iter().copied().collect())
        .unwrap_or_default()
}

/// The approximate matrix position of a key on the Blade layout.
fn position(code: u16) -> Option<(usize, usize)> {
    let (row, col) = match code {
        1 => (0, 1),                                // Esc
        59..=68 => (0, usize::from(code - 59) + 2), // F1 - F10
        87 => (0, 12),                              // F11
        88 => (0, 13),                              // F12
        111 => (0, 14),                             // Delete
        41 => (1, 1),                               // `
        2..=11 => (1, usize::from(code - 2) + 2),   // 1 - 0
        12 => (1, 12),                              // -
        13 => (1, 13),                              // =
        14 => (1, 14),                              // Backspace
        15 => (2, 1),                               // Tab
        16..=25 => (2, usize::from(code - 16) + 2), // Q - P
        26 => (2, 12),                              // [
        27 => (2, 13),                              // ]
        43 => (2, 14),                              // \
        58 => (3, 1),                               // Caps Lock
        30..=38 => (3, usize::from(code - 30) + 2), // A - L
        39 => (3, 11),                              // ;
        40 => (3, 12),                              // '
        28 => (3, 14),                              // Enter
        42 => (4, 1),                               // Left Shift
        44..=50 => (4, usize::from(code - 44) + 3), // Z - M
        51 => (4, 10),                              // ,
        52 => (4, 11),                              // .
        53 => (4, 12),                              // /
        54 => (4, 14),                              // Right Shift
        103 => (4, 13),                             // Up
        29 => (5, 1),                               // Left Ctrl
        125 => (5, 3),                              // Left Meta
        56 => (5, 4),                               // Left Alt
        57 => (5, 7),                               // Space
        100 => (5, 9),                              // Right Alt
        97 => (5, 10),                              // Right Ctrl
        105 => (5, 12),                             // Left
        108 => (5, 13),                             // Down
        106 => (5, 14),                             // Right
        _ => return None,
    };
    (row < ROWS && col < KEYS_PER_ROW).then_some((row, col))
}
