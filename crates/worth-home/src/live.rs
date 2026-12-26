//! Live subscriptions. Each subscription is one audience on one branch with
//! one dirty signal per listener. Streaming queries also retain a delivery
//! window. A commit wakes a listener only when the release fence
//! says the audience can observe at least one of its changes, so a commit
//! that touches only hidden rows costs the subscriber nothing. Callbacks run
//! after releasing the registry, writer and branch lanes.
//! When clock or fact lookup fails, the commit delivers nothing and leaves the
//! subscriber lagged, so it resynchronizes instead of missing a change.
//! A subscription narrowed to a [`worth_relational::WatchFootprint`] is told nothing of a
//! commit that changes none of what it reads.

use std::collections::BTreeMap;

use worth_authz::{Ability, Audience, Authorizer, Disclosure, RowRef};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_ptree::Interval;
use worth_signal::{DeliveryWindow, DirtySignal, SubscriberId, Wakes};

use super::Home;
use crate::Error;
use worth_relational::CommitNode;
use worth_relational::DbRoot;
use worth_relational::Facts;
use worth_relational::{admit, SubscribeOp};
use worth_relational::{AuthorityPosture, Reader, WatchFootprint};
use worth_relational::{RowChange, RowSpace};

mod authority;
mod entry;
mod footprint;
mod interest;
mod posture;
mod range;
mod registration;
mod release;

pub use entry::EntryWatch;
pub use interest::Polled;
use posture::Impact;
pub(crate) use posture::Touched;
pub use registration::LiveDispatch;

use range::{FieldRange, RangeKey};
use registration::{BranchRoutes, Destination, Posting};

/// The exact branch and resulting head of one disclosed publication.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommitNotice {
    /// The branch whose rows changed.
    pub branch: BranchId,
    /// Its head at this transition, including intermediate heads in a batch.
    pub head: CommitId,
}

/// The rows of one commit an audience can observe.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiveChange {
    pub notice: CommitNotice,
    pub rows: Vec<RowRef>,
}

enum Listener {
    Entry,
    Changes(Box<(DeliveryWindow<LiveChange>, SubscriberId)>),
    Invalidations(DirtySignal),
}

struct Interest {
    range: Option<FieldRange>,
    // A whole-audience watch never narrows to a query footprint.
    footprint: Option<Box<WatchFootprint>>,
    listener: Listener,
    lagged: u64,
    // Visible placements without rights loss reset row projections without invalidating heads.
    placement_resets: u64,
    readopted: bool,
    /// A real authority change permanently invalidates queued output from
    /// this interest, even if a later grant restores the original digest.
    interrupted: bool,
    withdrawn: bool,
}

struct Watch {
    branch: BranchId,
    /// Who observes, for the purpose it reads for.
    reader: Reader,
    // Keep the opening interest directly. Allocate a tree only when
    // another query shares the audience, preserving interest-id order.
    first: Option<(u64, Box<Interest>)>,
    shared: BTreeMap<u64, Box<Interest>>,
    /// The audience's posture on the branch as last decided: a move of it
    /// leaves the subscription lagged, so nothing decided under the old
    /// authority is delivered under the new.
    posture: AuthorityPosture,
    inputs: Option<Box<authority::Inputs>>,
}

#[derive(Default)]
pub(crate) struct Live {
    dispatch: LiveDispatch,
    watches: BTreeMap<u64, Watch>,
    /// One id per watch, independent of the number of sibling interests.
    authority: authority::WatchIndex,
    posture_checks: u64,
    next: u64,
    /// Every interest posts once on its branch, even when sharing a watch.
    ranges: BTreeMap<BranchId, BranchRoutes>,
}

impl Live {
    /// Only readers hold the home open. An entry fence has no delivery
    /// queue or callback and cannot admit a report once closing starts.
    pub(crate) fn len(&self) -> usize {
        self.watches.values().filter(|w| !w.entry_only()).count()
    }
}

/// A live query of one branch for one reader.
pub struct Subscription {
    home: Home,
    id: u64,
    interest: u64,
    branch: BranchId,
    reader: Reader,
}

impl Home {
    /// Every change `reader` can observe on `branch`.
    pub fn subscribe(
        &self,
        branch: BranchId,
        reader: impl Into<Reader>,
    ) -> Result<Subscription, Error> {
        self.watch(
            branch,
            reader.into(),
            None,
            Listener::changes(self.shared.config.live_capacity),
        )
    }

    /// Invalidate a page rebuilt from the head on every wake. Each visible
    /// commit counts as missed in poll, without retaining its change list.
    pub fn subscribe_invalidations(
        &self,
        branch: BranchId,
        reader: Reader,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Subscription, Error> {
        self.watch(
            branch,
            reader,
            None,
            Listener::Invalidations(DirtySignal::new(wake)),
        )
    }

    /// Only changes to rows whose `Int` `field` of `aspect` is, before or
    /// after, within `low..=high` as `reader` observes it: a field the
    /// reader may not read never matches.
    pub fn subscribe_range(
        &self,
        branch: BranchId,
        reader: impl Into<Reader>,
        aspect: SchemaAspectId,
        field: usize,
        range: (i64, i64),
    ) -> Result<Subscription, Error> {
        self.watch(
            branch,
            reader.into(),
            Some((RangeKey::Aspect(aspect, field), range)),
            Listener::changes(self.shared.config.live_capacity),
        )
    }

    fn observe_watch(
        &self,
        branch: BranchId,
        reader: Reader,
        entry: bool,
    ) -> Result<authority::Observation, Error> {
        let root = self.root()?;
        authority::observe(
            &root,
            &self.shared.schema,
            reader.on(branch, self.now()?),
            entry,
        )
    }

    fn watch(
        &self,
        branch: BranchId,
        reader: Reader,
        range: Option<(RangeKey, (i64, i64))>,
        listener: Listener,
    ) -> Result<Subscription, Error> {
        // Checked under the lock the close's census reads, so a watch is
        // either counted or refused.
        let mut live = self.shared.live.lock().map_err(|_| Error::Poisoned)?;
        admit::<SubscribeOp>(&self.shared.admission)?;
        let entry = matches!(listener, Listener::Entry);
        let authority::Observation { posture, inputs } =
            self.observe_watch(branch, reader, entry)?;
        let range = match range {
            Some((key, (low, high))) => Some(FieldRange {
                key,
                bounds: Interval::new(low, high)?,
            }),
            None => None,
        };

        let id = live.next;
        live.next = id.checked_add(1).ok_or(Error::Poisoned)?;
        let first = Interest::new(range, listener);
        if !entry {
            live.ranges.entry(branch).or_default().replace(
                Destination {
                    watch: id,
                    interest: id,
                },
                None,
                Some(Posting::of(range, posture)),
            );
        }
        let watch = Watch {
            branch,
            reader,
            first: Some((id, Box::new(first))),
            shared: BTreeMap::new(),
            posture,
            inputs,
        };
        live.authority.register(id, &watch);
        live.watches.insert(id, watch);
        Ok(Subscription {
            home: self.clone(),
            id,
            interest: id,
            branch,
            reader,
        })
    }

    /// Delivers `changes` (from `before` to `after` on `branch`) to every
    /// subscription that can observe one of them.
    pub(super) fn notify_live(
        &self,
        live: &mut Live,
        step: &super::shown::Transition,
        interrupted: &BTreeMap<u64, Impact>,
        wakes: &mut Vec<Wakes>,
    ) {
        let Some(branch) = step.staged.branch else {
            return;
        };
        let changes = &step.staged.changes;
        if live.watches.is_empty() || changes.is_empty() {
            return;
        }
        let (before, after) = (&*step.before, &*step.after);
        let mut lagged = Vec::new();
        let at = self.now();
        // A home authority write can recheck only a subset of readers.
        // Only a branch move already covers every watch on this branch.
        let moved = step
            .change
            .as_ref()
            .is_some_and(|change| change.branches.binary_search(&branch).is_ok());
        if !moved && !self.shared.schema.policy().inheriting().is_empty() {
            self.class_placements(live, step, interrupted, at.as_ref().ok().copied(), wakes);
        }
        let roots = (before, after);
        let matched = live.matched(self, branch, roots, changes, at.as_ref().ok().copied());
        live.dispatch.widened += matched.widened;
        let mut selected = Vec::new();
        for (destination, coverage) in matched.destinations {
            let Some(watch) = live.watches.get_mut(&destination.watch) else {
                continue;
            };
            let reader = watch.reader;
            let Ok(interest) = watch.interest(destination.interest) else {
                continue;
            };
            let relevant = coverage.candidates(changes, &mut selected);
            let watched: Vec<RowChange>;
            let relevant = match &interest.footprint {
                None => relevant,
                Some(footprint) => {
                    live.dispatch.judged += 1;
                    watched = footprint::judged(footprint, relevant);
                    if watched.is_empty() {
                        continue;
                    }
                    &watched
                }
            };
            let observed = at.clone().and_then(|at| {
                let audience = reader.on(branch, at);
                // Relation rows live outside the program clusters scanned by
                // observed_rows. A disclosed edge alone still publishes a head.
                let edge = interest.range.is_none()
                    && interest.footprint.is_none()
                    && interrupted.get(&destination.watch) == Some(&Impact::DisclosedEdge);
                self.disclosed_change(audience, interest.range, (before, after), relevant, edge)
            });
            match observed {
                Ok(Some(change)) => match &mut interest.listener {
                    Listener::Entry => {}
                    Listener::Changes(stream) => {
                        let wake = stream.0.publish(change);
                        if !interrupted.contains_key(&destination.watch) {
                            wakes.push(wake);
                        }
                    }
                    Listener::Invalidations(signal) => {
                        if interest.lagged == 0 {
                            lagged.push(signal.wake());
                        }
                        interest.lagged += 1;
                    }
                },
                Ok(None) => {}
                Err(_) => {
                    interest.lagged += 1;
                    lagged.extend(interest.wake());
                }
            }
        }
        // Preserve publication order: data first, then invalidations.
        wakes.extend(lagged);
    }

    fn disclosed_change(
        &self,
        audience: Audience,
        range: Option<FieldRange>,
        roots: (&DbRoot, &DbRoot),
        changes: &[RowChange],
        disclosed_edge: bool,
    ) -> Result<Option<LiveChange>, Error> {
        self.with_live_disclosures(audience, roots, None, |heads, disclosures| {
            let rows = self.observed_rows(range, disclosures, heads, changes)?;
            Ok((disclosed_edge || !rows.is_empty()).then_some(LiveChange {
                notice: CommitNotice {
                    branch: audience.branch(),
                    head: heads.1.id,
                },
                rows,
            }))
        })
    }

    /// Use the same two authority decisions for predicate probes and the
    /// release fence. A failed fact read must invalidate either result.
    fn with_live_disclosures<T>(
        &self,
        audience: Audience,
        roots: (&DbRoot, &DbRoot),
        denied: Option<T>,
        read: impl FnOnce(
            (&CommitNode, &CommitNode),
            (&Disclosure<'_>, &Disclosure<'_>),
        ) -> Result<Option<T>, Error>,
    ) -> Result<Option<T>, Error> {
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
        let policy = self.shared.schema.policy();
        let observed = (|| {
            let current = Authorizer::new(&new_facts, policy).access(audience)?;
            // Row rights may outlive branch entry. Gate the publication
            // before any destination can receive data or a dirty edge.
            if !current
                .check_branch(Ability::Enter, audience.branch())
                .is_allowed()
            {
                return Ok(denied);
            }
            let before = Disclosure::at_head(Authorizer::new(&old_facts, policy).access(audience)?);
            let after = Disclosure::at_head(current);
            read((&old, &new), (&before, &after))
        })();
        old_facts.settle()?;
        new_facts.settle()?;
        observed
    }
}

fn scope_of(rows: &RowSpace, entity: EntityId) -> Result<Option<worth_id::ScopeKey>, Error> {
    Ok(rows.placement(entity)?.map(|found| found.scope))
}
