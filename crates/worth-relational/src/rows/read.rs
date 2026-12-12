//! One read interface over a committed row space (untracked), a draft
//! behind a `RefCell` (tracked) and a draft's committed rows (tracked,
//! ignoring its own writes), so the same fact and law readers serve
//! published views and transactions.

use std::cell::RefCell;
use std::ops::RangeInclusive;

use super::cell::Cell;
use super::draft::Draft;
use super::key::RowKey;
use super::space::RowSpace;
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
