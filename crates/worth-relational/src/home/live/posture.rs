//! Live subscriptions under moving authority. A subscription remembers its
//! audience's posture; a delta that may move it (an authorization row, a
//! branch's protection, a relation epoch) re-decides it on the root that
//! delta made, and a poll re-decides it at the clock's instant, which
//! catches a grant window opening or lapsing with no commit. A move leaves
//! the subscription lagged and wakes it, so it resynchronizes under the new
//! authority instead of delivering rows decided under the old.
//!
//! A commit that moves only its branch's relation epoch changes nothing the
//! audience observes when it sees no entity whose rights the move may
//! decide, before or after it: neither a touched entity nor any entity
//! that inherits from one or reaches one through a path rule's relation.
//! The subscription then adopts the new posture silently, so a hidden
//! relation move wakes it no more than its absence would. A closure past
//! the policy's traversal budget counts as seen.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_authz::{Ability, Audience, Authorizer, Disclosure, FactReader, RebacPolicy, RowRef};
use worth_id::{BranchId, EntityId};
use worth_value::Timestamp;

use super::{scope_of, BranchRoutes, Live, LiveChange, Subscription, Watch};
use crate::commit::{moves_relation, DbRoot, Staged, Step};
use crate::constraints::Facts;
use crate::home::shown::Transition;
use crate::home::Home;
use crate::rows::{ClusterSpec, DisclosureInput, RowChange, SystemCluster, NO_ITEM};
use crate::schema::Schema;
use crate::view::{posture_of, AuthorityPosture};
use crate::Error;

/// What a delta moved that authorization reads from its branch: the branch
/// it committed to and the entities whose placements, relation edges (both
/// ends) or path-compared fields it changed, ascending.
pub(in crate::home) struct Touched {
    branch: Option<BranchId>,
    entities: Vec<EntityId>,
}

impl Touched {
    pub(in crate::home) fn of(schema: &Schema, staged: &Staged) -> Self {
        Self::from_changes(schema, staged.branch, &staged.changes)
    }

    pub(super) fn from_changes(
        schema: &Schema,
        branch: Option<BranchId>,
        changes: &[RowChange],
    ) -> Self {
        let compared = schema.policy().deciding_aspects();
        let mut entities = Vec::new();
        for change in (changes.iter()).filter(|change| moves_relation(&compared, change)) {
            entities.push(change.key.entity());
            if change.key.item() != NO_ITEM {
                entities.push(change.key.item());
            }
        }
        entities.sort_unstable();
        entities.dedup();
        Self { branch, entities }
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
            for (_, listener) in self.interests_mut() {
                listener.interrupted = true;
                listener.lagged += 1;
            }
        }
        moved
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

impl Live {
    /// Only principal status and grant writes narrow. A group grant also
    /// reaches every transitive member. Membership edits, branch planes,
    /// mixed relation moves and unknown inputs use the full scan.
    fn affected_watches(&self, transition: &Transition) -> Option<BTreeSet<u64>> {
        let (before, after) = (&transition.before, &transition.after);
        if !transition.change.authority || !transition.change.branches.is_empty() {
            return None;
        }
        let old = before.authority.of(&before.home_rows).ok()?;
        let new = after.authority.of(&after.home_rows).ok()?;
        // A clock boundary may move a wholly unrelated watch. A delegated
        // grant can reach its parent's holder outside the membership graph.
        if [old, new]
            .iter()
            .any(|lanes| lanes.has_windows() || lanes.has_delegations())
        {
            return None;
        }
        let mut subjects = BTreeSet::new();
        for step in &transition.staged.steps {
            match step {
                Step::Home { writes, .. } => {
                    for write in writes {
                        let key = &write.key;
                        if ClusterSpec::of(key).ok()?.disclosure != DisclosureInput::Decides {
                            continue;
                        }
                        if key.cluster() != SystemCluster::Principals.id()
                            && key.cluster() != SystemCluster::HomeGrants.id()
                        {
                            return None;
                        }
                        // Include the former holder on revocation or reassignment.
                        subjects.extend(old.subject(key));
                        subjects.extend(new.subject(key));
                    }
                }
                Step::Ref(branch, Some(reference)) => {
                    if before.branches.get(branch)?.sharing != reference.sharing {
                        return None;
                    }
                }
                Step::Graph(_) | Step::Derived(..) => {}
                Step::Ref(_, None)
                | Step::DropPlane(_)
                | Step::NextBranch(_)
                | Step::Incarnation(_) => return None,
            }
        }
        let membership = before.membership.of(&before.home_rows).ok()?;
        let mut ids = BTreeSet::new();
        for subject in subjects {
            for principal in std::iter::once(subject).chain(membership.reaching(subject)) {
                if let Some(watches) = self.by_principal.get(&principal) {
                    ids.extend(watches);
                }
            }
        }
        Some(ids)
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
    /// only its branch's relation epoch moved and through nothing it sees.
    pub(in crate::home) fn live_postures_moved(
        &self,
        live: &mut Live,
        transition: &Transition,
        touched: &Touched,
        woken: &mut Vec<Arc<dyn Fn() + Send + Sync>>,
    ) {
        if live.watches.is_empty() {
            return;
        }
        let change = &transition.change;
        let (before, after) = (&*transition.before, &*transition.after);
        let at = self.now().ok();
        let affected = at.and_then(|_| live.affected_watches(transition));
        let policy = self.shared.schema.policy();
        let mut recheck = |id, watch: &mut Watch| {
            live.posture_checks = live.posture_checks.saturating_add(1);
            let audience = at.map(|at| watch.reader.on(watch.branch, at));
            let posture = |root: &DbRoot| {
                let head = root.head(watch.branch).ok()?;
                posture_of(root, policy, audience?, &head).ok()
            };
            let now = posture(after);
            let unseen = !change.authority
                && touched.branch == Some(watch.branch)
                && posture(before) == Some(watch.posture)
                && audience.is_some_and(|audience| {
                    matches!(self.sees_any(audience, (before, after), touched), Ok(false))
                });
            let routes = live.ranges.entry(watch.branch).or_default();
            match (unseen, now) {
                (true, Some(now)) => watch.adopt(id, routes, now),
                (true, None) | (false, _) => {
                    if watch.repost(id, routes, now) {
                        if change.authority
                            && lost_assignment(watch, before, after).unwrap_or(false)
                        {
                            for (_, interest) in watch.interests_mut() {
                                interest.withdrawn = true;
                            }
                        }
                        woken.extend(watch.interests().filter_map(|(_, i)| i.dirty.clone()));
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

    /// Whether `audience` may read, before or after the delta, any entity
    /// whose rights `touched` may decide; `true` past the traversal budget.
    pub(super) fn sees_any(
        &self,
        audience: Audience,
        roots: (&DbRoot, &DbRoot),
        touched: &Touched,
    ) -> Result<bool, Error> {
        let policy = self.shared.schema.policy();
        for root in [roots.0, roots.1] {
            let head = match root.head(audience.branch()) {
                Ok(head) => head,
                Err(Error::UnknownBranch(_)) => continue,
                Err(refused) => return Err(refused),
            };
            let facts = Facts::new(&root.home_rows, &head.snapshot.rows);
            let seen = (|| -> Result<bool, Error> {
                let access = Authorizer::new(&facts, policy).access(audience)?;
                let disclosure = Disclosure::at_head(access);
                let Some(affected) = affected(&facts, policy, &touched.entities) else {
                    return Ok(true);
                };
                for entity in affected {
                    let Some(scope) = scope_of(&head.snapshot.rows, entity)? else {
                        continue;
                    };
                    let rights = disclosure.rights(RowRef::new(entity, scope))?;
                    if rights.contains(Ability::Read) {
                        return Ok(true);
                    }
                }
                Ok(false)
            })();
            facts.settle()?;
            if seen? {
                return Ok(true);
            }
        }
        Ok(false)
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

/// What a subscription's poll drained, at one instant: the observable
/// changes since the last poll, how many it missed, and the posture it
/// adopted silently.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Polled {
    /// Changes it may observe; none once it missed any.
    pub changes: Vec<Arc<LiveChange>>,
    /// What it missed: changes evicted before it read them, commits it
    /// could not be told about, or moves of its audience's posture (a
    /// grant window opening or lapsing with no commit included). Having
    /// missed any, it must resynchronize.
    pub lagged: u64,
    /// The posture it last adopted, with no lag after it, through
    /// entities its audience sees neither before nor after the move: its
    /// fingerprint moved, yet nothing the audience observes did. A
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
