//! One persistent row space: a copy-on-write tree of rows whose summaries
//! answer a range's row count and newest stamp in O(log N).
//!
//! The space is read and written by logical row key. A branch entity's
//! application aspects share one [`EntityBundle`] entry at its presence
//! key; every other row is its own entry. Reads expand bundles into their
//! aspects, so no caller sees the layout.

use std::ops::{Bound, RangeInclusive};
use std::sync::Arc;

use worth_id::{SchemaAspectId, Stamp};
use worth_ptree::{CountAndMaxStamp, PTree};

use super::bundle::{bundle_diff, EntityBundle};
use super::cell::StoredCell;
use super::cell::{Atom, Phase, RowVersion, AUTHORED};
use super::key::{RowKey, NO_ITEM};
use super::lease_expiry::LeaseWake;
use crate::pages::{PagedTreeStore, Pages};
use crate::Error;

pub(crate) type RowTree = PTree<
    RowKey,
    RowVersion,
    CountAndMaxStamp,
    PagedTreeStore<RowKey, RowVersion, CountAndMaxStamp>,
>;

/// What a range held when it was read: enough to prove it unchanged later,
/// because every new write carries a stamp newer than any already present.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct RangeStamp {
    pub(crate) count: u64,
    pub(crate) newest: Option<Stamp>,
}

impl RangeStamp {
    fn join(self, other: RangeStamp) -> RangeStamp {
        RangeStamp {
            count: self.count + other.count,
            newest: self.newest.max(other.newest),
        }
    }
}

impl From<CountAndMaxStamp> for RangeStamp {
    fn from(summary: CountAndMaxStamp) -> Self {
        Self {
            count: summary.count(),
            newest: summary.max_stamp(),
        }
    }
}

/// One row change: the version it replaced, the fields it wrote and the
/// phase of its commit that wrote it (home rows are always phase 0).
#[derive(Clone, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct RowChange {
    pub key: RowKey,
    pub before: Option<Atom>,
    pub after: Option<StoredCell>,
    pub phase: Phase,
}

/// One row that differs between two row spaces: its version on each side.
#[derive(Clone, Debug)]
// v2-guard: plain-data
pub struct RowDiffed {
    pub key: RowKey,
    pub(crate) before: Option<Atom>,
    pub(crate) after: Option<Atom>,
}

#[derive(Clone)]
pub struct RowSpace(
    pub(super) RowTree,
    pub(super) LeaseWake,
    pub(super) super::grants::Partitions,
);

/// The bundle a tree entry holds at a bundled key; a cell there is corrupt.
pub(super) fn as_bundle(row: Option<&RowVersion>) -> Result<Option<&Arc<EntityBundle>>, Error> {
    match row {
        None => Ok(None),
        Some(RowVersion::Bundle(bundle)) => Ok(Some(bundle)),
        Some(RowVersion::Cell { .. }) => Err(misshapen()),
    }
}

/// The atom a tree entry holds at an unbundled key; a bundle there is
/// corrupt.
fn as_cell(row: Option<&RowVersion>) -> Result<Option<Atom>, Error> {
    match row {
        None => Ok(None),
        Some(RowVersion::Cell { stamp, cell }) => Ok(Some(Atom::new(*stamp, cell.clone()))),
        Some(RowVersion::Bundle(_)) => Err(misshapen()),
    }
}

pub(super) fn misshapen() -> Error {
    Error::Corrupt("a row tree entry has the wrong shape for its key")
}

/// The logical key of `aspect` of the entity whose bundle is at `physical`.
pub fn aspect_of(physical: &RowKey, aspect: SchemaAspectId) -> RowKey {
    RowKey::new(
        physical.scope(),
        physical.cluster(),
        physical.entity(),
        aspect,
    )
}

impl RowSpace {
    pub fn new(pages: &Pages) -> Self {
        Self::from_tree(PTree::new(PagedTreeStore::over(pages)))
    }

    pub fn from_tree(tree: RowTree) -> Self {
        Self(tree, LeaseWake::default(), Default::default())
    }

    /// The physical tree, for what persists it or tracks reads on it.
    pub fn tree(&self) -> &RowTree {
        &self.0
    }

    /// The pages the rows live in, through which a spilled field is read.
    pub fn pages(&self) -> &Pages {
        self.0.store().pages()
    }

    pub fn get(&self, key: &RowKey) -> Result<Option<Atom>, Error> {
        if let Some(branch) = super::grants::partition(key) {
            return self.2.get(&branch).map_or(Ok(None), |g| g.get(key.item()));
        }
        if key.bundled() && key.item() != NO_ITEM {
            return Ok(None);
        }
        self.atom(key, self.0.get(&key.physical())?.as_deref())
    }

    pub(super) fn atom(
        &self,
        key: &RowKey,
        row: Option<&RowVersion>,
    ) -> Result<Option<Atom>, Error> {
        let Some(row) = row else { return Ok(None) };
        match (row, key.bundled()) {
            (RowVersion::Bundle(bundle), true) => Ok(bundle.get(key.aspect())),
            (RowVersion::Cell { stamp, cell }, false) => {
                Atom::read(key, (*stamp, cell), self.pages()).map(Some)
            }
            _ => Err(misshapen()),
        }
    }

    /// The exact row count and newest stamp of `range`: entries wholly
    /// inside answer from the tree's cached summaries in O(log N); a bundle
    /// the range cuts through answers for its aspects inside the range.
    pub(crate) fn range_stamp(&self, range: &RangeInclusive<RowKey>) -> Result<RangeStamp, Error> {
        let (low, high) = (*range.start(), *range.end());
        if let Some(branch) = super::grants::partition(&low) {
            return Ok(self.2.get(&branch).map(|g| g.version()).unwrap_or_default());
        }
        if low > high {
            return Ok(RangeStamp::default());
        }
        let first = low.bundled().then(|| low.physical());
        let last = high.bundled().then(|| high.physical());
        if first.is_some() && first == last {
            return self.cut(first, range);
        }
        let start = first.map_or(Bound::Included(low), Bound::Excluded);
        let end = last.map_or(Bound::Included(high), Bound::Excluded);
        let inner = RangeStamp::from(self.0.range_summary((start, end))?);
        Ok(inner
            .join(self.cut(first, range)?)
            .join(self.cut(last, range)?))
    }

    /// The aspects of the bundle at `physical` that `range` holds.
    fn cut(
        &self,
        physical: Option<RowKey>,
        range: &RangeInclusive<RowKey>,
    ) -> Result<RangeStamp, Error> {
        let Some(physical) = physical else {
            return Ok(RangeStamp::default());
        };
        let row = self.0.get(&physical)?;
        let Some(bundle) = as_bundle(row.as_deref())? else {
            return Ok(RangeStamp::default());
        };
        Ok(bundle
            .atoms()
            .filter(|(aspect, _)| range.contains(&aspect_of(&physical, *aspect)))
            .fold(RangeStamp::default(), |stamp, (_, atom)| {
                stamp.join(RangeStamp {
                    count: 1,
                    newest: Some(atom.stamp()),
                })
            }))
    }

    /// Calls `each` for every row in `range`, in key order.
    pub fn scan(
        &self,
        range: &RangeInclusive<RowKey>,
        mut each: impl FnMut(&RowKey, &Atom),
    ) -> Result<(), Error> {
        self.scan_while(range, |key, atom| {
            each(key, atom);
            Ok(true)
        })
    }

    /// Stop at the first refusal and skip the remaining tree pages.
    pub fn scan_while(
        &self,
        range: &RangeInclusive<RowKey>,
        mut each: impl FnMut(&RowKey, &Atom) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        self.visit_while(range, &mut each)
    }

    fn visit_while(
        &self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(&RowKey, &Atom) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        if let Some(branch) = super::grants::partition(range.start()) {
            let mut ordered = std::collections::BTreeMap::new();
            self.branch_grants(branch, None, |id, row| {
                ordered.insert(id, row);
            })?;
            for (id, row) in ordered {
                let key = range.start().with_item(id);
                if range.contains(&key) && !each(&key, &row)? {
                    break;
                }
            }
            return Ok(());
        }
        let start = range.start().physical();
        let running = std::cell::Cell::new(true);
        let mut result = Ok(true);
        self.0.visit(
            start..=*range.end(),
            |_| running.get(),
            |key, row| {
                if !running.get() {
                    return;
                }
                match row {
                    RowVersion::Cell { stamp, cell } if !key.bundled() => {
                        if range.contains(key) {
                            result = Atom::read(key, (*stamp, cell), self.pages())
                                .and_then(|atom| each(key, &atom));
                        }
                    }
                    RowVersion::Bundle(bundle) if key.bundled() => {
                        for (aspect, atom) in bundle.atoms() {
                            let logical = aspect_of(key, aspect);
                            if range.contains(&logical) {
                                result = each(&logical, &atom);
                                if !matches!(result, Ok(true)) {
                                    break;
                                }
                            }
                        }
                    }
                    RowVersion::Cell { .. } | RowVersion::Bundle(_) => {
                        result = Err(misshapen());
                    }
                }
                running.set(matches!(result, Ok(true)));
            },
        )?;
        result.map(drop)
    }

    /// Every row that differs from `self` to `after`, in key order, with its
    /// version on each side, and how many tree nodes it entered. Subtrees
    /// the two spaces share are skipped unread, and a bundle that differs
    /// is expanded into the aspects that differ, so two heads `k` rows
    /// apart cost O(k log N).
    pub fn diff(&self, after: &RowSpace) -> Result<(Vec<RowDiffed>, usize), Error> {
        self.diff_entries(after, false)
    }

    /// A head move must also invalidate scans when a put followed by a
    /// removal advanced a bundle's newest stamp but left every atom intact.
    /// The physical key lies in the scanned cluster and names no declared
    /// aspect. Both sides are absent so publication drops this marker.
    pub(crate) fn move_changes(&self, after: &RowSpace) -> Result<Vec<RowChange>, Error> {
        let (rows, _) = self.diff_entries(after, true)?;
        Ok(rows
            .into_iter()
            .map(|row| RowChange {
                key: row.key,
                after: row.after.map(|row| row.cell().clone()),
                before: row.before,
                phase: AUTHORED,
            })
            .collect())
    }

    fn diff_entries(
        &self,
        after: &RowSpace,
        include_bundle_stamps: bool,
    ) -> Result<(Vec<RowDiffed>, usize), Error> {
        let mut found = Vec::new();
        let mut corrupt = None;
        let entered =
            self.0.diff(&after.0, |key, before, now| {
                if !key.bundled() {
                    match (as_cell(before), as_cell(now)) {
                        (Ok(before), Ok(after)) => found.push(RowDiffed {
                            key: *key,
                            before,
                            after,
                        }),
                        (Err(error), _) | (_, Err(error)) => {
                            corrupt.get_or_insert(error);
                        }
                    }
                    return;
                }
                match (as_bundle(before), as_bundle(now)) {
                    (Ok(before), Ok(now)) => {
                        let changed = bundle_diff(before.map(Arc::as_ref), now.map(Arc::as_ref));
                        if include_bundle_stamps
                            && changed.is_empty()
                            && let (Some(old), Some(new)) = (before, now)
                            && old.newest() != new.newest()
                        {
                            found.push(RowDiffed {
                                key: *key,
                                before: None,
                                after: None,
                            });
                        }
                        found.extend(changed.into_iter().map(|(aspect, before, after)| {
                            RowDiffed {
                                key: aspect_of(key, aspect),
                                before,
                                after,
                            }
                        }));
                    }
                    (Err(error), _) | (_, Err(error)) => {
                        corrupt.get_or_insert(error);
                    }
                }
            })?;
        for row in &mut found {
            for atom in [&mut row.before, &mut row.after].into_iter().flatten() {
                *atom = Atom::read(&row.key, (atom.stamp(), atom.cell()), self.pages())?;
            }
        }
        corrupt.map_or(Ok((found, entered)), Err)
    }

    /// The bundle of every application aspect of the entity whose presence
    /// key is `presence`, read in one lookup; `None` when it holds none.
    pub(crate) fn bundle(&self, presence: &RowKey) -> Result<Option<Arc<EntityBundle>>, Error> {
        let row = self.0.get(&presence.physical())?;
        Ok(as_bundle(row.as_deref())?.cloned())
    }

    /// The entity of every bundle in `range`, in key order: one entry per
    /// entity, its aspects never expanded.
    pub(crate) fn entities_in(
        &self,
        range: &RangeInclusive<RowKey>,
    ) -> Result<Vec<worth_id::EntityId>, Error> {
        let mut found = Vec::new();
        self.0.visit(
            range.clone(),
            |_| true,
            |key, row| {
                if key.bundled() && matches!(row, RowVersion::Bundle(_)) {
                    found.push(key.entity());
                }
            },
        )?;
        Ok(found)
    }

    /// How many entries the tree holds: one per entity's bundle of
    /// branch aspects, one per other row.
    pub(crate) fn entries(&self) -> usize {
        self.0.len()
    }
}
