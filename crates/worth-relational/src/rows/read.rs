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
use super::key::RowKey;
use super::space::{as_bundle, RangeStamp, RowSpace};
use crate::pages::PagedTreeStore;
use crate::Error;

// v2-guard: law-trait
pub trait RowRead {
    fn indexed(&self) -> Option<&RowSpace> {
        None
    }
    fn row(&self, key: &RowKey) -> Result<Option<StoredCell>, Error>;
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
                Some((_, RowVersion::Cell { stamp, cell })) => {
                    Ok(Some(Atom::new(*stamp, cell.clone())))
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
        for (_, row) in rows {
            let RowVersion::Cell { stamp, .. } = row else {
                return None;
            };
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
                RowVersion::Cell { cell, .. } => each(key, cell),
                RowVersion::Bundle(_) => return Err(super::space::misshapen()),
            }
        }
        Ok(())
    }
}
