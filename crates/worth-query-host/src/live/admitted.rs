//! The rows a live query admits, kept current incrementally in its order:
//! a [`ReductionTree`] keyed by each row's position, whose prefix is the
//! first page in `O(limit + log N)`. An evaluation reads only the rows the
//! branch changed since the last one, as the principal's view discloses
//! them, and moves each one's position, `O(k log N)` for `k` rows, on its
//! branch or across an undo, a redo or a move of its session to another
//! branch; a batch denser than [`DensityAdaptive`] allows, a change of the
//! principal's authority, or other authority deciding the branch it is on
//! now rebuilds every row instead, `O(N)`, so a revoked row or field
//! leaves at once. Density counts the distinct rows of the query's entity
//! whose read fields changed, never another table's rows or an unread
//! field. The fold, when there is one, moves with the same rows, and reads
//! its field of them even when the query does not show it.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::Arc;

use worth_authz::{RowOrder, SortKey};
use worth_exec::{
    CancellationSource, CanonicalBytes, DensityAdaptive, ExecutionBudget, Reduce, ReductionTree,
    Work,
};
use worth_id::{usize_to_u64, EntityId};

use super::fold::FoldTree;
use super::reduce::Aggregate;
use crate::disclose::{Pinned, Slots};
use crate::home::{discloses_alike, DisclosureFingerprint, Mark};
use crate::query::{Matcher, Paging, QueryPage, QueryPlan};
use crate::session::changes_between;
use crate::{Error, Unknown};

/// A row's position under the query's order: its sort key, compared by
/// the order, with the key's canonical bytes.
#[derive(Clone)]
struct Place {
    key: SortKey,
    bytes: Arc<[u8]>,
    order: Arc<RowOrder>,
}

impl Place {
    fn new(order: &Arc<RowOrder>, key: SortKey) -> Result<Self, Error> {
        Ok(Self {
            bytes: key.to_bytes()?.into(),
            key,
            order: order.clone(),
        })
    }
}

impl Ord for Place {
    fn cmp(&self, other: &Self) -> Ordering {
        self.order.compare_keys(&self.key, &other.key)
    }
}

impl PartialOrd for Place {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Place {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Place {}

impl CanonicalBytes for Place {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        usize_to_u64(self.bytes.len()).write_canonical(out);
        out.extend_from_slice(&self.bytes);
    }
}

/// How many rows a subtree holds.
#[derive(Clone)]
struct Count(u64);

impl CanonicalBytes for Count {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        self.0.write_canonical(out);
    }
}

impl Reduce<Slots> for Count {
    fn lift(_: &Slots) -> Self {
        Self(1)
    }

    fn combine(left: &Self, right: &Self) -> Self {
        Self(left.0.saturating_add(right.0))
    }
}

/// What the last evaluation did to the admitted rows.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Touched {
    /// Rows it re-read: the changed ones, or every one when it rebuilt.
    pub(super) rows: u64,
    pub(super) rebuilt: bool,
}

/// One evaluation's reading of the branch: the snapshot, the query's
/// admission and order.
struct Reading<'r> {
    pinned: &'r Pinned,
    matcher: &'r Matcher<'r>,
    paging: &'r Paging,
    order: Arc<RowOrder>,
    rows: Work,
    fold: Work,
}

/// Every row a live query admits, in its order, and the fold over them.
pub(super) struct Admitted {
    at: Option<Mark>,
    rows: ReductionTree<Place, Slots, Count>,
    places: BTreeMap<EntityId, Place>,
    plan: QueryPlan,
    fold: Option<FoldTree>,
    touched: Touched,
}

impl Admitted {
    pub(super) fn new(fold: Option<FoldTree>) -> Self {
        Self {
            at: None,
            rows: ReductionTree::new(),
            places: BTreeMap::new(),
            plan: QueryPlan::Scan,
            fold,
            touched: Touched::default(),
        }
    }

    /// The folded field, if any.
    pub(super) fn folding(&self) -> Option<usize> {
        self.fold.as_ref().map(FoldTree::field)
    }

    pub(super) fn folded(&self) -> Option<Aggregate> {
        self.fold.as_ref().map(FoldTree::answer)
    }

    pub(super) fn fold_work(&self) -> u64 {
        self.fold.as_ref().map_or(0, FoldTree::work)
    }

    pub(super) fn touched(&self) -> Touched {
        self.touched
    }

    /// Forgets where the rows stand, so the next update rebuilds: an
    /// evaluation the posture moved under may have read some rows under
    /// another posture than the one it recorded.
    pub(super) fn invalidate(&mut self) {
        self.at = None;
    }

    /// Brings the rows to the commit `pinned` shows under `posture`. A
    /// refused update leaves them to be rebuilt.
    pub(super) fn update(
        &mut self,
        pinned: &Pinned,
        (matcher, paging): (&Matcher<'_>, &Paging),
        posture: DisclosureFingerprint,
    ) -> Result<(), Error> {
        let work = || {
            let budget = ExecutionBudget::new(None, None);
            Work::new(
                pinned.core.config.workers,
                budget,
                CancellationSource::new().token(),
            )
        };
        let reading = Reading {
            pinned,
            matcher,
            paging,
            order: Arc::new(paging.order().clone()),
            rows: work(),
            fold: work(),
        };
        let now = Mark {
            branch: pinned.branch(),
            commit: pinned.commit(),
            posture,
        };
        self.touched = Touched::default();
        let moved = match self.at.take() {
            Some(at) if at == now => Ok(()),
            Some(at) => match changed(&reading, at, self.rows.len()) {
                Ok(Some(rows)) => self.apply(&reading, &rows),
                Ok(None) => self.rebuild(&reading),
                Err(refused) => Err(refused),
            },
            None => self.rebuild(&reading),
        };
        moved?;
        if let Some(fold) = self.fold.as_mut() {
            fold.charged(&reading.fold);
        }
        self.at = Some(now);
        Ok(())
    }

    /// The first page of the admitted rows: one row past the page is
    /// listed so the page knows whether another follows.
    pub(super) fn page<E>(&self, pinned: &Pinned, paging: &Paging) -> Result<QueryPage<E>, Error> {
        let listed = self.rows.prefix(paging.limit().saturating_add(1));
        let found = (listed.into_iter())
            .map(|(place, slots)| (place.key.clone(), (place.key.row().entity(), slots.clone())))
            .collect();
        paging.page(pinned, (found, None), self.plan)
    }

    fn apply(&mut self, reading: &Reading<'_>, changed: &[EntityId]) -> Result<(), Error> {
        for &entity in changed {
            let found = reading.matcher.row(reading.pinned, entity)?;
            if let Some(old) = self.places.remove(&entity) {
                self.rows.remove(&reading.rows, &old)?;
            }
            if let Some(fold) = self.fold.as_mut() {
                fold.set(
                    &reading.fold,
                    entity,
                    found.as_ref().map(|(_, slots)| slots),
                )?;
            }
            if let Some((row, mut slots)) = found {
                reading.matcher.show(&mut slots);
                let place = Place::new(&reading.order, reading.paging.key(row, &slots))?;
                self.places.insert(entity, place.clone());
                self.rows.insert(&reading.rows, place, slots)?;
            }
        }
        self.touched.rows = usize_to_u64(changed.len());
        Ok(())
    }

    fn rebuild(&mut self, reading: &Reading<'_>) -> Result<(), Error> {
        let (rows, plan) = reading.matcher.candidates(reading.pinned)?;
        let (mut entries, mut places) = (Vec::new(), BTreeMap::new());
        for (row, slots) in rows {
            if reading.matcher.admits(&slots)? {
                let place = Place::new(&reading.order, reading.paging.key(row, &slots))?;
                places.insert(row.entity(), place.clone());
                entries.push((place, slots));
            }
        }
        if let Some(fold) = self.fold.as_mut() {
            let rows = entries
                .iter()
                .map(|(place, slots)| (place.key.row().entity(), slots));
            fold.rebuild(&reading.fold, rows)?;
        }
        for (_, slots) in &mut entries {
            reading.matcher.show(slots);
        }
        self.touched = Touched {
            rows: usize_to_u64(entries.len()),
            rebuilt: true,
        };
        self.rows = ReductionTree::build(&reading.rows, entries)?;
        (self.places, self.plan) = (places, plan);
        Ok(())
    }
}

/// The rows of the query's entity whose read fields changed since `at`,
/// on its branch or the one the live query followed its session to;
/// `None` when more of them changed than [`DensityAdaptive`] allows among
/// `admitted` rows, or `at` can no longer be read under the posture it
/// was evaluated under, or other authority decides the branch it is on
/// now, so the rows are rebuilt. The changes read are bounded by the
/// aspects a rebuild would read: past them, rebuilding costs less.
fn changed(
    reading: &Reading<'_>,
    at: Mark,
    admitted: usize,
) -> Result<Option<Vec<EntityId>>, Error> {
    let (pinned, matcher) = (reading.pinned, reading.matcher);
    let reopened = pinned.core.reopen(at, pinned.reader)?;
    let view = pinned.view()?;
    let Some(from) = reopened.filter(|from| from.posture == at.posture) else {
        return Ok(None);
    };
    if !discloses_alike(&from.view, &view)? {
        return Ok(None);
    }
    let scanned = admitted.saturating_mul(matcher.width());
    let between = changes_between(&pinned.core, &view, &from.view, scanned);
    let Some(changes) = Unknown::Commit.absent(between)?.flatten() else {
        return Ok(None);
    };
    let rows: Vec<EntityId> = (changes.into_iter())
        .filter(|change| change.entity.table() == matcher.layout.table)
        .filter(|change| change.kind.touches(matcher.reads()))
        .map(|change| change.entity)
        .collect();
    Ok((rows.len() <= DensityAdaptive::budget(admitted)).then_some(rows))
}
