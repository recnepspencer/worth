//! Stateless keyset cursors. A cursor is the last row's sort key and
//! entity, bound to the home, branch, query, parameters, filter and order
//! it was issued for, and authenticated with the home's cursor key (a
//! SHA-256 tag over the key and the payload, domain-separated by
//! `worth_id::derive`). The home keeps no cursor state: a cursor is
//! refused when forged or altered, or presented for another binding, and
//! every page is disclosed afresh, so a revocation between pages applies
//! to the next page.

use worth_id::{derive, Derivation, Domain, EntityId};
use worth_value::{decode_column, encode_column, Value};

use super::order::{KeySlot, Position};
use crate::{CursorRefusal, Error};

const VERSION: u8 = 1;
const TAG: usize = 32;

/// An opaque continuation token for the next page of a query.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cursor(Box<[u8]>);

impl Cursor {
    /// The token's bytes, to hand to a client.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// A token handed back by a client; it is verified when used.
    pub fn from_bytes(bytes: impl Into<Box<[u8]>>) -> Self {
        Self(bytes.into())
    }
}

/// What one cursor is bound to.
pub(crate) struct Binding(pub(crate) [u8; 32]);

impl Binding {
    pub(crate) fn new(parts: &[&[u8]]) -> Self {
        let binding = Derivation::new(Domain::Cursor).framed(b"binding");
        Self(
            parts
                .iter()
                .fold(binding, |hash, part| hash.framed(part))
                .finish(),
        )
    }
}

/// The authentication tag of `payload` under the home's cursor `key`.
/// Every field is length-framed, the payload last, so no extension of a
/// tagged payload parses as another framed message: the tag cannot be
/// extended without the key.
fn tag(key: &[u8; 32], payload: &[u8]) -> [u8; 32] {
    derive(Domain::Cursor, &[b"tag", key, payload])
}

/// Compares two tags in time independent of where they differ.
fn same_tag(left: &[u8; 32], right: &[u8; 32]) -> bool {
    left.iter()
        .zip(right)
        .fold(0u8, |differs, (a, b)| differs | (a ^ b))
        == 0
}

pub(crate) fn issue(
    key: &[u8; 32],
    binding: &Binding,
    position: &Position,
) -> Result<Cursor, Error> {
    let mut bytes = vec![VERSION];
    bytes.extend_from_slice(&binding.0);
    bytes.push(
        u8::try_from(position.0.len())
            .map_err(|_| Error::unsupported("order", "a query orders by at most 255 fields"))?,
    );
    for slot in &position.0 {
        bytes.push(slot.rank());
        if let KeySlot::Value(value) = slot {
            let encoded = encode_column(value)?;
            let length = u32::try_from(encoded.as_bytes().len())
                .map_err(|_| Error::unsupported("order", "a cursor key value is under 4 GiB"))?;
            bytes.extend_from_slice(&length.to_le_bytes());
            bytes.extend_from_slice(encoded.as_bytes());
        }
    }
    bytes.extend_from_slice(&position.1.to_le_bytes());
    let tag = tag(key, &bytes);
    bytes.extend_from_slice(&tag);
    Ok(Cursor(bytes.into()))
}

pub(crate) fn verify(
    key: &[u8; 32],
    binding: &Binding,
    cursor: &Cursor,
) -> Result<Position, Error> {
    let refuse = |refusal| Error::Cursor(refusal);
    let bytes = &cursor.0;
    let framed = (bytes.len() >= 1 + 32 + 1 + EntityId::WIRE_BYTES + TAG)
        .then(|| bytes.split_last_chunk::<TAG>())
        .flatten();
    let Some((payload, tag)) = framed else {
        return Err(refuse(CursorRefusal::Malformed));
    };
    let Some((&VERSION, body)) = payload.split_first() else {
        return Err(refuse(CursorRefusal::Malformed));
    };
    if !same_tag(&self::tag(key, payload), tag) {
        return Err(refuse(CursorRefusal::Forged));
    }
    let Some((bound, rest)) = body.split_first_chunk::<32>() else {
        return Err(refuse(CursorRefusal::Malformed));
    };
    if *bound != binding.0 {
        return Err(refuse(CursorRefusal::Foreign));
    }
    parse(rest).ok_or(refuse(CursorRefusal::Malformed))
}

fn parse(mut rest: &[u8]) -> Option<Position> {
    let mut take = |n: usize| -> Option<&[u8]> {
        let (head, tail) = (rest.get(..n)?, rest.get(n..)?);
        rest = tail;
        Some(head)
    };
    let count = take(1)?.first().copied()?;
    let mut key = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        key.push(match take(1)?.first().copied()? {
            0 => {
                let len = usize::try_from(u32::from_le_bytes(take(4)?.try_into().ok()?)).ok()?;
                KeySlot::Value(decode_column::<Value>(take(len)?).ok()?)
            }
            1 => KeySlot::Redacted,
            2 => KeySlot::Withheld,
            3 => KeySlot::Absent,
            _ => return None,
        });
    }
    let entity = EntityId::from_le_bytes(take(EntityId::WIRE_BYTES)?.try_into().ok()?);
    rest.is_empty().then_some((key, entity))
}
