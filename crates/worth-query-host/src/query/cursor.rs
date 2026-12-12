//! Stateless keyset cursors. A cursor is the last row's sort key and
//! entity, bound to the home, branch, query, parameters, filter and order
//! it was issued for, and authenticated with the home's cursor key (a
//! SHA-256 tag over the key and the payload, domain-separated by
//! `worth_id::derive`). The home keeps no cursor state: a cursor is
//! refused when forged or altered, or presented for another binding, and
//! every page is disclosed afresh, so a revocation between pages applies
//! to the next page.

use worth_authz::{PageCursor, RowOrder};
use worth_id::{derive, Derivation, Domain};

use crate::{CursorRefusal, Error};

/// Names the order positions are taken in. Version 2 also placed a row by
/// its disclosure scope, so its positions name no place in this order: one
/// handed back is refused, and the query restarts from its first page.
const VERSION: u8 = 3;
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
pub(super) struct Binding(pub(crate) [u8; 32]);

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

pub(super) fn issue(
    key: &[u8; 32],
    binding: &Binding,
    position: &PageCursor,
) -> Result<Cursor, Error> {
    let mut bytes = vec![VERSION];
    bytes.extend_from_slice(&binding.0);
    bytes.extend_from_slice(&position.to_bytes()?);
    let tag = tag(key, &bytes);
    bytes.extend_from_slice(&tag);
    Ok(Cursor(bytes.into()))
}

pub(super) fn verify(
    key: &[u8; 32],
    binding: &Binding,
    order: &RowOrder,
    cursor: &Cursor,
) -> Result<PageCursor, Error> {
    let refuse = |refusal| Error::Cursor(refusal);
    let bytes = &cursor.0;
    let framed = (bytes.len() > 1 + 32 + TAG)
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
    PageCursor::from_bytes(order, rest).ok_or(refuse(CursorRefusal::Malformed))
}
