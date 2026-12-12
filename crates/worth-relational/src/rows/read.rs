//! One read interface over a committed row space (untracked), a draft
//! behind a `RefCell` (tracked) and a draft's committed rows (tracked,
//! ignoring its own writes), so the same fact and law readers serve
//! published views and transactions.

use std::cell::RefCell;
use std::ops::RangeInclusive;
use std::sync::Arc;

use worth_ptree::{CountAndMaxStamp, RangeCursor};

use super::bundle::EntityBundle;
use super::cell::{Cell, RowVersion};
use super::draft::Draft;
use super::key::RowKey;
use super::space::{as_bundle, RowSpace};
use crate::pages::PagedTreeStore;
use crate::Error;

pub(crate) trait RowRead {
    fn row(&self, key: &RowKey) -> Result<Option<Cell>, Error>;
    fn rows(
        &self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(&RowKey, &Cell),
    ) -> Result<(), Error>;
}

impl RowRead for RowSpace {
    fn row(&self, key: &RowKey) -> Result<Option<Cell>, Error> {
        Ok(self.get(key)?.map(|row| row.cell().clone()))
    }

    fn rows(
        &self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(&RowKey, &Cell),
    ) -> Result<(), Error> {
        self.scan(range, |key, row| each(key, row.cell()))
    }
}

impl RowRead for RefCell<Draft> {
    fn row(&self, key: &RowKey) -> Result<Option<Cell>, Error> {
        self.borrow_mut().get(key)
    }

    fn rows(
        &self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(&RowKey, &Cell),
    ) -> Result<(), Error> {
        self.borrow_mut().scan(range, |key, cell| each(key, cell))
    }
}

/// A draft's rows as committed when it began, its own writes ignored; every
/// read is still recorded, so the writer fence re-proves it. Authorization
/// decides on these, so an action never authorizes itself through an edge
/// or grant it is writing.
pub(crate) struct Committed<'a>(pub(crate) RefCell<&'a mut Draft>);

impl RowRead for Committed<'_> {
    fn row(&self, key: &RowKey) -> Result<Option<Cell>, Error> {
        self.0.borrow_mut().get_committed(key)
    }

    fn rows(
        &self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(&RowKey, &Cell),
    ) -> Result<(), Error> {
        self.0
            .borrow_mut()
            .scan_committed(range, |key, cell| each(key, cell))
    }
}

type Store = PagedTreeStore<RowKey, RowVersion, CountAndMaxStamp>;

/// A cursor per immutable root for the duration of one disclosure only.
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

    pub(crate) fn bundle(&mut self, presence: RowKey) -> Result<Option<Arc<EntityBundle>>, Error> {
        match self.cursor.get_mut().resident(&(presence..=presence)) {
            Some(rows) => Ok(as_bundle(rows.first().map(|(_, row)| row))?.cloned()),
            None => self.space.bundle(&presence),
        }
    }
}

impl RowRead for RowCursor<'_> {
    fn row(&self, key: &RowKey) -> Result<Option<Cell>, Error> {
        self.space.row(key)
    }

    fn rows(
        &self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(&RowKey, &Cell),
    ) -> Result<(), Error> {
        if range.start().bundled()
            || range.start().cluster() != range.end().cluster()
            || range.start().scope() != range.end().scope()
        {
            return self.space.rows(range, each);
        }
        let Some(rows) = self.cursor.borrow_mut().resident(range) else {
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
