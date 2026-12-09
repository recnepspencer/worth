//! Stateless keyset cursors. A cursor is the last row's sort key and
//! entity, bound to the home, branch, query, parameters, filter and order
//! it was issued for, and authenticated with the home's cursor key
//! (BLAKE3 keyed hash). The home keeps no cursor state: a cursor is
//! refused when forged or altered, or presented for another binding, and
//! every page is disclosed afresh, so a revocation between pages applies
//! to the next page.

use worth_id::EntityId;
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
        let mut hash = blake3::Hasher::new_derive_key("worth.host.cursor.binding.v1");
        for part in parts {
            hash.update(&(part.len() as u64).to_le_bytes());
            hash.update(part);
        }
        Self(*hash.finalize().as_bytes())
    }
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
            bytes.extend_from_slice(&(encoded.as_bytes().len() as u32).to_le_bytes());
            bytes.extend_from_slice(encoded.as_bytes());
        }
    }
    bytes.extend_from_slice(&position.1.to_le_bytes());
    let tag = blake3::keyed_hash(key, &bytes);
    bytes.extend_from_slice(tag.as_bytes());
    Ok(Cursor(bytes.into()))
}

pub(crate) fn verify(
    key: &[u8; 32],
    binding: &Binding,
    cursor: &Cursor,
) -> Result<Position, Error> {
    let refuse = |refusal| Error::Cursor(refusal);
    let bytes = &cursor.0;
    if bytes.len() < 1 + 32 + 1 + EntityId::WIRE_BYTES + TAG || bytes[0] != VERSION {
        return Err(refuse(CursorRefusal::Malformed));
    }
    let (payload, tag) = bytes.split_at(bytes.len() - TAG);
    let tag: [u8; TAG] = tag.try_into().expect("tag length");
    if blake3::keyed_hash(key, payload) != blake3::Hash::from(tag) {
        return Err(refuse(CursorRefusal::Forged));
    }
    if payload[1..33] != binding.0 {
        return Err(refuse(CursorRefusal::Foreign));
    }
    parse(&payload[33..]).ok_or(refuse(CursorRefusal::Malformed))
}

fn parse(mut rest: &[u8]) -> Option<Position> {
    let mut take = |n: usize| -> Option<&[u8]> {
        let (head, tail) = (rest.get(..n)?, rest.get(n..)?);
        rest = tail;
        Some(head)
    };
    let count = take(1)?[0];
    let mut key = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        key.push(match take(1)?[0] {
            0 => {
                let len = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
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
