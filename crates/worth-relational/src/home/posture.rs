//! Authority postures as the spine publishes them: a principal's posture
//! on a branch read from the root readers see now, and a watch told each
//! time a shown delta may have moved some posture, so a front door can push
//! a revocation instead of waiting for its next read.

use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

use worth_id::BranchId;
use worth_signal::{DeliveryCursor, Wakes};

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

impl crate::ReadView {
    /// The next time-only posture transition for this exact root and audience.
    pub fn access_boundary(&self) -> Result<Option<Timestamp>, Error> {
        next_boundary(&self.root, self.audience)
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

    /// Install a root and enqueue its ordered transitions under the same
    /// lock as subscription. Notify only after leaving the writer lane.
    pub(super) fn install(&self, next: Publication, wakes: &mut Vec<Wakes>) -> Result<(), Error> {
        // Cold class-grant reads are observer work. A failed read must
        // neither poison an appended write nor hold either reader lock.
        // A cursor may subscribe up to publication, so check demand there.
        let cleared: Vec<_> = next
            .transitions
            .iter()
            .filter(|step| step.reconcile)
            .filter_map(|step| {
                self.reconciled_between(&step.before, &step.after)
                    .ok()
                    .flatten()
            })
            .collect();
        let mut live = if next.transitions.is_empty() {
            None
        } else {
            Some(self.shared.live.lock().map_err(|_| Error::Poisoned)?)
        };
        if let Some(live) = live.as_mut() {
            for transition in &next.transitions {
                if transition.change.is_some() && transition.staged.forked_branch().is_none() {
                    let touched = Touched::of(&self.shared.schema, &transition.staged);
                    self.live_postures_moved(live, transition, &touched, wakes);
                }
                self.notify_live(live, transition, wakes);
            }
        }
        {
            let mut published = self.shared.published.write().map_err(|_| Error::Poisoned)?;
            for (branch, lsn) in next.rewinds {
                self.shared.lanes.note_rewind(branch, lsn)?;
            }
            *published = next.root;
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
            if self.shared.revisions.observed() {
                wakes.push(self.shared.revisions.publish(()));
            }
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
