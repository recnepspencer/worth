//! Invariant rollout across a home's branches. A home runs one program,
//! whose row rules have one [`InvariantSetDigest`]; each commit carries the
//! set its rows were checked against, and each branch the set its head
//! carries. A branch carrying another set is pending: its untouched rows
//! were last checked against an older program. [`Home::reconcile_branch`]
//! checks every rule over a branch's head and stamps the program's set on
//! it as one commit, under the branch's own lane, so branches reconcile in
//! parallel; an undo back past that commit makes the branch pending again.
//! A bookmark's pin takes no write, the stamp included, so no rollout waits
//! on it: a branch forked from it starts pending and reconciles itself.

use worth_id::BranchId;
use worth_signal::DeliveryCursor;

use super::publish::Receipt;
use super::Home;
use crate::Error;
use worth_relational::class_grant;
use worth_relational::DbRoot;
use worth_relational::Draft;
use worth_relational::InvariantSetDigest;
use worth_relational::{admit, ReconcileBranchOp};
use worth_relational::{reconcile_by_law, review_by_law, FloorCheck, Schema, Transition};
use worth_relational::{BranchRef, CommitKind};

/// Runs the whole-branch check a fast-forward to `from` on `root` owes
/// rows carrying the rule-set stamp `carried`, over the selected commit's
/// own rows and the root's, and answers whether it ran.
pub(super) fn fast_forward_reconciled(
    schema: &Schema,
    root: &DbRoot,
    from: worth_id::CommitId,
    carried: InvariantSetDigest,
    limit: Option<(worth_exec::ExecutionBudget, worth_exec::CancellationToken)>,
) -> Result<bool, Error> {
    let selected = root.commit(from)?;
    let drafts = (
        &mut Draft::new(selected.snapshot.rows.clone()),
        &mut Draft::new(root.home_rows.clone()),
    );
    let floors = FloorCheck::Selected(&selected.snapshot.indexes);
    reconcile_by_law(
        (Transition::FastForward, carried),
        schema,
        drafts,
        floors,
        root.worker_policy(),
        limit,
    )
}

/// The same check for the trusted preview of a fast-forward, judging no
/// less. Its rules charge the preview's `work` and stop with it.
pub(super) fn fast_forward_reviewed(
    schema: &Schema,
    root: &DbRoot,
    from: worth_id::CommitId,
    carried: InvariantSetDigest,
    work: &worth_exec::Work,
) -> Result<(), Error> {
    let selected = root.commit(from)?;
    let drafts = (
        &mut Draft::new(selected.snapshot.rows.clone()),
        &mut Draft::new(root.home_rows.clone()),
    );
    let floors = FloorCheck::Selected(&selected.snapshot.indexes);
    let movement = (Transition::FastForward, carried);
    review_by_law(movement, schema, drafts, floors, work).map(drop)
}

/// Where a home's branches stand against its program's rule set.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReconciliationStatus {
    /// The program's rule set.
    pub target: InvariantSetDigest,
    /// Branches whose rows are known to keep it, ascending.
    pub reconciled: Vec<BranchId>,
    /// Branches still to reconcile, ascending: every one but the pins,
    /// while a grant or deny of the home names a row disclosed with an
    /// owner.
    pub pending: Vec<BranchId>,
    /// Whether `pending` is empty.
    pub all_reconciled: bool,
}

/// The branches a rollout reaches: every one that can take a write.
fn fleet(root: &DbRoot) -> impl Iterator<Item = &BranchRef> {
    (root.branches.values()).filter(|reference| !reference.pinned)
}

fn status_of(root: &DbRoot, target: InvariantSetDigest, home_keeps: bool) -> ReconciliationStatus {
    let (reconciled, pending) = fleet(root).partition::<Vec<&BranchRef>, _>(|reference| {
        home_keeps && reference.reconciled.covers(target)
    });
    ReconciliationStatus {
        target,
        all_reconciled: pending.is_empty(),
        reconciled: reconciled.iter().map(|reference| reference.id).collect(),
        pending: pending.iter().map(|reference| reference.id).collect(),
    }
}

/// A transition to an empty pending set, including the exact fleet that
/// crossed the boundary, even if another branch is pending by delivery.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Reconciled {
    pub target: InvariantSetDigest,
    pub branches: Vec<BranchId>,
}

impl Home {
    /// Where this home's branches stand against its program's row rules.
    pub fn reconciliation_status(&self) -> Result<ReconciliationStatus, Error> {
        let root = self.root()?;
        Ok(status_of(
            &root,
            self.shared.schema.invariant_digest(),
            self.home_keeps(&root)?,
        ))
    }

    fn home_keeps(&self, root: &DbRoot) -> Result<bool, Error> {
        Ok(class_grant(&self.shared.schema, &mut Draft::new(root.home_rows.clone()))?.is_none())
    }

    /// Observe each transition from some pending branches to none.
    pub fn watch_reconciliation(&self) -> Result<DeliveryCursor<Reconciled>, Error> {
        // Join before the writer checks demand or after it installs the root.
        let _writer = self.writer()?;
        Ok(self.shared.reconciliation.cursor())
    }

    pub(super) fn reconciled_between(
        &self,
        before: &DbRoot,
        after: &DbRoot,
    ) -> Result<Option<Reconciled>, Error> {
        let target = self.shared.schema.invariant_digest();
        let all = |root: &DbRoot| fleet(root).all(|r| r.reconciled.covers(target));
        if all(after) && self.home_keeps(after)? && !(all(before) && self.home_keeps(before)?) {
            return Ok(Some(Reconciled {
                target,
                branches: fleet(after).map(|reference| reference.id).collect(),
            }));
        }
        Ok(None)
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
        let schema = tx.schema().clone();
        if (tx.opening_ref().reconciled).covers(schema.invariant_digest()) {
            tx.check_class_grants(&schema)?;
        } else {
            tx.reconcile(tx.opening_ref().reconciled)?;
            tx.record_movement(CommitKind::Reconcile);
        }
        self.commit_checked(&pass, tx, super::publish::group::FenceCheck::Ordinary)
            .into_result()
    }

    /// Refuses a write to a branch not reconciled to the program's rule set when the home rolls
    /// rules out strictly, or while a grant or deny of the home names a row disclosed with an
    /// owner, as the commit leaves the home: the one revoking the last of them is admitted. A
    /// reconciling commit — one that checked every rule — is what such a branch still admits.
    pub(super) fn rollout_admits(&self, tx: &mut worth_relational::Tx) -> Result<(), Error> {
        let schema = &self.shared.schema;
        let pending = match self.shared.config.rollout {
            worth_relational::RolloutPosture::Strict if !tx.reconciles() => {
                !tx.opening_ref()
                    .reconciled
                    .covers(schema.invariant_digest())
                    || tx.has_class_grant(schema)?
            }
            worth_relational::RolloutPosture::Strict
            | worth_relational::RolloutPosture::Ratchet => false,
        };
        match pending {
            true => Err(Error::BranchNeedsReconciliation {
                branch: tx.branch(),
            }),
            false => Ok(()),
        }
    }
}
