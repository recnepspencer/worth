//! Footprint subscriptions: a subscription narrowed to the aspects its
//! consumer reads ([`WatchFootprint`]). A commit's changes to other
//! aspects never reach its release fence and never wake it.
//!
//! A footprint narrows only the program rows the fence could tell: every
//! aspect of a candidate born or removed by the commit, including its
//! presence, still reaches the fence. The fence tells the birth or removal
//! of a visible row even when none of its fields are disclosed.
//! A changed scope also brings that table's presence to the fence, even
//! if its physical key stayed put. System rows are never told as rows.
//! Authority posture has its own wake path, which no footprint narrows.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::EntityId;

use super::registration::Routes;
use super::release::moved;
use super::{Live, Posting, Subscription};
use crate::Error;

use worth_relational::WatchFootprint;
use worth_relational::{RowChange, PRESENCE, RESERVED_CLUSTERS};

/// The changes the release fence judges for the subscription: those to
/// a field of a program row whose aspect it watches, or of a watched
/// table's row the commit bore or removed, that row's presence
/// included. None else could tell it a row it reads.
pub(super) fn judged(footprint: &WatchFootprint, changes: &[RowChange]) -> Vec<RowChange> {
    let born: BTreeSet<EntityId> = (changes.iter())
        .filter(|change| {
            change.key.cluster() < RESERVED_CLUSTERS
                && change.key.aspect() == PRESENCE
                && footprint.covers(&change.key)
        })
        .map(|change| change.key.entity())
        .collect();
    (changes.iter())
        .filter(|change| {
            let key = &change.key;
            (moved(change) && footprint.watches_placement(key.entity()))
                || footprint.covers(key)
                || footprint.covers_posting(change)
                || worth_relational::is_lineage_row(key)
                || key.cluster() < RESERVED_CLUSTERS && born.contains(&key.entity())
        })
        .cloned()
        .collect()
}

impl Subscription {
    /// Narrows the subscription to `footprint`: a commit is told to it only
    /// when it changes an aspect the footprint watches and the audience
    /// observes that change. Moves of the audience's posture are told
    /// whatever the footprint.
    pub fn narrow(&self, footprint: WatchFootprint) -> Result<(), Error> {
        let mut live = self.home.shared.live.lock().map_err(|_| Error::Poisoned)?;
        let Live {
            watches,
            ranges,
            records,
            ..
        } = &mut *live;
        let watch = watches.get_mut(&self.id).ok_or(Error::Poisoned)?;
        let (branch, reader, posture) = (watch.branch, watch.reader, watch.posture);
        let footprint = (watch.interests())
            .filter_map(|(_, sibling)| sibling.footprint.as_ref())
            .find(|held| ***held == footprint)
            .cloned()
            .unwrap_or_else(|| Arc::new(footprint));
        let interest = watch.interest(self.interest)?;
        let footprint = (!footprint.is_broad() || footprint.has_groups()).then_some(footprint);
        if interest.range.is_none() {
            let schema = &self.home.shared.schema;
            let held = interest.routes(schema, reader);
            let next = footprint
                .as_deref()
                .filter(|fp| !fp.is_broad())
                .map(|fp| Routes::of(schema, reader, fp));
            ranges.entry(branch).or_default().replace(
                self.destination(),
                Some(Posting::of(held.as_ref(), posture)),
                Some(Posting::of(next.as_ref(), posture)),
            );
        }
        records.replace(
            self.destination(),
            interest.footprint.as_deref(),
            footprint.as_deref(),
        );
        interest.footprint = footprint;
        live.narrowed = live.narrowed.wrapping_add(1);
        Ok(())
    }
}
