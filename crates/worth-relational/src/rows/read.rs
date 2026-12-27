//! One read interface over a committed row space (untracked), a draft
//! behind a `RefCell` (tracked) and a draft's committed rows (tracked,
//! ignoring its own writes), so the same fact and law readers serve
//! published views and transactions.

use std::cell::RefCell;
use std::ops::RangeInclusive;
use std::sync::Arc;

use worth_ptree::{CountAndMaxStamp, RangeCursor};

use super::bundle::EntityBundle;
use super::cell::StoredCell;
use super::cell::{Atom, RowVersion};
use super::draft::Draft;
use super::key::{RowKey, RESERVED_CLUSTERS};
use super::space::{as_bundle, RangeStamp, RowSpace};
use crate::pages::{PagedTreeStore, Pages};
use crate::Error;

// v2-guard: law-trait
pub trait RowRead {
    fn indexed(&self) -> Option<&RowSpace> {
        None
    }
    fn row(&self, key: &RowKey) -> Result<Option<StoredCell>, Error>;
    /// The pages its rows' spilled fields load from.
    fn pages(&self) -> Pages;
    fn rows(
        &self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(&RowKey, &StoredCell),
    ) -> Result<(), Error>;
}

impl RowRead for RowSpace {
    fn indexed(&self) -> Option<&RowSpace> {
        Some(self)
    }
    fn row(&self, key: &RowKey) -> Result<Option<StoredCell>, Error> {
        Ok(self.get(key)?.map(|row| row.cell().clone()))
    }
    fn pages(&self) -> Pages {
        RowSpace::pages(self).clone()
    }

    fn rows(
        &self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(&RowKey, &StoredCell),
    ) -> Result<(), Error> {
        self.scan(range, |key, row| each(key, row.cell()))
    }
}

impl RowRead for RefCell<Draft> {
    fn row(&self, key: &RowKey) -> Result<Option<StoredCell>, Error> {
        self.borrow_mut().get(key)
    }
    fn pages(&self) -> Pages {
        self.borrow().base().pages().clone()
    }

    fn rows(
        &self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(&RowKey, &StoredCell),
    ) -> Result<(), Error> {
        self.borrow_mut().scan(range, |key, cell| each(key, cell))
    }
}

/// A draft's rows as committed when it began, its own writes ignored; every
/// read is still recorded, so the writer fence re-proves it. Authorization
/// decides on these, so an action never authorizes itself through an edge
/// or grant it is writing.
pub struct Committed<'a>(pub(crate) RefCell<&'a mut Draft>);

impl RowRead for Committed<'_> {
    fn row(&self, key: &RowKey) -> Result<Option<StoredCell>, Error> {
        self.0.borrow_mut().get_committed(key)
    }
    fn pages(&self) -> Pages {
        self.0.borrow().base().pages().clone()
    }

    fn rows(
        &self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(&RowKey, &StoredCell),
    ) -> Result<(), Error> {
        self.0
            .borrow_mut()
            .scan_committed(range, |key, cell| each(key, cell))
    }
}

type Store = PagedTreeStore<RowKey, RowVersion, CountAndMaxStamp>;

/// A cursor per immutable root for the duration of one read pass.
pub(crate) struct RowCursor<'a> {
    space: &'a RowSpace,
    cursor: RefCell<RangeCursor<'a, RowKey, RowVersion, CountAndMaxStamp, Store>>,
}

impl<'a> RowCursor<'a> {
    pub(crate) fn new(space: &'a RowSpace) -> Self {
        Self {
            space,
            cursor: RefCell::new(space.tree().range_cursor()),
        }
    }

    /// Adjacent output writes tend to sit together on a resident leaf.
    pub(super) fn atom(&mut self, key: &RowKey) -> Result<Option<Atom>, Error> {
        if super::grants::partition(key).is_some()
            || (key.bundled() && key.item() != super::NO_ITEM)
        {
            return self.space.get(key);
        }
        let physical = key.physical();
        match self.cursor.get_mut().window(&(physical..=physical)) {
            Some(rows) if !key.bundled() => match rows.first() {
                // Read as `RowSpace::get` reads it: a row of relational's
                // own clusters with its spilled fields in memory.
                Some((_, RowVersion::Cell { stamp, cell })) => {
                    Atom::read(key, (*stamp, cell), self.space.pages()).map(Some)
                }
                None => Ok(None),
                Some((_, RowVersion::Bundle(_))) => Err(super::space::misshapen()),
            },
            Some(rows) => Ok(as_bundle(rows.first().map(|(_, row)| row))?
                .and_then(|bundle| bundle.get(key.aspect()))),
            None => self.space.get(key),
        }
    }

    /// A complete resident adjacency supplies both its rows and its
    /// summary. A cold or split interval still needs the store.
    pub(super) fn adjacency(
        &mut self,
        range: &RangeInclusive<RowKey>,
    ) -> Option<(RangeStamp, &[(RowKey, RowVersion)])> {
        if super::grants::partition(range.start()).is_some()
            || range.start().bundled()
            || range.start().scope() != range.end().scope()
            || range.start().cluster() != range.end().cluster()
            || range.is_empty()
        {
            return None;
        }
        let rows = self.cursor.get_mut().window(range)?;
        let mut seen = RangeStamp::default();
        for (key, row) in rows {
            let RowVersion::Cell { stamp, cell } = row else {
                return None;
            };
            // Rows lent in place are read as stored: one of relational's
            // own with a cold field takes the warming scan.
            if key.cluster() >= RESERVED_CLUSTERS && cell.cold() {
                return None;
            }
            seen.count += 1;
            seen.newest = seen.newest.max(Some(*stamp));
        }
        Some((seen, rows))
    }

    pub(crate) fn bundle(&mut self, presence: RowKey) -> Result<Option<Arc<EntityBundle>>, Error> {
        let row = self.cursor.get_mut().get(&presence)?;
        Ok(as_bundle(row)?.cloned())
    }
}

impl RowRead for RowCursor<'_> {
    fn indexed(&self) -> Option<&RowSpace> {
        Some(self.space)
    }
    fn row(&self, key: &RowKey) -> Result<Option<StoredCell>, Error> {
        self.space.row(key)
    }
    fn pages(&self) -> Pages {
        self.space.pages().clone()
    }

    fn rows(
        &self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(&RowKey, &StoredCell),
    ) -> Result<(), Error> {
        if super::grants::partition(range.start()).is_some()
            || range.start().bundled()
            || range.start().cluster() != range.end().cluster()
            || range.start().scope() != range.end().scope()
        {
            return self.space.rows(range, each);
        }
        // A callback may re-enter this reader while borrowing its leaf.
        let Ok(mut cursor) = self.cursor.try_borrow_mut() else {
            return self.space.rows(range, each);
        };
        let Some(rows) = cursor.window(range) else {
            return self.space.rows(range, each);
        };
        for (key, row) in rows {
            match row {
                RowVersion::Cell { stamp, cell } => each(
                    key,
                    Atom::read(key, (*stamp, cell), self.space.pages())?.cell(),
                ),
                RowVersion::Bundle(_) => return Err(super::space::misshapen()),
            }
        }
        Ok(())
    }
}

impl super::Draft {
    /// Walks up to `limit` live keyed records in `space` matching `prefix`
    /// after `after`, joining this draft's read set and merging staged writes.
    pub(crate) fn scan_keyed_records(
        &mut self,
        space: &str,
        prefix: &[u8],
        after: Option<RowKey>,
        limit: usize,
        now: Option<worth_value::Timestamp>,
    ) -> Result<
        (
            Vec<(RowKey, worth_value::InlineBytes, Vec<worth_value::Value>)>,
            Option<RowKey>,
        ),
        Error,
    > {
        use super::keyed_record::{
            keyed_record_prefix_range, keyed_row_parts, next_keyed_record_key,
        };
        if limit == 0 {
            return Ok((Vec::new(), None));
        }
        let base = keyed_record_prefix_range(space, prefix);
        let start = match after {
            Some(prev) => match next_keyed_record_key(prev) {
                Some(next) => next.max(*base.start()),
                None => return Ok((Vec::new(), None)),
            },
            None => *base.start(),
        };
        if start > *base.end() {
            return Ok((Vec::new(), None));
        }
        let pages = self.base().pages().clone();
        let mut items = Vec::with_capacity(limit.min(256));
        let mut has_more = false;
        self.scan_while(&(start..=*base.end()), false, |key, cell| {
            let Some((ukey, expiry, payload)) =
                keyed_row_parts(Some(cell.materialize(&pages)?.to_vec()))?
            else {
                return Ok(true);
            };
            if !ukey.as_bytes().starts_with(prefix)
                || matches!((now, expiry), (Some(at), Some(exp)) if exp <= at)
            {
                return Ok(true);
            }
            if items.len() == limit {
                has_more = true;
                return Ok(false);
            }
            items.push((*key, ukey, payload));
            Ok(true)
        })?;
        let next = has_more.then(|| items.last().map(|(k, _, _)| *k)).flatten();
        Ok((items, next))
    }
}
