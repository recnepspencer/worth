//! Keyset pagination over disclosed rows.

use std::cmp::Ordering;

use worth_id::{EntityId, ScopeKey};
use worth_value::{decode_admitted, encode_column, DecodeBudget, Value};

use super::order::{KeyField, SortKey};
use super::RowOrder;
use crate::disclosure::DisclosedRow;
use crate::facts::RowRef;
use crate::Error;

/// Where the next page starts: the order and the position of the last row
/// returned. It holds only what the audience observed of a disclosed row's
/// sort-key fields, so handing it back to the audience discloses nothing
/// new.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PageCursor {
    order: RowOrder,
    key: SortKey,
}

impl PageCursor {
    /// The last row of the page this cursor follows.
    pub fn row(&self) -> RowRef {
        self.key.row
    }

    /// The cursor's position as bytes. The order is not among them: whoever
    /// hands the bytes out binds the order and presents it again to
    /// [`PageCursor::from_bytes`].
    pub fn to_bytes(&self) -> Result<Vec<u8>, worth_value::Error> {
        self.key.to_bytes()
    }

    /// The cursor of `order` that `bytes` encode, or `None` when they encode
    /// no position of `order`.
    pub fn from_bytes(order: &RowOrder, bytes: &[u8]) -> Option<Self> {
        let mut bytes = Taken(bytes);
        let width = bytes.length()?;
        if width != order.width() {
            return None;
        }
        let mut fields = Vec::with_capacity(width);
        for _ in 0..width {
            fields.push(match bytes.take(1)?.first().copied()? {
                0 => {
                    let len = bytes.length()?;
                    KeyField::Value(
                        decode_admitted::<Value>(bytes.take(len)?, DecodeBudget::STORED).ok()?,
                    )
                }
                1 => KeyField::Sealed,
                2 => KeyField::Withheld,
                _ => return None,
            });
        }
        let scope = ScopeKey::new(u64::from_le_bytes(bytes.take(8)?.try_into().ok()?));
        let entity = EntityId::from_le_bytes(bytes.take(EntityId::WIRE_BYTES)?.try_into().ok()?);
        bytes.0.is_empty().then(|| Self {
            order: order.clone(),
            key: SortKey {
                fields,
                row: RowRef::new(entity, scope),
            },
        })
    }
}

impl SortKey {
    /// The position as bytes: two keys of one order encode alike exactly
    /// when they are the same position.
    pub fn to_bytes(&self) -> Result<Vec<u8>, worth_value::Error> {
        let mut bytes = Vec::new();
        put_length(&mut bytes, self.fields.len());
        for field in &self.fields {
            bytes.push(field.rank());
            if let KeyField::Value(value) = field {
                let encoded = encode_column(value)?;
                put_length(&mut bytes, encoded.as_bytes().len());
                bytes.extend_from_slice(encoded.as_bytes());
            }
        }
        bytes.extend_from_slice(&self.row.scope().get().to_le_bytes());
        bytes.extend_from_slice(&self.row.entity().to_le_bytes());
        Ok(bytes)
    }
}

/// The bytes of a cursor not yet read.
struct Taken<'b>(&'b [u8]);

impl<'b> Taken<'b> {
    fn take(&mut self, n: usize) -> Option<&'b [u8]> {
        let (head, tail) = (self.0.get(..n)?, self.0.get(n..)?);
        self.0 = tail;
        Some(head)
    }

    fn length(&mut self) -> Option<usize> {
        usize::try_from(u64::from_le_bytes(self.take(8)?.try_into().ok()?)).ok()
    }
}

fn put_length(bytes: &mut Vec<u8>, length: usize) {
    bytes.extend_from_slice(&u64::try_from(length).unwrap_or(u64::MAX).to_le_bytes());
}

/// One page of disclosed rows (or of what a caller keeps of each), in
/// order, and the cursor to the next page when more disclosed rows follow.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Page<T = DisclosedRow> {
    rows: Vec<T>,
    next: Option<PageCursor>,
}

impl<T> Page<T> {
    pub fn rows(&self) -> &[T] {
        &self.rows
    }

    pub fn into_rows(self) -> Vec<T> {
        self.rows
    }

    pub fn next(&self) -> Option<&PageCursor> {
        self.next.as_ref()
    }
}

impl RowOrder {
    /// The first `limit` of `rows` in this order that follow `after`.
    ///
    /// The rows are already disclosed, so hidden rows can neither take a
    /// place on the page nor decide whether a next page exists.
    pub fn page(
        &self,
        rows: Vec<DisclosedRow>,
        limit: usize,
        after: Option<&PageCursor>,
    ) -> Result<Page, Error> {
        let keyed = rows.into_iter().map(|row| (self.key_of(&row), row));
        self.page_keyed(keyed.collect(), limit, after)
    }

    /// [`RowOrder::page`] over items a caller already placed: each item's
    /// position is the [`SortKey`] of the disclosed row it was made from.
    pub fn page_keyed<T>(
        &self,
        mut items: Vec<(SortKey, T)>,
        limit: usize,
        after: Option<&PageCursor>,
    ) -> Result<Page<T>, Error> {
        if limit == 0 {
            return Err(Error::ZeroLimit);
        }
        if after.is_some_and(|cursor| cursor.order != *self) {
            return Err(Error::CursorOrderMismatch);
        }
        if let Some(cursor) = after {
            items.retain(|(key, _)| self.compare_keys(key, &cursor.key) == Ordering::Greater);
        }
        items.sort_by(|(left, _), (right, _)| self.compare_keys(left, right));
        let more = items.len() > limit;
        items.truncate(limit);
        let next = match items.last() {
            Some((last, _)) if more => Some(PageCursor {
                order: self.clone(),
                key: last.clone(),
            }),
            _ => None,
        };
        Ok(Page {
            rows: items.into_iter().map(|(_, item)| item).collect(),
            next,
        })
    }
}
