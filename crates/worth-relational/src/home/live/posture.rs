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
use worth_signal::Delivery;
use worth_value::Timestamp;

use super::{scope_of, LiveChange, Subscription, Watch};
use crate::commit::{moves_relation, DbRoot, Staged};
use crate::constraints::Facts;
use crate::home::{Home, PostureChange};
use crate::rows::{RowChange, NO_ITEM};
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
    pub(super) fn repost(&mut self, posture: Option<AuthorityPosture>) -> bool {
        let moved = posture != Some(self.posture);
        if let Some(posture) = posture {
            self.posture = posture;
        }
        if moved {
            self.lagged += 1;
        }
        moved
    }

    /// Takes `posture` as the audience's now without counting a lag: it
    /// differs from the held one only by what the audience cannot observe.
    fn adopt(&mut self, posture: AuthorityPosture) {
        self.posture = posture;
        self.readopted = Some(posture);
    }
}

impl Home {
    /// Re-decides, on `after`, the posture of every subscription `change`
    /// may have moved, and wakes each one whose posture did move, unless
    /// only its branch's relation epoch moved and through nothing it sees.
    pub(in crate::home) fn live_postures_moved(
        &self,
        change: &PostureChange,
        (before, after): (&DbRoot, &DbRoot),
        touched: &Touched,
    ) {
        let mut woken: Vec<Arc<dyn Fn() + Send + Sync>> = Vec::new();
        if let Ok(mut live) = self.shared.live.lock() {
            let at = self.now().ok();
            let policy = self.shared.schema.policy();
            for watch in live.watches.values_mut().filter(|watch| {
                change.authority || change.branches.binary_search(&watch.branch).is_ok()
            }) {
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
                match (unseen, now) {
                    (true, Some(now)) => watch.adopt(now),
                    (true, None) | (false, _) => {
                        if watch.repost(now) {
                            woken.extend(watch.dirty.clone());
                        }
                    }
                }
            }
        }
        for wake in woken {
            wake();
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

impl Subscription {
    /// The first instant after now at which the audience's posture on the
    /// branch moves with no commit at all; `None` when none lies ahead. A
    /// poll at or after it finds the subscription lagged.
    pub fn next_posture_boundary(&self) -> Result<Option<Timestamp>, Error> {
        self.home.next_posture_boundary(self.branch, self.reader)
    }

    /// What moved since the last poll, drained under the one lock every
    /// delivery, lag and adoption takes, so an adoption is never told
    /// apart from a lag that came after it.
    pub fn poll(&self) -> Result<Polled, Error> {
        let posture = self.home.posture(self.branch, self.reader);
        self.with(|watch| {
            watch.repost(posture.ok());
            let lagged = std::mem::take(&mut watch.lagged);
            let readopted = std::mem::take(&mut watch.readopted);
            Ok(match watch.window.poll(watch.subscriber)? {
                Delivery::Items(changes) if lagged == 0 => Polled {
                    changes,
                    lagged,
                    readopted,
                },
                Delivery::Items(_) => Polled {
                    lagged,
                    ..Polled::default()
                },
                Delivery::Lagged { missed } => {
                    // The window resumes at its oldest retained item. Live
                    // resynchronizes at the head, so drain the retained tail
                    // and rearm now, while no publisher can interleave.
                    watch.window.poll(watch.subscriber)?;
                    Polled {
                        lagged: missed + lagged,
                        ..Polled::default()
                    }
                }
            })
        })
    }
}
