//! An ordered map for pages and a membership set for folds.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_authz::{RowOrder, RowRef, SortKey};
use worth_exec::{ChargedBytes, Work};
use worth_id::EntityId;

use crate::disclose::Slots;
use crate::query::slot;
use crate::Error;

/// A row's position under the query's order: its sort key, compared by
/// the order.
#[derive(Clone)]
pub(super) struct Place {
    key: SortKey,
    order: Arc<RowOrder>,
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

/// The rows a live query admits.
pub(super) enum Rows {
    /// In the query's order, each with its row as read, for a page.
    Ranked {
        tree: BTreeMap<Place, Slots>,
        places: BTreeMap<EntityId, Place>,
    },
    /// Only which they are, for a fold.
    Members(BTreeSet<EntityId>),
}

impl Rows {
    /// No rows yet, kept in order when `ranked`.
    pub(super) fn new(ranked: bool) -> Self {
        match ranked {
            true => Self::Ranked {
                tree: BTreeMap::new(),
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
                    work.charge(1, ChargedBytes::ZERO)?;
                    tree.remove(&old);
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
                work.charge(1, ChargedBytes::ZERO)?;
                let place = Place {
                    key: order.key(row.entity(), |field| slot(&slots, field)),
                    order: order.clone(),
                };
                places.insert(row.entity(), place.clone());
                tree.insert(place, slots);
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
        let mut fresh = Self::new(self.ranked());
        for row in admitted {
            fresh.insert(work, order, row)?;
        }
        *self = fresh;
        Ok(())
    }

    /// The first `limit` rows in order, by position; none unless ranked.
    pub(super) fn prefix(&self, limit: usize) -> Vec<(SortKey, (EntityId, Slots))> {
        let Self::Ranked { tree, .. } = self else {
            return Vec::new();
        };
        tree.iter()
            .take(limit)
            .map(|(place, slots)| (place.key.clone(), (place.key.entity(), slots.clone())))
            .collect()
    }
}
