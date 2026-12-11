//! What one column decode may cost.

use crate::InlineBytes;

/// The work one [`decode_admitted`](super::decode_admitted) may do: how
/// many input bytes it reads, how deeply [`ColumnReader::read`](super::ColumnReader::read)
/// calls nest, and how many collection items it admits in all.
///
/// Every limit is checked before the work it bounds: input past `bytes` is
/// refused unread, a value nested past `depth` is refused before its
/// decoder runs, and a collection whose count would pass `items` is
/// refused before anything is reserved for it. Items count the elements of
/// variable-length collections; a fixed-width array's elements and a
/// big integer's limbs are bounded by their bytes alone. A value beyond
/// the budget is refused, with [`Error::OverBudget`](crate::Error::OverBudget),
/// wherever it is read; [`ColumnWriter`](super::ColumnWriter) refuses to
/// write one beyond [`Self::STORED`]'s depth and items.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecodeBudget {
    bytes: usize,
    depth: u16,
    items: u64,
}

impl DecodeBudget {
    /// The budget of a stored value: every byte
    /// [`encode_column`](super::encode_column) admits, 64 levels of nesting
    /// and 2^20 collection items.
    pub const STORED: Self = Self::new(InlineBytes::MAXIMUM_LENGTH, 64, 1 << 20);

    pub const fn new(bytes: usize, depth: u16, items: u64) -> Self {
        Self {
            bytes,
            depth,
            items,
        }
    }

    pub const fn bytes(self) -> usize {
        self.bytes
    }

    pub const fn depth(self) -> u16 {
        self.depth
    }

    pub const fn items(self) -> u64 {
        self.items
    }
}
