//! Keyset pagination over disclosed rows.

use std::cmp::Ordering;

use super::RowOrder;
use crate::disclosure::{DisclosedField, DisclosedRow};
use crate::facts::RowRef;
use crate::Error;

/// Where the next page starts: the order and the sort key of the last row
/// returned. It holds only fields of a disclosed row, so handing it back to
/// the audience discloses nothing new.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PageCursor {
    order: RowOrder,
    key: Vec<DisclosedField>,
    row: RowRef,
}

impl PageCursor {
    /// The last row of the page this cursor follows.
    pub fn row(&self) -> RowRef {
        self.row
    }
}

/// One page of disclosed rows, in order, and the cursor to the next page when
/// more disclosed rows follow.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Page {
    rows: Vec<DisclosedRow>,
    next: Option<PageCursor>,
}

impl Page {
    pub fn rows(&self) -> &[DisclosedRow] {
        &self.rows
    }

    pub fn into_rows(self) -> Vec<DisclosedRow> {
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
        mut rows: Vec<DisclosedRow>,
        limit: usize,
        after: Option<&PageCursor>,
    ) -> Result<Page, Error> {
        if limit == 0 {
            return Err(Error::ZeroLimit);
        }
        if after.is_some_and(|cursor| cursor.order != *self) {
            return Err(Error::CursorOrderMismatch);
        }
        if let Some(cursor) = after {
            rows.retain(|row| {
                let key = self.key_of(row);
                self.compare_keys(&key, row.row(), &cursor.key, cursor.row) == Ordering::Greater
            });
        }
        self.sort(&mut rows);
        let more = rows.len() > limit;
        rows.truncate(limit);
        let next = match rows.last() {
            Some(last) if more => Some(PageCursor {
                order: self.clone(),
                key: self.key_of(last),
                row: last.row(),
            }),
            _ => None,
        };
        Ok(Page { rows, next })
    }
}
