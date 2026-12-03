//! The binary encoding used on the daemon socket and for HID reports.
//! The legacy configuration keeps the byte layout of bincode 1.x.

use bincode_next::config::legacy;

pub fn serialize<T: serde::Serialize>(
    value: &T,
) -> Result<Vec<u8>, bincode_next::error::EncodeError> {
    bincode_next::serde::encode_to_vec(value, legacy())
}

pub fn deserialize<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
) -> Result<T, bincode_next::error::DecodeError> {
    bincode_next::serde::decode_from_slice(bytes, legacy()).map(|(value, _)| value)
}
