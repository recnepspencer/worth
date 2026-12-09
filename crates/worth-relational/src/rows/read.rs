//! One read interface over a committed row space (untracked) and a draft
//! behind a `RefCell` (tracked), so the same fact and law readers serve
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
