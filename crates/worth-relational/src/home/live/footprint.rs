//! Footprint subscriptions: a subscription narrowed to the aspects its
//! consumer reads. A commit's changes to other aspects never reach the
//! release fence for it, so a commit that touches none of them costs it no
//! disclosure, no delivery and no wake.
//!
//! Nothing that decides what the audience may observe is ever narrowed
//! away: system rows (placements, grants, branch state), the aspects the
//! policy's path rules compare, and every aspect of a watched table's row
//! born or removed by the commit still reach the fence exactly as they
//! would unnarrowed; the fence alone then decides what is observed, so a
//! change to a watched field the audience may not see stays untold. Moves
//! of the audience's posture wake the subscription through their own path,
//! which no footprint narrows.

use std::collections::BTreeSet;

use worth_authz::RebacPolicy;
use worth_id::{EntityId, SchemaAspectId, TableId};

use super::Subscription;
use crate::rows::{RowChange, PRESENCE, RESERVED_CLUSTERS};
use crate::Error;

/// The aspects of rows of each table a subscription's consumer reads;
/// changes to any other aspect of a program row are never delivered to it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WatchFootprint {
    aspects: BTreeSet<(TableId, SchemaAspectId)>,
}

impl WatchFootprint {
    /// Watches nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Also watches `aspect` of the rows of `table`.
    pub fn with(mut self, table: TableId, aspect: SchemaAspectId) -> Self {
        self.aspects.insert((table, aspect));
        self
    }

    fn watches(&self, table: TableId, aspect: SchemaAspectId) -> bool {
        self.aspects.contains(&(table, aspect))
    }
}

/// A footprint as a subscription applies it, with the aspects the policy
/// decides disclosure by, which no footprint narrows away.
pub(super) struct Narrowed {
    footprint: WatchFootprint,
    deciding: Vec<SchemaAspectId>,
}

impl Narrowed {
    fn of(footprint: WatchFootprint, policy: &RebacPolicy) -> Self {
        Self {
            footprint,
            deciding: policy.deciding_aspects(),
        }
    }

    /// The changes the release fence still judges for the subscription:
    /// every one but a change to an aspect of a program row it neither
    /// watches nor decides disclosure by, of a row the commit neither bore
    /// nor removed.
    pub(super) fn judged(&self, changes: &[RowChange]) -> Vec<RowChange> {
        let born: BTreeSet<EntityId> = (changes.iter())
            .filter(|change| change.key.cluster() < RESERVED_CLUSTERS)
            .filter(|change| change.key.aspect() == PRESENCE)
            .map(|change| change.key.entity())
            .filter(|entity| self.reads(entity.table()))
            .collect();
        (changes.iter())
            .filter(|change| {
                let (key, entity) = (&change.key, change.key.entity());
                key.cluster() >= RESERVED_CLUSTERS
                    || self.deciding.binary_search(&key.aspect()).is_ok()
                    || self.footprint.watches(entity.table(), key.aspect())
                    || born.contains(&entity)
            })
            .cloned()
            .collect()
    }

    /// Whether the footprint watches any aspect of `table`'s rows.
    fn reads(&self, table: TableId) -> bool {
        (self.footprint.aspects.iter()).any(|(watched, _)| *watched == table)
    }
}

impl Subscription {
    /// Narrows the subscription to `footprint`: a commit is told to it only
    /// when it changes an aspect the footprint watches, or one that decides
    /// what the audience observes, and the audience observes that change.
    /// Moves of the audience's posture are told whatever the footprint.
    pub fn narrow(&self, footprint: WatchFootprint) -> Result<(), Error> {
        let narrowed = Narrowed::of(footprint, self.home.shared.schema.policy());
        self.with(|watch| {
            watch.footprint = Some(narrowed);
            Ok(())
        })
    }
}
