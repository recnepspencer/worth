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

use worth_authz::FieldPolicy;
use worth_id::EntityId;
use worth_ptree::Interval;

use super::range::{FieldRange, RangeKey};
use super::release::moved;
use super::{Live, Posting, Subscription};
use crate::rows::{RowChange, PRESENCE, RESERVED_CLUSTERS};
use crate::schema::IndexDecl;
use crate::view::WatchFootprint;
use crate::Error;

impl WatchFootprint {
    /// Only the spine can establish that a raw key is open on every
    /// visible row. Never let a withheld value decide a wake.
    fn predicate(&self, subscription: &Subscription) -> Option<FieldRange> {
        let schema = &subscription.home.shared.schema;
        let (table, aspect, key) = self.equality()?;
        let decl = schema.aspect(aspect).ok()?;
        (decl.table() == table
            && decl.policies() == [FieldPolicy::Open]
            && schema
                .indexes()
                .contains(&IndexDecl::Ordered { aspect, field: 0 }))
        .then_some(FieldRange {
            key: RangeKey::Row(table, subscription.reader, aspect),
            bounds: Interval::new(key, key).ok()?,
        })
    }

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
                (moved(change) && self.watches_table(key.entity().table()))
                    || key.cluster() < RESERVED_CLUSTERS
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
        let mut live = self.home.shared.live.lock().map_err(|_| Error::Poisoned)?;
        let Live {
            watches, ranges, ..
        } = &mut *live;
        let watch = watches.get_mut(&self.id).ok_or(Error::Poisoned)?;
        let posture = watch.posture;
        let interest = watch.interest(self.interest)?;
        let old = interest.range;
        // A subscription opened as an aspect range retains that restriction.
        let next = match old {
            Some(FieldRange {
                key: RangeKey::Aspect(..),
                ..
            }) => old,
            _ => footprint.predicate(self),
        };
        if old != next {
            ranges
                .get_mut(&self.branch)
                .ok_or(Error::Poisoned)?
                .replace(
                    self.destination(),
                    Some(Posting::of(old, posture)),
                    Some(Posting::of(next, posture)),
                );
        }
        interest.range = next;
        **interest.footprint.get_or_insert_default() = footprint;
        Ok(())
    }
}
