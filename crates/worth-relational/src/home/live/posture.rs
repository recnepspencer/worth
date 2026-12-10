//! Live subscriptions under moving authority. A subscription remembers its
//! audience's posture; a delta that may move it (an authorization row, a
//! branch's protection, a relation epoch) re-decides it on the root that
//! delta made, and a poll re-decides it at the clock's instant, which
//! catches a grant window opening or lapsing with no commit. A move leaves
//! the subscription lagged and wakes it, so it resynchronizes under the new
//! authority instead of delivering rows decided under the old.

use std::sync::Arc;

use worth_value::Timestamp;

use super::{Subscription, Watch};
use crate::commit::DbRoot;
use crate::home::{Home, PostureChange};
use crate::view::{posture_of, AuthorityPosture};
use crate::Error;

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
}

impl Home {
    /// Re-decides, on `after`, the posture of every subscription `change`
    /// may have moved, and wakes each one whose posture did move.
    pub(in crate::home) fn live_postures_moved(&self, change: &PostureChange, after: &DbRoot) {
        let mut woken: Vec<Arc<dyn Fn() + Send + Sync>> = Vec::new();
        if let Ok(mut live) = self.shared.live.lock() {
            let at = self.now();
            let policy = self.shared.schema.policy();
            for watch in live.watches.values_mut().filter(|watch| {
                change.authority || change.branches.binary_search(&watch.branch).is_ok()
            }) {
                let posture = at.clone().ok().and_then(|at| {
                    let head = after.head(watch.branch).ok()?;
                    posture_of(after, policy, watch.reader.on(watch.branch, at), &head).ok()
                });
                if watch.repost(posture) {
                    woken.extend(watch.dirty.clone());
                }
            }
        }
        for wake in woken {
            wake();
        }
    }
}

impl Subscription {
    /// The first instant after now at which the audience's posture on the
    /// branch moves with no commit at all; `None` when none lies ahead. A
    /// poll at or after it finds the subscription lagged.
    pub fn next_posture_boundary(&self) -> Result<Option<Timestamp>, Error> {
        self.home.next_posture_boundary(self.branch, self.reader)
    }
}
