//! Bounded, volatile channels. The byte limit includes the column wire tag.
use worth_value::{
    decode_admitted, encode_column, DecodeBudget, TypeFingerprint, WorthBinaryValue,
};

use crate::Error;

const MAX_COLUMN_BYTES: usize = worth_value::RawBytes::MAXIMUM_LENGTH;

/// One latest report per subject on a branch. Equal sequences compare the
/// complete canonical bytes, independent of Rust type names or equality.
// v2-guard: law-trait
pub trait WorthObservedChannel: WorthBinaryValue + 'static {
    const NAME: &'static str;
    const MAX_ENTRIES: usize;
    const MAX_BYTES: usize;
    const STALE_AFTER_MICROS: u64;

    fn encode_report(&self) -> Result<Vec<u8>, Error> {
        let bytes = encode_column(self)?.into_vec();
        if bytes.len() > Self::MAX_BYTES {
            return Err(Error::invalid(Self::NAME, "report exceeds max_bytes"));
        }
        Ok(bytes)
    }

    fn decode_report(bytes: &[u8]) -> Result<Self, Error> {
        let stored = DecodeBudget::STORED;
        let budget = DecodeBudget::new(
            Self::MAX_BYTES.min(stored.bytes()),
            stored.depth(),
            stored.items(),
        );
        Ok(decode_admitted(bytes, budget)?)
    }
}

/// Canonical identity of the channel, its payload layout and its bounds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObservedChannelDecl {
    name: &'static str,
    fingerprint: TypeFingerprint,
    min_bytes: usize,
    max_entries: usize,
    max_bytes: usize,
    stale_after_micros: u64,
}

impl ObservedChannelDecl {
    pub const fn of<C: WorthObservedChannel>() -> Self {
        Self {
            name: C::NAME,
            fingerprint: C::FINGERPRINT,
            min_bytes: C::MIN_WIRE_BYTES.saturating_add(size_of::<u64>()),
            max_entries: C::MAX_ENTRIES,
            max_bytes: C::MAX_BYTES,
            stale_after_micros: C::STALE_AFTER_MICROS,
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn max_entries(&self) -> usize {
        self.max_entries
    }

    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    pub fn stale_after_micros(&self) -> u64 {
        self.stale_after_micros
    }

    pub(crate) fn validate(&self) -> Result<(), Error> {
        if self.max_entries == 0
            || !(self.min_bytes..=MAX_COLUMN_BYTES).contains(&self.max_bytes)
            || self.max_entries.checked_mul(self.max_bytes).is_none()
            || self.stale_after_micros == 0
            || i64::try_from(self.stale_after_micros).is_err()
        {
            return Err(Error::invalid(
                self.name,
                "invalid channel capacity, encoded width or stale interval",
            ));
        }
        Ok(())
    }
}
