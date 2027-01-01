//! One branch entity's application aspects as one tree entry, laid out as
//! structure-of-arrays: the sorted aspect ids (shared across commits while
//! the entity's aspect set holds), one dense array of compact branch stamps
//! and one of cells. An entity of `n` aspects costs the row tree one entry,
//! and its summary counts `n` rows.

use std::sync::Arc;

use worth_id::{CommitSeq, RecoveryEpoch, SchemaAspectId, Stamp};

use super::cell::Atom;
use super::cell::StoredCell;
use crate::Error;

/// One entity's aspects. `newest` is the stamp of the last rewrite, an
/// aspect's removal included, so it never falls behind a change the bundle
/// took even when the removed aspect held the newest stamp.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EntityBundle {
    aspects: Arc<[SchemaAspectId]>,
    stamps: Box<[u64]>,
    cells: Box<[StoredCell]>,
    newest: Stamp,
}

/// One aspect write a bundle takes: the fields, or `None` to remove the
/// aspect, at the stamp of the commit phase that wrote it.
pub(super) type AspectWrite = (SchemaAspectId, Option<StoredCell>, Stamp);

/// A branch stamp as a bundle keeps it: its commit sequence. Every branch
/// row is stamped by [`phase_stamp`](super::phase_stamp) in the first
/// recovery epoch, so the epoch is implied.
fn compact(stamp: Stamp) -> Result<u64, Error> {
    match stamp.epoch() == RecoveryEpoch::FIRST {
        true => Ok(stamp.seq().get()),
        false => Err(Error::Corrupt(
            "a branch row is stamped outside the branch clock",
        )),
    }
}

fn widened(seq: u64) -> Stamp {
    Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(seq))
}

impl EntityBundle {
    /// A bundle as a page holds it: refused unless it holds at least one
    /// aspect, its aspects strictly ascend, its three arrays agree in
    /// length, and `newest` is no older than any aspect's stamp.
    pub(crate) fn new(
        aspects: Arc<[SchemaAspectId]>,
        stamps: Box<[u64]>,
        cells: Box<[StoredCell]>,
        newest: Stamp,
    ) -> Result<Self, Error> {
        let ascending = aspects
            .windows(2)
            .all(|pair| matches!(pair, [a, b] if a < b));
        let newest_seq = compact(newest)?;
        let covered = stamps.iter().all(|stamp| *stamp <= newest_seq);
        let shaped =
            !aspects.is_empty() && aspects.len() == stamps.len() && aspects.len() == cells.len();
        match ascending && covered && shaped {
            true => Ok(Self {
                aspects,
                stamps,
                cells,
                newest,
            }),
            false => Err(Error::Corrupt(
                "an entity bundle is empty, unsorted or misshapen",
            )),
        }
    }

    pub(super) fn release_spills(&mut self) {
        for cell in &mut self.cells {
            if let Some(cold) = cell.released() {
                *cell = cold;
            }
        }
    }

    /// How many aspects the entity holds.
    pub(crate) fn len(&self) -> usize {
        self.aspects.len()
    }

    pub(crate) fn newest(&self) -> Stamp {
        self.newest
    }

    pub(crate) fn aspects(&self) -> &Arc<[SchemaAspectId]> {
        &self.aspects
    }

    pub(super) fn stamps(&self) -> &[u64] {
        &self.stamps
    }

    pub(crate) fn cells(&self) -> &[StoredCell] {
        &self.cells
    }

    /// The aspect `aspect`, if the entity holds it; the cell is shared.
    pub(crate) fn get(&self, aspect: SchemaAspectId) -> Option<Atom> {
        let at = self.aspects.binary_search(&aspect).ok()?;
        self.atom_at(at).map(|(_, atom)| atom)
    }

    /// The stamp of `aspect`, if the entity holds it.
    pub(crate) fn stamp_of(&self, aspect: SchemaAspectId) -> Option<Stamp> {
        let at = self.aspects.binary_search(&aspect).ok()?;
        self.stamps.get(at).copied().map(widened)
    }

    /// The fields of `aspect`, if the entity holds it, lent in place.
    pub(crate) fn cell(&self, aspect: SchemaAspectId) -> Option<&StoredCell> {
        self.cells.get(self.aspects.binary_search(&aspect).ok()?)
    }

    /// Every aspect in ascending order.
    pub fn atoms(&self) -> impl Iterator<Item = (SchemaAspectId, Atom)> + '_ {
        (0..self.len()).filter_map(|at| self.atom_at(at))
    }

    fn atom_at(&self, at: usize) -> Option<(SchemaAspectId, Atom)> {
        let aspect = *self.aspects.get(at)?;
        let stamp = widened(*self.stamps.get(at)?);
        let cell = self.cells.get(at)?.clone();
        Some((aspect, Atom::new(stamp, cell)))
    }

    /// `old` with `writes` (strictly ascending aspects) applied: `None` when
    /// no aspect is left. Every write, a removal included, moves `newest`
    /// to at least its own stamp. The aspect ids stay shared with `old`
    /// when the aspect set does not change.
    pub(super) fn rewritten(
        old: Option<&EntityBundle>,
        writes: &[AspectWrite],
    ) -> Result<Option<EntityBundle>, Error> {
        let mut newest = old.map(|bundle| bundle.newest);
        let mut kept: Vec<(SchemaAspectId, u64, StoredCell)> =
            Vec::with_capacity(old.map_or(0, EntityBundle::len) + writes.len());
        let mut before = old.into_iter().flat_map(EntityBundle::raw).peekable();
        for (aspect, cell, stamp) in writes {
            newest = newest.max(Some(*stamp));
            while let Some(earlier) = before.next_if(|(held, ..)| held < aspect) {
                kept.push(earlier);
            }
            before.next_if(|(held, ..)| held == aspect);
            if let Some(cell) = cell {
                kept.push((*aspect, compact(*stamp)?, cell.clone()));
            }
        }
        kept.extend(before);
        let Some(newest) = newest.filter(|_| !kept.is_empty()) else {
            return Ok(None);
        };
        let aspects = match old {
            Some(old)
                if old
                    .aspects
                    .iter()
                    .eq(kept.iter().map(|(aspect, ..)| aspect)) =>
            {
                Arc::clone(&old.aspects)
            }
            _ => kept.iter().map(|(aspect, ..)| *aspect).collect(),
        };
        let stamps = kept.iter().map(|(_, stamp, _)| *stamp).collect();
        let cells = kept.into_iter().map(|(.., cell)| cell).collect();
        Self::new(aspects, stamps, cells, newest).map(Some)
    }

    fn raw(&self) -> impl Iterator<Item = (SchemaAspectId, u64, StoredCell)> + '_ {
        let atoms = self
            .aspects
            .iter()
            .zip(self.stamps.iter())
            .zip(self.cells.iter());
        atoms.map(|((aspect, stamp), cell)| (*aspect, *stamp, cell.clone()))
    }
}

/// Every aspect whose atom differs between two versions of one entity's
/// bundle, ascending, with its atom on each side. Shared cells compare by
/// pointer before by value.
pub(super) fn bundle_diff(
    before: Option<&EntityBundle>,
    after: Option<&EntityBundle>,
    mut emit: impl FnMut(SchemaAspectId, Option<Atom>, Option<Atom>) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut old = before.into_iter().flat_map(EntityBundle::atoms).peekable();
    let mut new = after.into_iter().flat_map(EntityBundle::atoms).peekable();
    loop {
        let next = match (old.peek(), new.peek()) {
            (None, None) => return Ok(()),
            (Some((left, _)), Some((right, _))) => left.cmp(right),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
        };
        match next {
            std::cmp::Ordering::Less => {
                if let Some((aspect, atom)) = old.next() {
                    emit(aspect, Some(atom), None)?;
                }
            }
            std::cmp::Ordering::Greater => {
                if let Some((aspect, atom)) = new.next() {
                    emit(aspect, None, Some(atom))?;
                }
            }
            std::cmp::Ordering::Equal => {
                if let (Some((aspect, left)), Some((_, right))) = (old.next(), new.next())
                    && !left.same(&right)
                {
                    emit(aspect, Some(left), Some(right))?;
                }
            }
        }
    }
}
