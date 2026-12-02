//! Portable history reference value. Decoding grants no history access.

use std::{fmt, str::FromStr};

const PREFIX: &str = "wh1_";

#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct HistoryRefValue([u8; 32]);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidHistoryRefValue;

impl std::error::Error for InvalidHistoryRefValue {}

impl HistoryRefValue {
    #[doc(hidden)]
    pub const fn from_opaque_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    #[doc(hidden)]
    pub const fn opaque_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for HistoryRefValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(PREFIX)?;
        for byte in self.0 {
            write!(formatter, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for HistoryRefValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl FromStr for HistoryRefValue {
    type Err = InvalidHistoryRefValue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let hex = value.strip_prefix(PREFIX).ok_or(InvalidHistoryRefValue)?;
        if hex.len() != 64 {
            return Err(InvalidHistoryRefValue);
        }
        let mut bytes = [0; 32];
        for (entry, pair) in bytes.iter_mut().zip(hex.as_bytes().chunks_exact(2)) {
            *entry = digit(pair[0])? << 4 | digit(pair[1])?;
        }
        Ok(Self(bytes))
    }
}

impl fmt::Display for InvalidHistoryRefValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("invalid history reference")
    }
}

impl serde::Serialize for HistoryRefValue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for HistoryRefValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = <String as serde::Deserialize>::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

fn digit(byte: u8) -> Result<u8, InvalidHistoryRefValue> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(InvalidHistoryRefValue),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_history_reference_is_canonical_and_round_trips() {
        let value = HistoryRefValue::from_opaque_bytes([0xab; 32]);
        let text = value.to_string();
        assert_eq!(text, format!("wh1_{}", "ab".repeat(32)));
        assert_eq!(text.parse::<HistoryRefValue>().unwrap(), value);
        for invalid in [
            "wh2_ab".to_owned(),
            "wh1_ab".to_owned(),
            format!("wh1_{}", "aB".repeat(32)),
        ] {
            assert!(invalid.parse::<HistoryRefValue>().is_err());
        }
    }
}
