//! Live subscriptions. Each subscription is one audience on one branch with
//! its own delivery window; a commit wakes it only when the release fence
//! says the audience can observe at least one of its changes, so a commit
//! that touches only hidden rows costs the subscriber nothing. Wakes are
//! delivered after every lock is released. A commit whose disclosure cannot
//! be decided (the clock or a fact failed) delivers nothing and leaves the
//! subscriber lagged, so it resynchronizes instead of missing a change.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_authz::{
    Audience, Authorizer, DisclosedRow, Disclosure, ReleaseFence, RowChange as Change, RowRef,
    RowShape,
};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_signal::{Delivery, DeliveryWindow, SubscriberId, Wakes};
use worth_value::Value;

use super::Home;
use crate::commit::DbRoot;
use crate::constraints::Facts;
use crate::git::CommitNode;
use crate::indexes::InversePredicates;
use crate::lifecycle::{admit, SubscribeOp};
use crate::rows::{directory_key, DirectoryRow, RowChange, RowSpace, PRESENCE, RESERVED_CLUSTERS};
use crate::Error;

/// The rows of one commit an audience can observe.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiveChange {
    pub commit: Option<CommitId>,
    pub rows: Vec<RowRef>,
}

struct Watch {
    branch: BranchId,
    principal: EntityId,
    /// Only changes whose disclosed `Int` field of this aspect lies in the
    /// range.
    range: Option<FieldRange>,
    window: DeliveryWindow<LiveChange>,
    subscriber: SubscriberId,
    /// Commits it could not be told about since its last poll.
    lagged: u64,
    /// Its dirty callback, also called when a commit leaves it lagged.
    dirty: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// An `Int` field range a subscription narrows to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FieldRange {
    aspect: SchemaAspectId,
    field: usize,
    low: i64,
    high: i64,
}

impl FieldRange {
    /// Whether the audience observes the watched field of `row`, and its
    /// value lies in the range. A withheld field never matches, so a range
    /// decides nothing from values the audience may not see.
    fn holds(&self, row: Option<&DisclosedRow>) -> bool {
        match row.and_then(|row| row.field(self.field)?.value()) {
            Some(Value::Int(value)) => (self.low..=self.high).contains(value),
            _ => false,
        }
    }
}

#[derive(Default)]
pub(crate) struct Live {
    watches: BTreeMap<u64, Watch>,
    next: u64,
    /// Per watched field, the inverse predicate tree of subscription ranges.
    ranges: BTreeMap<(SchemaAspectId, usize), InversePredicates>,
}

impl Live {
    /// Subscriptions open now.
    pub(crate) fn len(&self) -> usize {
        self.watches.len()
    }
}

fn int_at(fields: Option<&[Value]>, field: usize) -> Option<i64> {
    let Value::Int(value) = fields?.get(field)? else {
        return None;
    };
    Some(*value)
}

impl Live {
    /// Per range watch, the changes whose watched field (before or after)
    /// falls in its range, found by stabbing the inverse predicate trees.
    fn matched(&self, changes: &[RowChange]) -> BTreeMap<u64, Vec<usize>> {
        let mut matched: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
        for (at, change) in changes.iter().enumerate() {
            for ((_, field), tree) in self
                .ranges
                .range((change.key.aspect(), 0)..=(change.key.aspect(), usize::MAX))
            {
                let values = [
                    int_at(
                        change.before.as_ref().map(|row| row.cell().as_ref()),
                        *field,
                    ),
                    int_at(change.after.as_deref(), *field),
                ];
                let mut hit: Vec<u64> = values
                    .into_iter()
                    .flatten()
                    .flat_map(|value| tree.stab(value))
                    .collect();
                hit.sort_unstable();
                hit.dedup();
                for watch in hit {
                    matched.entry(watch).or_default().push(at);
                }
            }
        }
        matched
    }
}

/// A live query of one branch for one principal.
pub struct Subscription {
    home: Home,
    id: u64,
}

impl Home {
    /// Every change `principal` can observe on `branch`.
    pub fn subscribe(&self, branch: BranchId, principal: EntityId) -> Result<Subscription, Error> {
        self.watch(branch, principal, None)
    }

    /// Only changes to rows whose `Int` `field` of `aspect` is, before or
    /// after, within `low..=high` as `principal` observes it: a field the
    /// principal may not read never matches.
    pub fn subscribe_range(
        &self,
        branch: BranchId,
        principal: EntityId,
        aspect: SchemaAspectId,
        field: usize,
        range: (i64, i64),
    ) -> Result<Subscription, Error> {
        self.watch(
            branch,
            principal,
            Some(FieldRange {
                aspect,
                field,
                low: range.0,
                high: range.1,
            }),
        )
    }

    fn watch(
        &self,
        branch: BranchId,
        principal: EntityId,
        range: Option<FieldRange>,
    ) -> Result<Subscription, Error> {
        // Checked under the lock the close's census reads, so a watch is
        // either counted or refused.
        let mut live = self.shared.live.lock().map_err(|_| Error::Poisoned)?;
        admit::<SubscribeOp>(&self.shared.admission)?;
        let mut window = DeliveryWindow::new(self.shared.config.live_capacity);
        let subscriber = window.subscribe();
        let id = live.next;
        if let Some(narrow) = range {
            live.ranges
                .entry((narrow.aspect, narrow.field))
                .or_default()
                .register(id, narrow.low, narrow.high)?;
        }
        live.next += 1;
        live.watches.insert(
            id,
            Watch {
                branch,
                principal,
                range,
                window,
                subscriber,
                lagged: 0,
                dirty: None,
            },
        );
        Ok(Subscription {
            home: self.clone(),
            id,
        })
    }

    /// Delivers `changes` (from `before` to `after` on `branch`) to every
    /// subscription that can observe one of them.
    pub(crate) fn notify_live(
        &self,
        branch: BranchId,
        before: &DbRoot,
        after: &DbRoot,
        changes: &[RowChange],
    ) {
        let mut wakes: Vec<Wakes> = Vec::new();
        let mut lagged: Vec<Arc<dyn Fn() + Send + Sync>> = Vec::new();
        if let Ok(mut live) = self.shared.live.lock() {
            let at = self.now();
            let matched = live.matched(changes);
            for (id, watch) in live
                .watches
                .iter_mut()
                .filter(|(_, watch)| watch.branch == branch)
            {
                let narrowed: Vec<RowChange>;
                let relevant = match watch.range {
                    None => changes,
                    Some(_) => {
                        // A hit is the position of one of `changes`.
                        narrowed = matched.get(id).map_or_else(Vec::new, |hits| {
                            hits.iter().flat_map(|&i| changes.get(i)).cloned().collect()
                        });
                        &narrowed
                    }
                };
                let observed = at.clone().and_then(|at| {
                    let audience = Audience::new(watch.principal, branch, at);
                    self.disclosed_change(audience, watch.range, (before, after), relevant)
                });
                match observed {
                    Ok(Some(change)) => wakes.push(watch.window.publish(change)),
                    Ok(None) => {}
                    Err(_) => {
                        watch.lagged += 1;
                        lagged.extend(watch.dirty.clone());
                    }
                }
            }
        }
        for wake in wakes {
            wake.notify();
        }
        for dirty in lagged {
            dirty();
        }
    }

    fn disclosed_change(
        &self,
        audience: Audience,
        range: Option<FieldRange>,
        roots: (&DbRoot, &DbRoot),
        changes: &[RowChange],
    ) -> Result<Option<LiveChange>, Error> {
        let (old, new) = match (
            roots.0.head(audience.branch()),
            roots.1.head(audience.branch()),
        ) {
            (Ok(old), Ok(new)) => (old, new),
            (Err(Error::UnknownBranch(_)), _) | (_, Err(Error::UnknownBranch(_))) => {
                return Ok(None)
            }
            (Err(refused), _) | (_, Err(refused)) => return Err(refused),
        };
        let old_facts = Facts::new(&roots.0.home_rows, &old.snapshot.rows);
        let new_facts = Facts::new(&roots.1.home_rows, &new.snapshot.rows);
        let observed = self.observed_rows(
            audience,
            range,
            (&old_facts, &new_facts),
            (&old, &new),
            changes,
        );
        old_facts.settle()?;
        new_facts.settle()?;
        let rows = observed?;
        Ok((!rows.is_empty()).then(|| LiveChange {
            commit: Some(new.id),
            rows,
        }))
    }

    /// The changed rows `audience` may observe across the two heads; with a
    /// `range`, only those whose disclosed watched field lies in it.
    fn observed_rows(
        &self,
        audience: Audience,
        range: Option<FieldRange>,
        facts: (&LiveFacts<'_>, &LiveFacts<'_>),
        heads: (&CommitNode, &CommitNode),
        changes: &[RowChange],
    ) -> Result<Vec<RowRef>, Error> {
        let (old, new) = heads;
        let policy = self.shared.schema.policy();
        let (old_facts, new_facts) = facts;
        let before = Disclosure::at_head(Authorizer::new(old_facts, policy).access(audience)?);
        let after = Disclosure::at_head(Authorizer::new(new_facts, policy).access(audience)?);
        let fence = ReleaseFence::new(&before, &after);
        let mut rows = Vec::new();
        for change in changes.iter().filter(|change| {
            change.key.cluster() < RESERVED_CLUSTERS && change.key.aspect() != PRESENCE
        }) {
            let entity = change.key.entity();
            let Some(scope) =
                scope_of(&new.snapshot.rows, entity)?.or(scope_of(&old.snapshot.rows, entity)?)
            else {
                continue;
            };
            let shape: RowShape = self.shared.schema.aspect(change.key.aspect())?.shape();
            let reference = RowRef::new(entity, scope);
            let observed = match (&change.before, &change.after) {
                (None, Some(after)) => Change::inserted(reference, &shape, after),
                (Some(before), Some(after)) => {
                    Change::updated(reference, &shape, before.cell(), after)
                }
                (Some(before), None) => Change::deleted(reference, &shape, before.cell()),
                (None, None) => continue,
            };
            if !fence.discloses(&observed)? {
                continue;
            }
            if let Some(range) = range {
                let seen = |disclosure: &Disclosure<'_>, cell: Option<&[Value]>| match cell {
                    Some(cell) => disclosure.project(reference, &shape, cell),
                    None => Ok(None),
                };
                let was = seen(
                    &before,
                    change.before.as_ref().map(|row| row.cell().as_ref()),
                )?;
                let now = seen(&after, change.after.as_deref())?;
                if !range.holds(was.as_ref()) && !range.holds(now.as_ref()) {
                    continue;
                }
            }
            rows.push(reference);
        }
        Ok(rows)
    }
}

type LiveFacts<'a> = Facts<'a, RowSpace, RowSpace>;

fn scope_of(rows: &RowSpace, entity: EntityId) -> Result<Option<worth_id::ScopeKey>, Error> {
    rows.get(&directory_key(entity))?
        .map(|row| DirectoryRow::decode(row.cell()).map(|found| found.scope))
        .transpose()
}

impl Subscription {
    fn with<R>(&self, f: impl FnOnce(&mut Watch) -> Result<R, Error>) -> Result<R, Error> {
        let mut live = self.home.shared.live.lock().map_err(|_| Error::Poisoned)?;
        let watch = live.watches.get_mut(&self.id).ok_or(Error::Poisoned)?;
        f(watch)
    }

    /// Calls `callback` when a change this audience can observe arrives
    /// after it caught up.
    pub fn on_dirty(&self, callback: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        let callback: Arc<dyn Fn() + Send + Sync> = Arc::new(callback);
        self.with(|watch| {
            let wake = callback.clone();
            watch.window.on_dirty(watch.subscriber, move || wake())?;
            watch.dirty = Some(callback);
            Ok(())
        })
    }

    /// The observable changes since the last poll, and how many it missed:
    /// evicted before it read them, or commits it could not be told about.
    /// Having missed any, it gets no changes and must resynchronize.
    pub fn poll(&self) -> Result<(Vec<Arc<LiveChange>>, u64), Error> {
        self.with(|watch| {
            let lagged = std::mem::take(&mut watch.lagged);
            Ok(match watch.window.poll(watch.subscriber)? {
                Delivery::Items(items) if lagged == 0 => (items, 0),
                Delivery::Items(_) => (Vec::new(), lagged),
                Delivery::Lagged { missed } => (Vec::new(), missed + lagged),
            })
        })
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Ok(mut live) = self.home.shared.live.lock()
            && let Some(Watch {
                range: Some(narrow),
                ..
            }) = live.watches.remove(&self.id)
            && let Some(tree) = live.ranges.get_mut(&(narrow.aspect, narrow.field))
        {
            tree.unregister(self.id, narrow.low);
        }
    }
}
