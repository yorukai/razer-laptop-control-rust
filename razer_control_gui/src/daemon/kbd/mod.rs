pub mod board;
pub mod effects;
pub mod keys;
use crate::device;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

const ANIMATION_FPS: u64 = 10; // 33 ms ~= 30fps

pub const ANIMATION_SLEEP_MS: u64 = (1000.0 / ANIMATION_FPS as f32) as u64;

pub fn get_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
}

#[derive(Serialize, Deserialize)]
pub struct EffectSave {
    args: Vec<u8>,
    name: String,
}

/// Base effect trait.
/// An effect is a lighting function that is updated 30 times per second
/// in order to create an animation of some description on the laptop's
/// keyboard
pub trait Effect: Send + Sync {
    /// Returns a new instance of an Effect, or `None` if the parameters are invalid
    fn create(args: Vec<u8>) -> Option<Box<dyn Effect>>
    where
        Self: Sized;
    /// Updates the keyboard, returning the current state of the keyboard
    /// Called 30 times per second by the Effect Manager
    fn update(&mut self) -> board::KeyboardData;
    fn save(&mut self) -> EffectSave;
    fn get_state(&mut self) -> Vec<u8>;
}

/// An effect combined with a mask layer.
/// The mask layer tells the Effect Manager to apply the given
/// Effect to. This allows for stacked effects
struct EffectLayer {
    /// Mask for keys
    key_mask: Vec<bool>,
    effect: Box<dyn Effect>,
}

unsafe impl Send for EffectLayer {}
unsafe impl Sync for EffectLayer {}

impl EffectLayer {
    fn new(effect: Box<dyn Effect>, mask: [bool; 90]) -> EffectLayer {
        EffectLayer {
            key_mask: mask.to_vec(),
            effect,
        }
    }

    fn update(&mut self) -> board::KeyboardData {
        self.effect.update()
    }

    fn get_save(&mut self) -> Option<serde_json::Value> {
        match serde_json::to_value(self.effect.save()) {
            Ok(mut x) => {
                let keys = serde_json::to_value(&self.key_mask).unwrap();
                x.as_object_mut()
                    .unwrap()
                    .insert(String::from("key_mask"), keys);
                Some(x)
            }
            Err(_) => None,
        }
    }

    fn from_save(json: serde_json::Value) -> Option<EffectLayer> {
        let parsed = (
            Vec::<bool>::deserialize(&json["key_mask"]),
            String::deserialize(&json["name"]),
            Vec::<u8>::deserialize(&json["args"]),
        );
        let (Ok(key_mask), Ok(name), Ok(args)) = parsed else {
            eprintln!("Missing or invalid data for effect!");
            return None;
        };
        if key_mask.len() != 90 {
            eprintln!(
                "Invalid key count effect. Expected 90, found {}",
                key_mask.len()
            );
            return None;
        }

        let effect = match name.as_str() {
            "Static" => effects::Static::create(args),
            "Wave Gradient" => effects::WaveGradient::create(args),
            "Breathing Single" => effects::BreathSingle::create(args),
            "Static Gradient" => effects::StaticGradient::create(args),
            "Audio Meter" => effects::AudioMeter::create(args),
            "Fire" => effects::Fire::create(args),
            "Reactive" => effects::Reactive::create(args),
            "Ripple" => effects::Ripple::create(args),
            "Spectrum Cycling" => effects::SpectrumCycling::create(args),
            "Starlight" => effects::Starlight::create(args),
            "Tidal" => effects::Tidal::create(args),
            "Wave" => effects::Wave::create(args),
            "Wheel" => effects::Wheel::create(args),
            _ => {
                eprintln!("Effect failed to load. Invalid name: {}", name);
                return None;
            }
        };
        let Some(effect) = effect else {
            eprintln!("Effect failed to load. Invalid parameters for {}", name);
            return None;
        };
        Some(EffectLayer { key_mask, effect })
    }

    pub fn get_state(&mut self) -> Vec<u8> {
        self.effect.get_state()
    }
}
pub struct EffectManager {
    layers: Vec<EffectLayer>,
    last_update_ms: u128,
    render_board: board::KeyboardData,
}

impl EffectManager {
    pub fn new() -> EffectManager {
        EffectManager {
            layers: vec![],
            last_update_ms: get_millis(),
            render_board: board::KeyboardData::new(),
        }
    }

    pub fn push_effect(&mut self, effect: Box<dyn Effect>, mask: [bool; 90]) {
        self.layers.push(EffectLayer::new(effect, mask))
    }

    pub fn pop_effect(&mut self, laptop: &mut device::RazerLaptop) {
        self.layers.pop();
        // If no more layers, erase keyboard rendering and set it to black
        if self.layers.is_empty() {
            self.render_board.set_kbd_colour(0, 0, 0);
            self.render_board.update_kbd(laptop);
            self.render_board.update_custom_mode(laptop);
        }
    }

    pub fn update(&mut self, laptop: &mut device::RazerLaptop) {
        // Do nothing if we have no effects!
        if self.layers.is_empty() {
            return;
        }
        for layer in self.layers.iter_mut() {
            let tmp_board = layer.update();
            for (pos, state) in layer.key_mask.iter().enumerate() {
                if *state {
                    self.render_board.set_key_at(pos, tmp_board.get_key_at(pos))
                }
            }
        }
        // Don't forget to actually render the board
        self.last_update_ms = get_millis();
        self.render_board.update_kbd(laptop);
        self.render_board.update_custom_mode(laptop);
    }

    pub fn save(&mut self) -> serde_json::value::Value {
        let mut save_json = json!({"effects" : []});

        let tmp_saves: Vec<Option<serde_json::Value>> =
            self.layers.iter_mut().map(|l| l.get_save()).collect();

        for save in tmp_saves {
            if let Some(x) = save {
                save_json["effects"].as_array_mut().unwrap().push(x);
            } else {
                eprintln!("Warning, discarding effect!");
            }
        }
        save_json
    }

    pub fn load_from_save(&mut self, json: serde_json::Value) {
        let Some(effects) = json["effects"].as_array() else {
            eprintln!("Invalid json. No effects field!");
            return;
        };
        for e in effects {
            if let Some(x) = EffectLayer::from_save(e.clone()) {
                self.layers.push(x);
            } else {
                eprintln!("Error adding effect");
            }
        }
    }

    pub fn get_map(&mut self, layer_id: i32) -> Vec<u8> {
        if layer_id < 0 {
            // Requesting global layer
            return self.render_board.get_curr_state();
        }
        self.layers
            .get_mut(layer_id as usize)
            .map(|l| l.get_state())
            .unwrap_or_default()
    }
}
