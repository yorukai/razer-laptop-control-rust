//! The binary encodings used by the project.
//!
//! The daemon socket uses the standard bincode configuration. HID reports need a fixed layout,
//! so they use fixed-width integers.

use bincode_next::config::{self, Configuration, Fixint, LittleEndian};
use bincode_next::error::{DecodeError, EncodeError};

fn hid() -> Configuration<LittleEndian, Fixint> {
    config::standard().with_fixed_int_encoding()
}

pub fn serialize<T: serde::Serialize>(value: &T) -> Result<Vec<u8>, EncodeError> {
    bincode_next::serde::encode_to_vec(value, config::standard())
}

pub fn deserialize<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, DecodeError> {
    bincode_next::serde::decode_from_slice(bytes, config::standard()).map(|(value, _)| value)
}

pub fn serialize_hid<T: serde::Serialize>(value: &T) -> Result<Vec<u8>, EncodeError> {
    bincode_next::serde::encode_to_vec(value, hid())
}

pub fn deserialize_hid<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, DecodeError> {
    bincode_next::serde::decode_from_slice(bytes, hid()).map(|(value, _)| value)
}
