//! Authority postures as the spine publishes them: a principal's posture
//! on a branch read from the root readers see now, and a watch told each
//! time a shown delta may have moved some posture, so a front door can push
//! a revocation instead of waiting for its next read.

use std::num::NonZeroUsize;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use worth_id::BranchId;
use worth_signal::{Delivery, DeliveryWindow, SubscriberId, Wakes};

use super::live::Touched;
use super::shown::Publication;
use super::Home;
use crate::commit::{DbRoot, Staged, Step};
use crate::rows::{ClusterSpec, DisclosureInput};
use worth_value::Timestamp;

use crate::view::{next_boundary, relation_bound, AuthorityPosture, Reader};
use crate::Error;

/// What one shown delta may have moved.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PostureChange {
    /// The log position of the delta.
    pub lsn: u64,
    /// Whether it changed authorization rows or a branch's protection, so
    /// any principal's posture may have moved.
    pub authority: bool,
    /// New branch postures and branches whose relation epoch moved under
    /// a policy that discloses through relations, ascending.
    pub branches: Vec<BranchId>,
}

/// How many deliveries a posture watch retains unread.
const WATCH_CAPACITY: NonZeroUsize = NonZeroUsize::MIN.saturating_add(63);

struct WatchState {
    window: DeliveryWindow<PostureChange>,
    watching: usize,
}

/// The watchers of one home's postures.
pub(crate) struct Watchers(Mutex<WatchState>);

impl Default for Watchers {
    fn default() -> Self {
        Self(Mutex::new(WatchState {
            window: DeliveryWindow::new(WATCH_CAPACITY),
            watching: 0,
        }))
    }
}

impl Watchers {
    fn state(&self) -> MutexGuard<'_, WatchState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A watch delivered a [`PostureChange`] for each shown delta that may have
/// moved a posture. Dropping it stops the deliveries.
pub struct PostureWatch {
    home: Home,
    subscriber: SubscriberId,
}

impl PostureWatch {
    /// The changes delivered since the last poll, oldest first, and how
    /// many it missed by falling behind; a missed change may have moved
    /// any posture.
    pub fn poll(&self) -> Result<(Vec<Arc<PostureChange>>, u64), Error> {
        let mut state = self.home.shared.posture.state();
        Ok(match state.window.poll(self.subscriber)? {
            Delivery::Items(items) => (items, 0),
            Delivery::Lagged { missed } => (Vec::new(), missed),
        })
    }

    /// Calls `callback` when a delivery arrives after the watch caught up.
    pub fn on_dirty(&self, callback: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        let mut state = self.home.shared.posture.state();
        let displaced = state.window.wake(self.subscriber)?;
        state.window.on_dirty(self.subscriber, callback)?;
        drop(state);
        drop(displaced);
        Ok(())
    }
}

impl Drop for PostureWatch {
    fn drop(&mut self) {
        let mut state = self.home.shared.posture.state();
        let retired = state.window.wake(self.subscriber);
        if state.window.unsubscribe(self.subscriber).is_ok() {
            state.watching = state.watching.saturating_sub(1);
        }
        drop(state);
        drop(retired);
    }
}

impl Home {
    /// `reader`'s authority posture on `branch`, from the root readers see
    /// now and the home's clock: equal to the posture of a view taken from
    /// that same root at that same instant for the same purpose.
    pub fn posture(
        &self,
        branch: BranchId,
        reader: impl Into<Reader>,
    ) -> Result<AuthorityPosture, Error> {
        let root = self.root()?;
        let head = root.head(branch)?;
        let audience = reader.into().on(branch, self.now()?);
        self.shared
            .access
            .posture(&root, self.shared.schema.policy(), audience, &head)
    }

    /// The first instant after now at which `reader`'s posture on `branch`
    /// moves with no commit at all, a grant window deciding it opening or
    /// lapsing; `None` when none lies ahead. A front door holding a live
    /// handle wakes then to learn its posture afresh.
    pub fn next_posture_boundary(
        &self,
        branch: BranchId,
        reader: impl Into<Reader>,
    ) -> Result<Option<Timestamp>, Error> {
        let root = self.root()?;
        root.head(branch)?;
        next_boundary(&root, reader.into().on(branch, self.now()?))
    }

    /// Watches every posture of this home: each shown delta that may have
    /// moved one is delivered. A grant window opening or lapsing moves
    /// postures with no delta at all; a reader compares postures for that.
    pub fn watch_posture(&self) -> PostureWatch {
        let mut state = self.shared.posture.state();
        let subscriber = state.window.subscribe();
        state.watching += 1;
        PostureWatch {
            home: self.clone(),
            subscriber,
        }
    }

    /// What to reconcile when this delta becomes visible.
    pub(super) fn posture_change(
        &self,
        lsn: u64,
        staged: &Staged,
        (before, after): (&DbRoot, &DbRoot),
    ) -> Option<PostureChange> {
        // A fork installs a new posture. Notify the Home's posture stream
        // after lane release without invalidating existing branch readers.
        if let Some(branch) = staged.forked_branch() {
            return Some(PostureChange {
                lsn,
                authority: false,
                branches: vec![branch],
            });
        }
        let change = PostureChange {
            lsn,
            authority: moves_authority(staged, before),
            branches: match relation_bound(self.shared.schema.policy()) {
                true => moved_epochs(staged, before, after),
                false => Vec::new(),
            },
        };
        (change.authority || !change.branches.is_empty()).then_some(change)
    }

    /// Watch creation, polling and delivery all read the published root
    /// under the live lock. Install an authority-changing root and its
    /// decisions in that same critical section. No callback runs here.
    pub(super) fn install(&self, next: Publication, wakes: &mut PostureWakes) -> Result<(), Error> {
        let mut live = if next.transitions.is_empty() {
            None
        } else {
            Some(self.shared.live.lock().map_err(|_| Error::Poisoned)?)
        };
        if let Some(live) = live.as_mut() {
            for transition in &next.transitions {
                if transition.change.is_some() && transition.staged.forked_branch().is_none() {
                    let touched = Touched::of(&self.shared.schema, &transition.staged);
                    self.live_postures_moved(live, transition, &touched, &mut wakes.0);
                }
                self.notify_live(live, transition, &mut wakes.0);
            }
        }
        {
            let mut published = self.shared.published.write().map_err(|_| Error::Poisoned)?;
            for (branch, lsn) in next.rewinds {
                self.shared.lanes.note_rewind(branch, lsn)?;
            }
            *published = next.root;
        }
        drop(live);
        if !next.transitions.is_empty() {
            let mut state = self.shared.posture.state();
            if state.watching != 0 {
                for transition in next.transitions {
                    if let Some(change) = transition.change {
                        wakes.0.push(state.window.publish(change));
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct PostureWakes(pub(super) Vec<Wakes>);

impl PostureWakes {
    pub(super) fn notify(self) {
        // Each delivery already consumed its one-shot arm. Visit every
        // live callback and window before propagating the first panic.
        let mut result = Ok(());
        for wakes in self.0 {
            result = result.and(catch_unwind(AssertUnwindSafe(|| wakes.notify())));
        }
        if let Err(failure) = result {
            resume_unwind(failure);
        }
    }
}

/// Whether `staged` writes an authorization home row, drops a branch's
/// plane, or changes a branch's sharing.
fn moves_authority(staged: &Staged, before: &DbRoot) -> bool {
    let decides =
        |key| ClusterSpec::of(key).is_ok_and(|spec| spec.disclosure == DisclosureInput::Decides);
    staged.steps.iter().any(|step| match step {
        Step::Home { writes, .. } => writes.iter().any(|write| decides(&write.key)),
        Step::DropPlane(_) => true,
        Step::Ref(branch, Some(reference)) => before
            .branches
            .get(branch)
            .is_some_and(|found| found.sharing != reference.sharing),
        Step::Ref(_, None)
        | Step::Graph(_)
        | Step::Derived(..)
        | Step::Fork(..)
        | Step::Incarnation(_) => false,
    })
}

/// The branches `staged` moved whose head's relation epoch differs.
fn moved_epochs(staged: &Staged, before: &DbRoot, after: &DbRoot) -> Vec<BranchId> {
    let epoch = |root: &DbRoot, branch| root.head(branch).ok().map(|head| head.relation_epoch);
    let mut moved: Vec<BranchId> = (staged.footprint.iter().copied())
        .filter(|branch| epoch(before, *branch) != epoch(after, *branch))
        .collect();
    moved.sort_unstable();
    moved.dedup();
    moved
}
