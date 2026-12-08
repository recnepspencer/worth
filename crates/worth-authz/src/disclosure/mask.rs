//! Per-field influence bits.

use std::fmt;

/// One bit per field of a row: set when the field may influence what the
/// audience observes (its `influence_bit`), clear when it must not.
#[derive(Clone, Default, Eq, Hash, PartialEq)]
pub struct FieldMask {
    words: Vec<u64>,
    len: usize,
}

impl FieldMask {
    /// A mask of `len` fields, all clear.
    pub(crate) fn clear(len: usize) -> Self {
        Self {
            words: vec![0; len.div_ceil(64)],
            len,
        }
    }

    pub(crate) fn set(&mut self, field: usize) {
        debug_assert!(
            field < self.len,
            "field {field} is outside a {}-field mask",
            self.len
        );
        self.words[field / 64] |= 1 << (field % 64);
    }

    /// The fields this mask covers.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Whether `field` may influence the audience's observations. A field
    /// outside the mask never does.
    pub fn influence_bit(&self, field: usize) -> bool {
        field < self.len && self.words[field / 64] & (1 << (field % 64)) != 0
    }

    /// How many fields are set.
    pub fn count(&self) -> usize {
        self.words
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum()
    }

    /// The set fields, ascending.
    pub fn fields(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.len).filter(|&field| self.influence_bit(field))
    }
}

impl fmt::Debug for FieldMask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.fields()).finish()
    }
}
