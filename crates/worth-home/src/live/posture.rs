//! Live subscriptions under moving authority. A subscription remembers its
//! audience's posture; a delta that may move it (an authorization row, a
//! branch's protection, a relation epoch) re-decides it on the root that
//! delta made, and a poll re-decides it at the clock's instant, which
//! catches a grant window opening or lapsing with no commit. A move leaves
//! the subscription lagged and wakes it, so it resynchronizes under the new
//! authority instead of delivering rows decided under the old.
//!
//! A deciding edge can join a hidden row to a readable one without
//! changing the reader's rights. For an epoch-only move, compare the
//! readable rights in the affected closure at both heads. Adopt silently
//! when they agree and no deciding edge was disclosed. An undecidable
//! comparison still forces a resync.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_authz::{Ability, Audience, Disclosure, FactReader, RebacPolicy, RowRef};
use worth_id::{BranchId, EntityId};
use worth_value::Timestamp;

use super::{scope_of, BranchRoutes, Live, LiveChange, Subscription, Watch};
use crate::shown::Transition;
use crate::{Error, Home};
use worth_relational::{moves_relation, DbRoot, Facts, Schema, Staged};
use worth_relational::{named, RowChange, SystemCluster, NO_ITEM};
use worth_relational::{posture_of, AuthorityPosture};

/// What a delta moved that authorization reads from its branch: the branch
/// it committed to and the entities whose placements, deciding edges (both
/// ends) or path-compared fields it changed, ascending.
pub(crate) struct Touched<'a> {
    branch: Option<BranchId>,
    entities: Vec<EntityId>,
    edges: Vec<&'a RowChange>,
}

impl<'a> Touched<'a> {
    pub(crate) fn of(schema: &Schema, staged: &'a Staged) -> Self {
        Self::from_changes(schema, staged.branch, &staged.changes)
    }

    pub(super) fn from_changes(
        schema: &Schema,
        branch: Option<BranchId>,
        changes: &'a [RowChange],
    ) -> Self {
        let decides = moves_relation(schema);
        let mut entities = Vec::new();
        let mut edges = Vec::new();
        for change in changes.iter().filter(|change| decides(change)) {
            if change.key.cluster() == SystemCluster::RelationOut.id() {
                edges.push(change);
            }
            entities.push(change.key.entity());
            if change.key.item() != NO_ITEM {
                entities.push(change.key.item());
            }
        }
        entities.sort_unstable();
        entities.dedup();
        Self {
            branch,
            entities,
            edges,
        }
    }
}

impl Watch {
    /// Takes `posture` as the audience's now, `None` when it could not be
    /// decided: answers whether it moved, leaving the watch lagged if so.
    pub(super) fn repost(
        &mut self,
        id: u64,
        routes: &mut BranchRoutes,
        posture: Option<AuthorityPosture>,
    ) -> bool {
        let moved = posture != Some(self.posture);
        if let Some(posture) = posture {
            routes.rekey(id, self, posture);
            self.posture = posture;
        }
        if moved {
            self.interrupt(false);
        }
        moved
    }

    fn interrupt(&mut self, placement_only: bool) {
        for (_, listener) in self.interests_mut() {
            listener.interrupted = true;
            listener.lagged += 1;
            listener.placement_resets += u64::from(placement_only);
        }
    }

    /// Takes `posture` as the audience's now without counting a lag: it
    /// differs from the held one only by what the audience cannot observe.
    fn adopt(&mut self, id: u64, routes: &mut BranchRoutes, posture: AuthorityPosture) {
        routes.rekey(id, self, posture);
        self.posture = posture;
        for (_, listener) in self.interests_mut() {
            listener.readopted = true;
        }
    }
}

impl Home {
    /// Physical watch rechecks during publication, for operator diagnostics.
    pub fn live_posture_checks(&self) -> Result<u64, Error> {
        Ok(self
            .shared
            .live
            .lock()
            .map_err(|_| Error::Poisoned)?
            .posture_checks)
    }

    /// Re-decides, on `after`, the posture of every subscription `change`
    /// may have moved, and defers each wake until publication, unless
    /// only its branch's relation epoch moved without a visible change.
    pub(crate) fn live_postures_moved(
        &self,
        live: &mut Live,
        transition: &Transition,
        touched: &Touched<'_>,
        interrupted: &mut BTreeSet<u64>,
        woken: &mut Vec<worth_signal::Wakes>,
    ) {
        if live.watches.is_empty() {
            return;
        }
        let Some(change) = &transition.change else {
            return;
        };
        let (before, after) = (&*transition.before, &*transition.after);
        let at = self.now().ok();
        let affected = at.and_then(|at| live.authority.affected_watches(transition, at));
        let policy = self.shared.schema.policy();
        let mut recheck = |id, watch: &mut Watch| {
            live.posture_checks = live.posture_checks.saturating_add(1);
            let audience = at.map(|at| watch.reader.on(watch.branch, at));
            if watch.entry_only() {
                if change.authority {
                    live.authority
                        .recheck_entry(id, watch, after, &self.shared.schema, audience);
                }
                return;
            }
            let posture = |root: &DbRoot| {
                let head = root.head(watch.branch).ok()?;
                posture_of(root, policy, audience?, &head).ok()
            };
            let state = audience
                .and_then(|a| super::authority::observe(after, &self.shared.schema, a, false).ok());
            let unseen = !change.authority
                && touched.branch == Some(watch.branch)
                && posture(before) == Some(watch.posture)
                && audience.is_some_and(|audience| {
                    matches!(self.sees_any(audience, (before, after), touched), Ok(false))
                });
            let now = live.authority.update(id, watch, state);
            let routes = live.ranges.entry(watch.branch).or_default();
            match (unseen, now) {
                (true, Some(now)) => watch.adopt(id, routes, now),
                (true, None) | (false, _) => {
                    if watch.repost(id, routes, now) {
                        interrupted.insert(id);
                        if change.authority
                            && lost_assignment(watch, before, after).unwrap_or(false)
                        {
                            for (_, interest) in watch.interests_mut() {
                                interest.withdrawn = true;
                            }
                        }
                        woken.extend(watch.interests().filter_map(|(_, i)| i.wake()));
                    }
                }
            }
        };
        if let Some(ids) = affected {
            for id in ids {
                if let Some(watch) = live.watches.get_mut(&id) {
                    recheck(id, watch);
                }
            }
        } else {
            for (&id, watch) in &mut live.watches {
                if change.authority || change.branches.binary_search(&watch.branch).is_ok() {
                    recheck(id, watch);
                }
            }
        }
    }

    /// Visible births reset streams just like hidden edges moving into sight.
    pub(super) fn class_placements(
        &self,
        live: &mut Live,
        transition: &Transition,
        interrupted: &BTreeSet<u64>,
        audience_at: Option<worth_value::Timestamp>,
        wakes: &mut Vec<worth_signal::Wakes>,
    ) {
        let touched = Touched::of(&self.shared.schema, &transition.staged);
        if touched.edges.is_empty() {
            return;
        }
        let roots = (&*transition.before, &*transition.after);
        for (id, watch) in &mut live.watches {
            if interrupted.contains(id)
                || Some(watch.branch) != touched.branch
                || watch.entry_only()
            {
                continue;
            }
            let visible = audience_at.and_then(|at| {
                let audience = watch.reader.on(watch.branch, at);
                self.sees_any(audience, roots, &touched).ok()
            });
            if visible != Some(false) {
                watch.interrupt(visible == Some(true));
                wakes.extend(watch.interests().filter_map(|(_, i)| i.wake()));
            }
        }
    }

    /// Whether any readable row gained or lost rights, including field
    /// capabilities. Visible placements and deciding edge writes also
    /// require resync, even when rights stay the same.
    /// Every changed policy edge has both ends in `touched`, so traversing
    /// from those seeds reaches the same closure on either side: only
    /// links between seeds can differ.
    pub(super) fn sees_any(
        &self,
        audience: Audience,
        roots: (&DbRoot, &DbRoot),
        touched: &Touched<'_>,
    ) -> Result<bool, Error> {
        let policy = self.shared.schema.policy();
        let changed = self.with_live_disclosures(
            audience,
            roots,
            Some(false),
            |(old, new), (before, after)| {
                let visible = |rows, disclosure: &Disclosure<'_>, entity| -> Result<_, Error> {
                    let Some(scope) = scope_of(rows, entity)? else {
                        return Ok(None);
                    };
                    let rights = disclosure.rights(RowRef::new(entity, scope))?;
                    Ok(rights.contains(Ability::Read).then_some((scope, rights)))
                };
                // A merge can restamp a disclosed policy edge without
                // changing rights. Check both endpoints and the optional
                // identity together under the authority of that snapshot.
                for change in &touched.edges {
                    for (rows, disclosure, cell) in [
                        (
                            &old.snapshot.rows,
                            before,
                            change.before.as_ref().map(|row| row.cell()),
                        ),
                        (&new.snapshot.rows, after, change.after.as_ref()),
                    ] {
                        let Some(cell) = cell else { continue };
                        if visible(rows, disclosure, change.key.entity())?.is_some()
                            && visible(rows, disclosure, change.key.item())?.is_some()
                            && match named(cell) {
                                Some(id) => visible(rows, disclosure, id)?.is_some(),
                                None => true,
                            }
                        {
                            return Ok(Some(true));
                        }
                    }
                }
                // At a stable epoch only new children can have deciding
                // edges. Those were checked above, so skip their siblings.
                if old.relation_epoch == new.relation_epoch {
                    return Ok(Some(false));
                }
                let facts = Facts::new(&roots.0.home_rows, &old.snapshot.rows);
                let entities = affected(&facts, policy, &touched.entities);
                facts.settle()?;
                let Some(entities) = entities else {
                    return Ok(None);
                };
                for entity in entities {
                    if visible(&old.snapshot.rows, before, entity)?
                        != visible(&new.snapshot.rows, after, entity)?
                    {
                        return Ok(Some(true));
                    }
                }
                Ok(Some(false))
            },
        )?;
        Ok(changed.unwrap_or(true))
    }
}

/// Every entity whose rights `touched` may decide under `policy`: the
/// touched ones, each entity that inherits from one through an inheriting
/// relation, transitively, and each linked to one either way through a
/// path rule's relation, transitively; `None` once it would pass the
/// policy's traversal budget.
fn affected(
    facts: &impl FactReader,
    policy: &RebacPolicy,
    touched: &[EntityId],
) -> Option<BTreeSet<EntityId>> {
    let mut pathing: Vec<_> = (policy.path_rules().iter())
        .flat_map(|rule| rule.hops().iter().map(|hop| hop.relation()))
        .collect();
    pathing.sort_unstable();
    pathing.dedup();
    let mut affected: BTreeSet<EntityId> = touched.iter().copied().collect();
    let (mut work, mut found) = (touched.to_vec(), Vec::new());
    while let Some(entity) = work.pop() {
        found.clear();
        for &relation in policy.inheriting() {
            facts.relating(entity, relation, &mut found);
        }
        for &relation in &pathing {
            facts.relating(entity, relation, &mut found);
            facts.related(entity, relation, &mut found);
        }
        for &next in &found {
            if affected.insert(next) {
                work.push(next);
            }
        }
        if affected.len() > policy.traversal_budget() {
            return None;
        }
    }
    Some(affected)
}

/// One subscription's changes, resets and silent posture adoption at one instant.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Polled {
    /// Changes it may observe; none once it missed any.
    pub changes: Vec<Arc<LiveChange>>,
    /// Disclosed heads retained only when stable child placements alone reset rows.
    pub placement_notices: Option<Vec<super::CommitNotice>>,
    /// What it missed: changes evicted before it read them, commits it
    /// could not be told about, or moves of its audience's posture (a
    /// grant window opening or lapsing with no commit included). Having
    /// missed any, it must resynchronize.
    pub lagged: u64,
    /// The posture it last adopted, with no lag after it: its fingerprint
    /// moved while the rights of every readable row stayed the same. A
    /// consumer keyed by the posture it read under may take this one as
    /// that posture rather than read afresh.
    pub readopted: Option<AuthorityPosture>,
}

// Only a membership removal is an assignment withdrawal. A grant
// revocation or a suspended directory principal remains a revocation.
fn lost_assignment(watch: &Watch, before: &DbRoot, after: &DbRoot) -> Result<bool, Error> {
    let groups = |root: &DbRoot| -> Result<Vec<EntityId>, Error> {
        let head = root.head(watch.branch)?;
        let facts = Facts::new(&root.home_rows, &head.snapshot.rows);
        let mut ids = Vec::new();
        facts.groups_of(watch.reader.principal(), &mut ids);
        facts.settle()?;
        Ok(ids)
    };
    let now = groups(after)?;
    Ok(groups(before)?.iter().any(|g| !now.contains(g)))
}

impl Subscription {
    /// A direct assignment was removed since admission, including a
    /// remove followed by re-add before the next socket turn.
    pub fn assignment_withdrawn(&self) -> Result<bool, Error> {
        self.with(|w| Ok(w.interest(self.interest)?.withdrawn))
    }

    /// The current posture if this interest has had continuous authority
    /// since it opened. A silent adoption keeps continuity. Polling never
    /// consumes this fence, and a grant boundary needs no commit to trip it.
    pub fn continuous_posture(&self) -> Result<Option<AuthorityPosture>, Error> {
        self.with(|watch| {
            let current = self.home.posture(self.branch, self.reader)?;
            let interrupted = watch.interest(self.interest)?.interrupted;
            Ok((!interrupted && current == watch.posture).then_some(current))
        })
    }

    /// The first instant after now at which the audience's posture on the
    /// branch moves with no commit at all; `None` when none lies ahead. A
    /// poll at or after it finds the subscription lagged.
    pub fn next_posture_boundary(&self) -> Result<Option<Timestamp>, Error> {
        self.home.next_posture_boundary(self.branch, self.reader)
    }
}
