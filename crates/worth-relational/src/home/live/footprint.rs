//! Footprint subscriptions: a subscription narrowed to the aspects its
//! consumer reads ([`WatchFootprint`]). A commit's changes to other
//! aspects never reach the release fence for it, so a commit that touches
//! none of them costs it no disclosure, no delivery and no wake.
//!
//! A footprint narrows only the program rows the fence could tell: every
//! aspect of a watched table's row born or removed by the commit, its
//! presence included, still reaches the fence exactly as it would
//! unnarrowed, and the fence alone then decides what is observed, so a
//! change to a watched field the audience may not see stays untold while
//! the birth or removal of a row it sees is told even when it observes
//! none of its fields. System rows (placements, grants,
//! branch state) are never told as rows; what they and the fields a path
//! rule compares decide moves the audience's posture, which wakes the
//! subscription through its own path, which no footprint narrows.

use std::collections::BTreeSet;

use worth_id::EntityId;

use super::Subscription;
use crate::rows::{RowChange, PRESENCE, RESERVED_CLUSTERS};
use crate::view::WatchFootprint;
use crate::Error;

impl WatchFootprint {
    /// The changes the release fence judges for the subscription: those to
    /// a field of a program row whose aspect it watches, or of a watched
    /// table's row the commit bore or removed, that row's presence
    /// included. None else could tell it a row it reads.
    pub(super) fn judged(&self, changes: &[RowChange]) -> Vec<RowChange> {
        let born: BTreeSet<EntityId> = (changes.iter())
            .filter(|change| change.key.aspect() == PRESENCE && self.covers(&change.key))
            .map(|change| change.key.entity())
            .collect();
        (changes.iter())
            .filter(|change| {
                let key = &change.key;
                key.cluster() < RESERVED_CLUSTERS
                    && (self.covers(key) || born.contains(&key.entity()))
            })
            .cloned()
            .collect()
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
