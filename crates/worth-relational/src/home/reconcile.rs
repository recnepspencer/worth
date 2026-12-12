//! Invariant rollout across a home's branches. A home runs one program,
//! whose row rules have one [`InvariantSetDigest`]; each commit carries the
//! set its rows were checked against, and each branch the set its head
//! carries. A branch carrying another set is pending: its untouched rows
//! were last checked against an older program. [`Home::reconcile_branch`]
//! checks every rule over a branch's head and stamps the program's set on
//! it as one commit, under the branch's own lane, so branches reconcile in
//! parallel; an undo back past that commit makes the branch pending again.

use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use worth_id::BranchId;
use worth_signal::{Delivery, DeliveryWindow, SubscriberId};

use super::receipt::Receipt;
use super::Home;
use crate::commit::DbRoot;
use crate::constraints::{check_class_grants, class_grant};
use crate::git::{BranchRef, CommitKind};
use crate::lifecycle::{admit, ReconcileBranchOp};
use crate::rows::Draft;
use crate::schema::InvariantSetDigest;
use crate::Error;

/// Where a home's branches stand against its program's rule set.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReconciliationStatus {
    /// The program's rule set.
    pub target: InvariantSetDigest,
    /// Branches whose rows are known to keep it, ascending.
    pub reconciled: Vec<BranchId>,
    /// Branches still to reconcile, ascending: every branch, while a grant
    /// or deny of the home names a row disclosed with an owner.
    pub pending: Vec<BranchId>,
    /// Whether `pending` is empty.
    pub all_reconciled: bool,
}

fn status_of(root: &DbRoot, target: InvariantSetDigest, home_keeps: bool) -> ReconciliationStatus {
    let (reconciled, pending) =
        (root.branches.values()).partition::<Vec<&BranchRef>, _>(|reference| {
            home_keeps && reference.reconciled.covers(target)
        });
    ReconciliationStatus {
        target,
        all_reconciled: pending.is_empty(),
        reconciled: reconciled.iter().map(|reference| reference.id).collect(),
        pending: pending.iter().map(|reference| reference.id).collect(),
    }
}

/// How many deliveries a reconciliation watch retains unread.
const WATCH_CAPACITY: NonZeroUsize = NonZeroUsize::MIN.saturating_add(15);

struct WatchState {
    window: DeliveryWindow<ReconciliationStatus>,
    watching: usize,
    /// Whether every branch was reconciled when last looked at.
    all: bool,
}

/// The watchers of one home's reconciliation.
pub(crate) struct Watchers(Mutex<WatchState>);

impl Default for Watchers {
    fn default() -> Self {
        Self(Mutex::new(WatchState {
            window: DeliveryWindow::new(WATCH_CAPACITY),
            watching: 0,
            all: false,
        }))
    }
}

impl Watchers {
    fn state(&self) -> MutexGuard<'_, WatchState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A watch that is delivered the fleet's status each time its last pending
/// branch is reconciled (or deleted). Dropping it stops the deliveries.
pub struct ReconciliationWatch {
    home: Home,
    subscriber: SubscriberId,
}

impl ReconciliationWatch {
    /// The statuses delivered since the last poll, oldest first, and how
    /// many it missed by falling behind.
    pub fn poll(&self) -> Result<(Vec<Arc<ReconciliationStatus>>, u64), Error> {
        let mut state = self.home.shared.reconciliation.state();
        Ok(match state.window.poll(self.subscriber)? {
            Delivery::Items(items) => (items, 0),
            Delivery::Lagged { missed } => (Vec::new(), missed),
        })
    }

    /// Calls `callback` when a delivery arrives after the watch caught up.
    pub fn on_dirty(&self, callback: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        let mut state = self.home.shared.reconciliation.state();
        let displaced = state.window.wake(self.subscriber)?;
        state.window.on_dirty(self.subscriber, callback)?;
        drop(state);
        drop(displaced);
        Ok(())
    }
}

impl Drop for ReconciliationWatch {
    fn drop(&mut self) {
        let mut state = self.home.shared.reconciliation.state();
        let retired = state.window.wake(self.subscriber);
        if state.window.unsubscribe(self.subscriber).is_ok() {
            state.watching = state.watching.saturating_sub(1);
        }
        drop(state);
        drop(retired);
    }
}

impl Home {
    /// Where this home's branches stand against its program's rule set, as
    /// readers see them now.
    pub fn reconciliation_status(&self) -> Result<ReconciliationStatus, Error> {
        let (root, schema) = (self.root()?, &self.shared.schema);
        let home_keeps = class_grant(schema, &mut Draft::new(root.home_rows.clone()))?.is_none();
        Ok(status_of(&root, schema.invariant_digest(), home_keeps))
    }

    /// Watches the fleet: a status is delivered each time the set of
    /// pending branches empties.
    ///
    /// While anyone watches, only [`Home::reconciliation_moved`] tracks
    /// whether every branch is reconciled: a joining watcher never resets
    /// it, so it cannot swallow a delivery owed to one already watching.
    pub fn watch_reconciliation(&self) -> Result<ReconciliationWatch, Error> {
        let mut state = self.shared.reconciliation.state();
        if state.watching == 0 {
            state.all = self.reconciliation_status()?.all_reconciled;
        }
        let subscriber = state.window.subscribe();
        state.watching += 1;
        Ok(ReconciliationWatch {
            home: self.clone(),
            subscriber,
        })
    }

    /// After a shown delta moved a branch's stamp or the set of branches:
    /// delivers the status to watchers if the pending set just emptied.
    pub(super) fn reconciliation_moved(&self, wakes: &mut super::posture::PostureWakes) {
        let mut state = self.shared.reconciliation.state();
        if state.watching == 0 {
            return;
        }
        let Ok(now) = self.reconciliation_status() else {
            return;
        };
        let emptied = now.all_reconciled && !state.all;
        state.all = now.all_reconciled;
        if emptied {
            wakes.0.push(state.window.publish(now));
        }
    }

    /// Checks every row rule of the program over `branch`'s head and, when
    /// all hold, stamps the program's rule set on the branch as one
    /// reconcile commit. Refused with the first broken rule, or while a
    /// grant or deny of the home names a row disclosed with an owner,
    /// leaving the branch pending. A branch already reconciled publishes
    /// nothing. The
    /// check runs on no lane, and publishes under the branch's own, so
    /// other branches reconcile meanwhile; a write to the branch landing
    /// first changes rows the check read, and refuses it.
    pub fn reconcile_branch(&self, branch: BranchId) -> Result<Receipt, Error> {
        let pass = admit::<ReconcileBranchOp>(&self.shared.admission)?;
        let mut tx = self.begin_tx(&pass, branch, None)?;
        let schema = tx.schema.clone();
        if (tx.reference.reconciled).covers(schema.invariant_digest()) {
            check_class_grants(&schema, &mut tx.home)?;
        } else {
            tx.reconcile(tx.reference.reconciled)?;
            tx.kind = CommitKind::Reconcile;
        }
        self.commit_checked(&pass, tx, super::session::FenceCheck::Ordinary)
            .into_result()
    }
}
