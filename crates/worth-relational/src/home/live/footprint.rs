//! Footprint subscriptions: a subscription narrowed to the aspects its
//! consumer reads. A commit's changes to other aspects never reach the
//! release fence for it, so a commit that touches none of them costs it no
//! disclosure, no delivery and no wake.
//!
//! A footprint narrows only the program rows the fence could tell: every
//! aspect of a watched table's row born or removed by the commit still
//! reaches the fence exactly as it would unnarrowed, and the fence alone
//! then decides what is observed, so a change to a watched field the
//! audience may not see stays untold. System rows (placements, grants,
//! branch state) are never told as rows; what they and the fields a path
//! rule compares decide moves the audience's posture, which wakes the
//! subscription through its own path, which no footprint narrows.

use std::collections::BTreeSet;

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

    /// The changes the release fence judges for the subscription: those to
    /// a field of a program row whose aspect it watches, or of a watched
    /// table's row the commit bore or removed. None else could tell it a
    /// row it reads.
    pub(super) fn judged(&self, changes: &[RowChange]) -> Vec<RowChange> {
        let program = |change: &&RowChange| change.key.cluster() < RESERVED_CLUSTERS;
        let born: BTreeSet<EntityId> = (changes.iter().filter(program))
            .filter(|change| change.key.aspect() == PRESENCE)
            .map(|change| change.key.entity())
            .filter(|entity| self.reads(entity.table()))
            .collect();
        (changes.iter().filter(program))
            .filter(|change| change.key.aspect() != PRESENCE)
            .filter(|change| {
                let (key, entity) = (&change.key, change.key.entity());
                self.watches(entity.table(), key.aspect()) || born.contains(&entity)
            })
            .cloned()
            .collect()
    }

    fn watches(&self, table: TableId, aspect: SchemaAspectId) -> bool {
        self.aspects.contains(&(table, aspect))
    }

    /// Whether the footprint watches any aspect of `table`'s rows.
    fn reads(&self, table: TableId) -> bool {
        (self.aspects.iter()).any(|(watched, _)| *watched == table)
    }
}

impl Subscription {
    /// Narrows the subscription to `footprint`: a commit is told to it only
    /// when it changes an aspect the footprint watches and the audience
    /// observes that change. Moves of the audience's posture are told
    /// whatever the footprint.
    pub fn narrow(&self, footprint: WatchFootprint) -> Result<(), Error> {
        self.with(|watch| {
            watch.footprint = Some(footprint);
            Ok(())
        })
    }
}
