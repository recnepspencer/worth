//! Live subscriptions under moving authority. A subscription remembers its
//! audience's posture; a delta that may move it (an authorization row, a
//! branch's protection, a relation epoch) re-decides it on the root that
//! delta made, and a poll re-decides it at the clock's instant, which
//! catches a grant window opening or lapsing with no commit. A move leaves
//! the subscription lagged and wakes it, so it resynchronizes under the new
//! authority instead of delivering rows decided under the old.
//!
//! A commit that moves only its branch's relation epoch, through entities
//! the audience sees neither before nor after it, changes nothing the
//! audience observes: the subscription adopts the new posture silently, so
//! a hidden relation move wakes it no more than its absence would.

use std::sync::Arc;

use worth_authz::{Ability, Audience, Authorizer, Disclosure, RowRef};
use worth_id::{BranchId, EntityId};
use worth_value::Timestamp;

use super::{scope_of, Subscription, Watch};
use crate::commit::{moves_relation, DbRoot, Staged};
use crate::constraints::Facts;
use crate::home::{Home, PostureChange};
use crate::rows::NO_ITEM;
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
        let compared = schema.policy().deciding_aspects();
        let mut entities = Vec::new();
        for change in (staged.changes.iter()).filter(|change| moves_relation(&compared, change)) {
            entities.push(change.key.entity());
            if change.key.item() != NO_ITEM {
                entities.push(change.key.item());
            }
        }
        entities.sort_unstable();
        entities.dedup();
        Self {
            branch: staged.branch,
            entities,
        }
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
        self.readopted += 1;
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

    /// Whether `audience` may read any entity `touched` names, before or
    /// after the delta.
    fn sees_any(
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
                for &entity in &touched.entities {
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

impl Subscription {
    /// The first instant after now at which the audience's posture on the
    /// branch moves with no commit at all; `None` when none lies ahead. A
    /// poll at or after it finds the subscription lagged.
    pub fn next_posture_boundary(&self) -> Result<Option<Timestamp>, Error> {
        self.home.next_posture_boundary(self.branch, self.reader)
    }

    /// How many posture moves it adopted since the last call without a
    /// lag or a wake, each through entities its audience sees neither
    /// before nor after. Its posture's fingerprint still moved, so a
    /// consumer that evaluates at once on a posture move does so at its
    /// next poll.
    pub fn readopted(&self) -> Result<u64, Error> {
        self.with(|watch| Ok(std::mem::take(&mut watch.readopted)))
    }
}
