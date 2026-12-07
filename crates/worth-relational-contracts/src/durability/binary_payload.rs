//! Opaque byte payloads inside durable artifacts, encoded as binary strings.
//!
//! Serde derives `Vec<u8>` as a sequence of integers, which MessagePack then
//! writes as one to two bytes and one visitor call per payload byte. A field
//! marked `#[serde(with = "binary_payload")]` (or `binary_payload::pages` for
//! a list of payloads) is written as one length-prefixed binary string
//! instead. Decoding accepts only that binary form: an integer sequence is a
//! retired development encoding and refuses rather than being reinterpreted.
use serde::de::{Deserializer, Error, SeqAccess, Visitor};
use serde::ser::Serializer;
use std::fmt;

pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_bytes(bytes)
}

pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
    deserializer.deserialize_byte_buf(BinaryPayload)
}

/// A list of payloads, each one binary string, in order.
pub mod pages {
    use super::{BinaryPage, PageList};
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(pages: &[Vec<u8>], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(pages.iter().map(|page| BinaryPage(page)))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<Vec<u8>>, D::Error> {
        deserializer.deserialize_seq(PageList)
    }
}

struct BinaryPayload;

impl<'de> Visitor<'de> for BinaryPayload {
    type Value = Vec<u8>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a binary payload")
    }

    fn visit_bytes<E: Error>(self, bytes: &[u8]) -> Result<Vec<u8>, E> {
        Ok(bytes.to_vec())
    }

    fn visit_byte_buf<E: Error>(self, bytes: Vec<u8>) -> Result<Vec<u8>, E> {
        Ok(bytes)
    }
}

struct BinaryPage<'page>(&'page [u8]);

impl serde::Serialize for BinaryPage<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(self.0)
    }
}

struct OwnedPage(Vec<u8>);

impl<'de> serde::Deserialize<'de> for OwnedPage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserialize(deserializer).map(Self)
    }
}

struct PageList;

/// The most pages reserved from an untrusted length hint before any arrives.
const RESERVED_PAGE_HINT: usize = 4096;

impl<'de> Visitor<'de> for PageList {
    type Value = Vec<Vec<u8>>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a list of binary payloads")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut pages: A) -> Result<Vec<Vec<u8>>, A::Error> {
        let mut decoded =
            Vec::with_capacity(pages.size_hint().unwrap_or(0).min(RESERVED_PAGE_HINT));
        while let Some(OwnedPage(page)) = pages.next_element()? {
            decoded.push(page);
        }
        Ok(decoded)
    }
}

#[cfg(test)]
mod tests;
