use super::{EntityId, Fact, FieldKey};

/// Wire10 contains scalar AspectValue only. Decoded strings together occupy at
/// most the source bytes; serde's growing unescape scratch is below twice that.
/// A locator field uses >=9 wire bytes and one exact FieldKey slot; indexed
/// definitions clone that locator once. An endpoint uses >=16 wire bytes and
/// one temporary EntityId slot (its retained native array has separate funding).
/// Include both Vec and Arc inline Fact payloads while their move overlaps.
pub(super) fn parse_quote(length: usize, count: usize) -> Option<usize> {
    length
        .checked_mul(3)?
        .checked_add((length / 9).checked_mul(2 * std::mem::size_of::<FieldKey>())?)?
        .checked_add((length / 16).checked_mul(std::mem::size_of::<EntityId>())?)?
        .checked_add(count.checked_mul(2 * std::mem::size_of::<Fact>())?)
}
