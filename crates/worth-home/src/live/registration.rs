//! One posting per interest under the live lock. Only the range trees
//! contain ranged destinations. Their order matches the nested watch and
//! interest maps, including siblings opened after another watch.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{SchemaAspectId, TableId};
use worth_ptree::Interval;

use super::{AuthorityPosture, FieldRange, RangeKey, Reader, Subscription, Watch};
use worth_relational::InversePredicates;

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Destination {
    pub(super) watch: u64,
    pub(super) interest: u64,
}

impl Subscription {
    pub(super) fn destination(&self) -> Destination {
        Destination {
            watch: self.id,
            interest: self.interest,
        }
    }
}

pub(super) type Tree = InversePredicates<Destination>;
pub(super) type Postures = BTreeMap<AuthorityPosture, Tree>;
type Groups = BTreeMap<(Reader, SchemaAspectId), Postures>;

#[derive(Default)]
pub(super) struct BranchRoutes {
    pub(super) ordinary: BTreeSet<Destination>,
    pub(super) aspects: BTreeMap<(SchemaAspectId, usize), Tree>,
    pub(super) rows: BTreeMap<TableId, Groups>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Posting {
    Ordinary,
    Aspect((SchemaAspectId, usize), Interval<i64>),
    Row(
        TableId,
        (Reader, SchemaAspectId),
        AuthorityPosture,
        Interval<i64>,
    ),
}

impl Posting {
    pub(super) fn of(range: Option<FieldRange>, posture: AuthorityPosture) -> Self {
        let Some(range) = range else {
            return Self::Ordinary;
        };
        match range.key {
            RangeKey::Aspect(a, f) => Self::Aspect((a, f), range.bounds),
            RangeKey::Row(t, r, a) => Self::Row(t, (r, a), posture, range.bounds),
        }
    }
}

impl BranchRoutes {
    pub(super) fn is_empty(&self) -> bool {
        self.ordinary.is_empty() && self.aspects.is_empty() && self.rows.is_empty()
    }

    // Bounds have been validated before publication. An aspect range is
    // fixed for life and a row interval is a point, so distinct postings
    // cannot alias the same (tree, lower bound, destination).
    pub(super) fn replace(&mut self, id: Destination, old: Option<Posting>, next: Option<Posting>) {
        if old == next {
            return;
        }
        match next {
            None => {}
            Some(Posting::Ordinary) => {
                self.ordinary.insert(id);
            }
            Some(Posting::Aspect(field, bounds)) => {
                self.aspects.entry(field).or_default().register(id, bounds)
            }
            Some(Posting::Row(table, field, held, bounds)) => self
                .rows
                .entry(table)
                .or_default()
                .entry(field)
                .or_default()
                .entry(held)
                .or_default()
                .register(id, bounds),
        }
        match old {
            None => {}
            Some(Posting::Ordinary) => {
                self.ordinary.remove(&id);
            }
            Some(Posting::Aspect(field, bounds)) => {
                retire(&mut self.aspects, field, id, *bounds.lower())
            }
            Some(Posting::Row(table, field, held, bounds)) => {
                if let Some(groups) = self.rows.get_mut(&table) {
                    if let Some(postures) = groups.get_mut(&field) {
                        retire(postures, held, id, *bounds.lower());
                        if postures.is_empty() {
                            groups.remove(&field);
                        }
                    }
                    if groups.is_empty() {
                        self.rows.remove(&table);
                    }
                }
            }
        }
    }

    pub(super) fn rekey(&mut self, id: u64, watch: &Watch, next: AuthorityPosture) {
        if watch.posture == next {
            return;
        }
        for (interest, query) in watch.interests() {
            if let Some(range) = query.range
                && matches!(range.key, RangeKey::Row(..))
            {
                self.replace(
                    Destination {
                        watch: id,
                        interest,
                    },
                    Some(Posting::of(query.range, watch.posture)),
                    Some(Posting::of(query.range, next)),
                );
            }
        }
    }
}

fn retire<K: Ord>(trees: &mut BTreeMap<K, Tree>, key: K, id: Destination, low: i64) {
    if let Some(tree) = trees.get_mut(&key) {
        tree.unregister(id, low);
        if tree.is_empty() {
            trees.remove(&key);
        }
    }
}

/// Operator totals since open, counting query destinations per publication.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LiveDispatch {
    /// Footprints submitted for judgement.
    pub judged: u64,
    /// Destinations included because exact routing was undecidable.
    pub widened: u64,
}

impl super::Home {
    pub fn live_dispatch(&self) -> LiveDispatch {
        self.shared
            .live
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .dispatch
    }
}
