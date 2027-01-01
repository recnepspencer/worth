//! Authority postures as the spine publishes them: a principal's posture
//! on a branch read from the root readers see now, and a watch told each
//! time a shown delta may have moved some posture, so a front door can push
//! a revocation instead of waiting for its next read.

use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

use std::sync::Arc;

use worth_id::BranchId;
use worth_signal::{DeliveryCursor, Wakes};

use super::live::Touched;
use super::shown::Publication;
use super::{Home, PostureChange};
use worth_relational::{ClusterSpec, DisclosureInput};
use worth_relational::{DbRoot, Staged, Step};
use worth_value::Timestamp;

use crate::Error;
use worth_relational::{next_boundary, relation_bound, AuthorityPosture, Reader};

impl Home {
    /// `reader`'s authority posture on `branch`, from the root readers see
    /// now and the home's clock: equal to the posture of a view taken from
    /// that same root at that same instant for the same purpose.
    pub fn posture(
        &self,
        branch: BranchId,
        reader: impl Into<Reader>,
    ) -> Result<AuthorityPosture, Error> {
        let audience = reader.into().on(branch, self.now()?);
        let root = self.shared.published.read().map_err(|_| Error::Poisoned)?;
        let head = root.head(branch)?;
        self.check_health()?;
        Ok(self
            .shared
            .access
            .posture_window(&root, self.shared.schema.policy(), audience, &head)?
            .0)
    }

    /// [`Home::posture`] of `reader` on `root` at `at`. Comparable only with
    /// a posture read for the same purpose, which its digest covers.
    pub(crate) fn posture_on_root(
        &self,
        root: &Arc<DbRoot>,
        branch: BranchId,
        reader: Reader,
        at: Timestamp,
    ) -> Result<AuthorityPosture, Error> {
        let audience = reader.on(branch, at);
        let head = root.head(branch)?;
        Ok(self
            .shared
            .access
            .posture_window(root, self.shared.schema.policy(), audience, &head)?
            .0)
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
    pub fn watch_posture(&self) -> DeliveryCursor<PostureChange> {
        let _published = self
            .shared
            .published
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.shared.posture.cursor()
    }

    /// What to reconcile when this delta becomes visible.
    pub(super) fn posture_change(
        &self,
        lsn: u64,
        staged: &Staged,
        (before, after): (&DbRoot, &DbRoot),
    ) -> Option<PostureChange> {
        // A branch opened by the delta installs a new posture. Notify the
        // Home's posture stream after lane release without invalidating
        // existing branch readers: the home rows it writes are that
        // branch's own, whether a fork or an undo's keeper. Its id is the
        // newest, so the branches stay ascending.
        let opened = staged.opened();
        let mut branches = match relation_bound(self.shared.schema.policy()) {
            true => moved_epochs(staged, before, after),
            false => Vec::new(),
        };
        branches.extend(opened);
        let change = PostureChange {
            lsn,
            authority: moves_authority(staged, before),
            branches,
        };
        (change.authority || !change.branches.is_empty()).then_some(change)
    }

    /// Install a root and enqueue its ordered transitions under the same
    /// lock as subscription. Notify only after leaving the writer lane.
    pub(super) fn install(
        &self,
        next: Publication,
        events: impl Iterator<Item = crate::TransactionEvent>,
        wakes: &mut Vec<Wakes>,
    ) -> Result<(), Error> {
        // Cold class-grant reads are observer work. A failed read must
        // neither poison an appended write nor hold either reader lock.
        let cleared: Vec<_> = next
            .transitions
            .iter()
            .filter(|step| step.reconcile && self.shared.reconciliation.observed())
            .filter_map(|step| {
                self.reconciled_between(&step.before, &step.after)
                    .ok()
                    .flatten()
            })
            .collect();
        // A posture change rekeys the index and must precede subsequent routing.
        let mut stable = true;
        let mut routed = Vec::with_capacity(next.transitions.len());
        for transition in &next.transitions {
            let touched = Touched::of(&self.shared.schema, transition);
            stable &= transition.change.is_none();
            let notices = if stable {
                self.prepare_live(transition, &touched)?
            } else {
                None
            };
            routed.push((transition, touched, notices));
        }
        let mut live = if next.transitions.is_empty() {
            None
        } else {
            Some(self.shared.live.lock().map_err(|_| Error::Poisoned)?)
        };
        if let Some(live) = live.as_mut() {
            for (transition, touched, notices) in routed {
                // Nobody watches a branch this very delta opens.
                let opened = transition.staged.opened();
                let watched = |change: &PostureChange| {
                    change.authority
                        || change
                            .branches
                            .iter()
                            .any(|id| !opened.clone().any(|b| b == *id))
                };
                // Track this publication alone. A previous interrupt may
                // still be pending when another commit needs its own reset.
                let mut interrupted = std::collections::BTreeMap::new();
                if transition.change.as_ref().is_some_and(watched) {
                    self.live_postures_moved(live, transition, &touched, &mut interrupted, wakes);
                }
                self.shared
                    .readings
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .publish(
                        &transition.staged,
                        (&transition.before, &transition.after),
                        &self.shared.schema,
                        touched.rows.as_deref(),
                    );
                self.notify_live(live, transition, &touched, &interrupted, wakes, notices);
            }
        }
        {
            let mut published = self.shared.published.write().map_err(|_| Error::Poisoned)?;
            *published = next.root;
            for event in events {
                if self.shared.transactions.observed() {
                    wakes.push(self.shared.transactions.publish(event));
                }
            }
            if !cleared.is_empty() && self.shared.reconciliation.observed() {
                for edge in cleared {
                    wakes.push(self.shared.reconciliation.publish(edge));
                }
            }
            for transition in next.transitions {
                if let Some(change) = transition.change
                    && self.shared.posture.observed()
                {
                    wakes.push(self.shared.posture.publish(change));
                }
            }
            wakes.extend(self.publish_lanes(next.lanes));
        }
        Ok(())
    }
}

pub(super) fn notify_all(deliveries: Vec<Wakes>) {
    // Each delivery already consumed its one-shot arm. Visit every
    // live callback and window before propagating the first panic.
    let mut result = Ok(());
    for wakes in deliveries {
        result = result.and(catch_unwind(AssertUnwindSafe(|| wakes.notify())));
    }
    if let Err(failure) = result {
        resume_unwind(failure);
    }
}

/// Whether `staged` writes an authorization home row, drops a branch's
/// plane, or changes a branch's sharing.
fn moves_authority(staged: &Staged, before: &DbRoot) -> bool {
    let decides =
        |key| ClusterSpec::of(key).is_ok_and(|spec| spec.disclosure == DisclosureInput::Decides);
    staged.steps.iter().any(|step| match step {
        Step::Home { writes, .. } => writes
            .iter()
            .any(|write| decides(&write.key) && !staged.installs_plane(write.key)),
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
