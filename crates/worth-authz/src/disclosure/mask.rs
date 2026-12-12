//! Per-field influence bits.

use std::fmt;

use worth_id::u32_to_usize;

/// One bit per field of a row: set when the field may influence what the
/// audience observes (its `influence_bit`), clear when it must not.
#[derive(Clone, Default, Eq, Hash, PartialEq)]
pub struct FieldMask {
    first: u64,
    rest: Vec<u64>,
    len: usize,
}

impl FieldMask {
    /// A mask of `len` fields, all clear.
    pub(crate) fn clear(len: usize) -> Self {
        Self {
            first: 0,
            rest: vec![0; len.div_ceil(64).saturating_sub(1)],
            len,
        }
    }

    pub(super) fn set(&mut self, field: usize) {
        debug_assert!(
            field < self.len,
            "field {field} is outside a {}-field mask",
            self.len
        );
        if field < 64 {
            self.first |= 1 << field;
        } else if let Some(word) = self.rest.get_mut(field / 64 - 1) {
            *word |= 1 << (field % 64);
        }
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
        let word = if field < 64 {
            self.first
        } else {
            self.rest.get(field / 64 - 1).copied().unwrap_or_default()
        };
        field < self.len && word & (1 << (field % 64)) != 0
    }

    /// How many fields are set.
    pub fn count(&self) -> usize {
        std::iter::once(&self.first)
            .chain(&self.rest)
            .map(|word| u32_to_usize(word.count_ones()))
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
