//! Which rows a live query admits: for a live page, in the query's order,
//! as a [`ReductionTree`] keyed by each row's position whose prefix is the
//! first page in `O(limit + log N)`; for a fold, only which they are.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_authz::{RowOrder, RowRef, SortKey};
use worth_exec::{CanonicalBytes, Reduce, ReductionTree, Work};
use worth_id::{usize_to_u64, EntityId};

use crate::disclose::Slots;
use crate::query::slot;
use crate::Error;

/// A row's position under the query's order: its sort key, compared by
/// the order, with the key's canonical bytes.
#[derive(Clone)]
pub(super) struct Place {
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
pub(super) struct Count(u64);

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

/// The rows a live query admits.
pub(super) enum Rows {
    /// In the query's order, each with its row as read, for a page.
    Ranked {
        tree: ReductionTree<Place, Slots, Count>,
        places: BTreeMap<EntityId, Place>,
    },
    /// Only which they are, for a fold.
    Members(BTreeSet<EntityId>),
}

/// The position of `entity`, read as `slots`, under `order`.
fn place(order: &Arc<RowOrder>, entity: EntityId, slots: &Slots) -> Result<Place, Error> {
    Place::new(order, order.key(entity, |field| slot(slots, field)))
}

impl Rows {
    /// No rows yet, kept in order when `ranked`.
    pub(super) fn new(ranked: bool) -> Self {
        match ranked {
            true => Self::Ranked {
                tree: ReductionTree::new(),
                places: BTreeMap::new(),
            },
            false => Self::Members(BTreeSet::new()),
        }
    }

    /// Whether the rows are kept in order, for a page.
    pub(super) fn ranked(&self) -> bool {
        matches!(self, Self::Ranked { .. })
    }

    pub(super) fn len(&self) -> usize {
        match self {
            Self::Ranked { places, .. } => places.len(),
            Self::Members(members) => members.len(),
        }
    }

    /// Row `entity` admitted no longer.
    pub(super) fn remove(&mut self, work: &Work, entity: EntityId) -> Result<(), Error> {
        match self {
            Self::Ranked { tree, places } => {
                if let Some(old) = places.remove(&entity) {
                    tree.remove(work, &old)?;
                }
            }
            Self::Members(members) => {
                members.remove(&entity);
            }
        }
        Ok(())
    }

    /// Row `row` admitted as `slots` read it, placed by the query's
    /// `order`.
    pub(super) fn insert(
        &mut self,
        work: &Work,
        order: &Arc<RowOrder>,
        (row, slots): (RowRef, Slots),
    ) -> Result<(), Error> {
        match self {
            Self::Ranked { tree, places } => {
                let place = place(order, row.entity(), &slots)?;
                places.insert(row.entity(), place.clone());
                tree.insert(work, place, slots)?;
            }
            Self::Members(members) => {
                members.insert(row.entity());
            }
        }
        Ok(())
    }

    /// Exactly the rows `admitted`, kept as these are.
    pub(super) fn rebuild(
        &mut self,
        work: &Work,
        order: &Arc<RowOrder>,
        admitted: Vec<(RowRef, Slots)>,
    ) -> Result<(), Error> {
        *self = match self {
            Self::Ranked { .. } => {
                let (mut entries, mut places) = (Vec::new(), BTreeMap::new());
                for (row, slots) in admitted {
                    let place = place(order, row.entity(), &slots)?;
                    places.insert(row.entity(), place.clone());
                    entries.push((place, slots));
                }
                let tree = ReductionTree::build(work, entries)?;
                Self::Ranked { tree, places }
            }
            Self::Members(_) => {
                Self::Members(admitted.iter().map(|(row, _)| row.entity()).collect())
            }
        };
        Ok(())
    }

    /// The first `limit` rows in order, by position; none unless ranked.
    pub(super) fn prefix(&self, limit: usize) -> Vec<(SortKey, (EntityId, Slots))> {
        let Self::Ranked { tree, .. } = self else {
            return Vec::new();
        };
        (tree.prefix(limit).into_iter())
            .map(|(place, slots)| (place.key.clone(), (place.key.entity(), slots.clone())))
            .collect()
    }
}
