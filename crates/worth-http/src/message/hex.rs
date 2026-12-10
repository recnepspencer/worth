//! Ids and digests on the wire: lowercase hex. An entity id is the hex of
//! its 16 little-endian wire bytes, so a path names a row without any
//! table or slot arithmetic.

use worth_query_host::EntityId;

const DIGITS: &[u8; 16] = b"0123456789abcdef";

/// `bytes` as lowercase hex.
pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        for nibble in [byte >> 4, byte & 0x0f] {
            out.push(
                DIGITS
                    .get(usize::from(nibble))
                    .map_or('0', |d| char::from(*d)),
            );
        }
    }
    out
}

/// The `N` bytes hex `text` spells; `None` unless it is exactly `2 * N`
/// hex digits.
pub(crate) fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let mut out = [0u8; N];
    let mut digits = text.bytes();
    for byte in &mut out {
        let high = char::from(digits.next()?).to_digit(16)?;
        let low = char::from(digits.next()?).to_digit(16)?;
        *byte = u8::try_from(high * 16 + low).ok()?;
    }
    digits.next().is_none().then_some(out)
}

/// The wire text of `entity`: 32 lowercase hex digits.
pub fn entity_hex(entity: EntityId) -> String {
    hex(&entity.to_le_bytes())
}

/// The entity `text` names, as [`entity_hex`] writes it.
pub fn parse_entity_hex(text: &str) -> Option<EntityId> {
    unhex::<{ EntityId::WIRE_BYTES }>(text).map(EntityId::from_le_bytes)
}
