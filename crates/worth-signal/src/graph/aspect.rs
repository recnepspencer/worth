//! Interned schema aspects: each distinct [`SchemaAspectId`] a graph sees is
//! given one bit, so "which aspects did this read consume" and "which aspects
//! did this write touch" are single-word masks whose intersection decides
//! invalidation.

use std::collections::BTreeMap;

use worth_id::SchemaAspectId;

use crate::Error;

/// A set of interned aspects. [`AspectMask::ALL`] stands for every aspect,
/// including ones not interned yet: a whole-row read or write.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct AspectMask(u128);

impl AspectMask {
    pub const EMPTY: Self = Self(0);
    pub const ALL: Self = Self(u128::MAX);

    /// Both masks' aspects.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether the masks share an aspect.
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub(crate) const fn from_bit(bit: u8) -> Self {
        Self(1u128 << bit)
    }

    pub(crate) const fn bits(self) -> u128 {
        self.0
    }

    /// The interned bit positions in this mask, lowest first.
    pub(crate) fn positions(self) -> impl Iterator<Item = u8> {
        let mut rest = self.0;
        std::iter::from_fn(move || {
            let bit = rest.trailing_zeros();
            rest &= rest.wrapping_sub(1);
            // A set bit's position is below 128 and fits a `u8`; 128 means
            // no bit is left.
            u8::try_from(bit).ok().filter(|_| bit < u128::BITS)
        })
    }
}

/// The bit each aspect is interned at.
#[derive(Clone, Debug, Default)]
pub(crate) struct AspectInterner {
    bits: BTreeMap<SchemaAspectId, u8>,
}

impl AspectInterner {
    /// How many distinct aspects one graph interns.
    pub(crate) const CAPACITY: u8 = 128;

    /// The one-aspect mask of `aspect`, if it is interned.
    pub(crate) fn get(&self, aspect: SchemaAspectId) -> Option<AspectMask> {
        self.bits.get(&aspect).map(|bit| AspectMask::from_bit(*bit))
    }

    /// The one-aspect mask of `aspect`, interning it on first sight.
    pub(crate) fn intern<E>(&mut self, aspect: SchemaAspectId) -> Result<AspectMask, Error<E>> {
        let next = self.bits.len();
        let bit = match self.bits.get(&aspect) {
            Some(bit) => *bit,
            None if next < usize::from(Self::CAPACITY)
                && let Ok(bit) = u8::try_from(next) =>
            {
                self.bits.insert(aspect, bit);
                bit
            }
            None => {
                return Err(Error::AspectLimit {
                    limit: Self::CAPACITY,
                })
            }
        };
        Ok(AspectMask::from_bit(bit))
    }
}
