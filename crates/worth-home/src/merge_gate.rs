//! The merge gate. Whether a merge into a branch is governed is decided in
//! one place, [`MergeGovernance::of`], from the branch's protection and
//! sharing; a merge that names an actor is judged by the ReBAC gate
//! whatever the target's governance, and only an actorless merge into an
//! ungoverned branch passes without it.

use std::collections::BTreeSet;

use worth_authz::{
    Audience, BranchAuthorization, BranchOperation, BranchProtection, MergeRequest, Rights,
};
use worth_id::BranchId;

use super::merge_policy::{triggered, MergeAdmitted, MergeEvidence};
use super::Home;
use super::MergeOptions;
use crate::Error;
use worth_relational::GateLanding;
use worth_relational::{require_gates, Facts};
use worth_relational::{with_bypass, DbRoot, Tx};
use worth_relational::{BranchRef, Schema, Sharing};
use worth_relational::{RowKey, RowRead, RowSpace};

/// Whether every merge into a branch must pass the merge gate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MergeGovernance {
    /// A private branch under no protection: a merge naming an actor is
    /// still judged, and an actorless (system) merge lands.
    Ungoverned,
    /// A shared branch, or one carrying protection: every merge names an
    /// actor the gate admits.
    Governed,
}

impl MergeGovernance {
    /// The one decision: a branch is ungoverned exactly when it is private
    /// and its protection — its row, else what its sharing stands for — is
    /// open. Sharing is not protection: a branch shared under an open
    /// protection is still governed.
    pub(crate) fn of(protection: BranchProtection, sharing: Sharing) -> Self {
        match (sharing, protection == BranchProtection::open()) {
            (Sharing::Private, true) => Self::Ungoverned,
            (Sharing::Private, false) | (Sharing::Shared(_), _) => Self::Governed,
        }
    }
}

use super::merge_touches::{Changes, Writes};

/// The rights merging `source` asks beyond its rows: a source not
/// reconciled to the program's floors is judged completely, classes
/// outside its diff included, so only the program's transition ability
/// may merge it, and a program declaring none refuses it.
fn unreconciled_floors(schema: &Schema, source: &BranchRef) -> Result<Option<Rights>, Error> {
    if !schema.has_floors() || source.reconciled.covers(schema.invariant_digest()) {
        return Ok(None);
    }
    let admin = schema
        .transition_ability()
        .ok_or(Error::BranchNeedsReconciliation { branch: source.id })?;
    Ok(Some(Rights::of(&[admin])))
}

impl Home {
    /// Admits a merge into `target` through the merge gate, reading grants,
    /// relations, both branches' protection and the recorded approvals of
    /// the plan through `facts`, and the source's own relations and fields
    /// through `facts` read with the source's rows. Every entity a key of
    /// `keys` belongs to — both ends of an edge — is decided at its
    /// partition on the target head and at its partition on the source,
    /// whichever exist. With `evidence`, the merge also meets the quorum of
    /// every approval rule of the target's policy its changes trigger.
    pub(super) fn admit_merge<H: RowRead + ?Sized, B: RowRead + ?Sized>(
        &self,
        (target, source): (&BranchRef, &BranchRef),
        rows: (&RowSpace, &RowSpace),
        keys: &BTreeSet<RowKey>,
        judged: (&MergeOptions, Option<&MergeEvidence>),
        facts: &Facts<'_, H, B>,
    ) -> Result<MergeAdmitted, Error> {
        let at_source = facts.with_branch(rows.1);
        let admitted =
            self.admit_merge_on((target, source), rows, keys, judged, (facts, &at_source));
        at_source.settle()?;
        admitted
    }

    fn admit_merge_on<H: RowRead + ?Sized, B: RowRead + ?Sized>(
        &self,
        (target, source): (&BranchRef, &BranchRef),
        rows: (&RowSpace, &RowSpace),
        keys: &BTreeSet<RowKey>,
        (options, evidence): (&MergeOptions, Option<&MergeEvidence>),
        (facts, at_source): (&Facts<'_, H, B>, &dyn worth_authz::FactReader),
    ) -> Result<MergeAdmitted, Error> {
        // The source's protection binds whatever the target admits, actor
        // or not, so a sandbox that forbids merging out never lands.
        let source_protection = facts.protection(source.id, source.sharing.protection());
        source_protection.require(BranchOperation::MergeAsSource, source.id)?;
        let protection = facts.protection(target.id, target.sharing.protection());
        let schema = &self.shared.schema;
        let policy = schema.branch_policy(protection.policy())?;
        let actor = match (
            options.actor,
            MergeGovernance::of(protection, target.sharing),
        ) {
            (Some(actor), MergeGovernance::Ungoverned | MergeGovernance::Governed) => actor,
            (None, MergeGovernance::Ungoverned) => return Ok(MergeAdmitted::default()),
            (None, MergeGovernance::Governed) => {
                return Err(Error::Schema(
                    "a shared or protected branch merges only with an actor",
                ))
            }
        };
        let direct;
        let writes = if let Some(evidence) = evidence {
            &evidence.writes
        } else {
            let sides = [rows.0, rows.1];
            let judged = Changes::between(sides).authority_keys(schema, keys)?;
            direct = Writes::merging(schema, &judged, sides)?;
            &direct
        };
        let touched = writes.touched();
        let audience = Audience::new(actor, target.id, self.now()?);
        let rules = match (policy, evidence) {
            (Some(policy), Some(_)) => triggered(policy, keys, &touched, [rows.0, rows.1])?,
            _ => Vec::new(),
        };
        // Recorded approvals are read only for a quorum to count them.
        let approvers = match evidence {
            Some(evidence) if !rules.is_empty() => {
                facts.approvers((target.id, source.id), evidence.digest)?
            }
            _ => Vec::new(),
        };
        let resolving = evidence.map_or(&[][..], |evidence| &evidence.resolving[..]);
        let mut request = MergeRequest::new(audience, source.id, &touched)
            .target_rights(&writes.required)
            .protected_by(protection)
            .source_protected_by(source_protection)
            .source_facts(at_source)
            .approved_by_all(&approvers)
            .resolving(resolving);
        if let Some(rights) = unreconciled_floors(schema, source)? {
            request = request.requiring(rights);
        }
        if let Some(evidence) = evidence {
            request = request.authored_by(&evidence.authors);
        }
        if let Some(approver) = options.approver {
            request = request.approved_by(approver);
        }
        let authorization = BranchAuthorization::all_from(schema.policy().clone());
        let gate = authorization.merge_gate();
        let (admission, bypassed) =
            with_bypass(&rules, (facts, schema.policy(), audience), |quorum| {
                Ok(gate.admit(facts, &request.quorum(quorum))?)
            })?;
        // The named approver standing behind the merge is recorded with
        // every approver a quorum counted.
        let mut approvers = admission.approvers().to_vec();
        if let Some(approver) = admission
            .approver()
            .filter(|named| !approvers.contains(named))
        {
            approvers.push(approver);
        }
        Ok(MergeAdmitted {
            mover: Some(audience),
            approvers,
            bypassed,
        })
    }

    pub(super) fn admit_landing(
        &self,
        tx: &mut Tx,
        source: BranchId,
        inputs: &super::merge_inputs::MergeInputs,
        keys: &BTreeSet<RowKey>,
        options: &MergeOptions,
        evidence: &MergeEvidence,
    ) -> Result<(), Error> {
        let (reference, head) = (tx.opening_ref(), tx.branch_draft().base().clone());
        let source_ref = *tx.opening_root().reference(source)?;
        let admitted = tx.with_facts(|facts| {
            self.admit_merge(
                (&reference, &source_ref),
                (&head, &inputs.source),
                keys,
                (options, Some(evidence)),
                facts,
            )
        })??;
        admitted.record(tx, source)
    }

    /// Admits telling `actor` a merge into `target` has conflicts: an
    /// actorless merge only into an ungoverned branch, and an actor only
    /// when it may merge every row `keys` touch — enter and read at the
    /// source, merge and the required row rights on the target — so a conflict on a
    /// row it may not read is refused as that, never counted (S8).
    pub(super) fn admit_before_conflicts(
        &self,
        tx: &mut Tx,
        (target, source): (&BranchRef, &BranchRef),
        inputs: &super::merge_inputs::MergeInputs,
        keys: &BTreeSet<RowKey>,
        actor: Option<worth_id::EntityId>,
    ) -> Result<(), Error> {
        let writes = Writes::landing(tx, inputs, keys)?;
        let touched = writes.touched();
        let now = self.now()?;
        let policy = self.shared.schema.policy().clone();
        tx.with_facts(|facts| {
            // Refused as the merge itself would be: the source's protection
            // first, actor or not, then the gate in its own order.
            let source_protection = facts.protection(source.id, source.sharing.protection());
            source_protection.require(BranchOperation::MergeAsSource, source.id)?;
            let protection = facts.protection(target.id, target.sharing.protection());
            let Some(actor) = actor else {
                return match MergeGovernance::of(protection, target.sharing) {
                    MergeGovernance::Ungoverned => Ok(()),
                    MergeGovernance::Governed => Err(Error::Schema(
                        "a shared or protected branch merges only with an actor",
                    )),
                };
            };
            // No approver is asked of a merge that cannot land yet.
            let merging = match protection.forbids_merge_into() {
                true => BranchProtection::open().forbid_merge_into(),
                false => BranchProtection::open(),
            };
            let at_source = facts.with_branch(&inputs.source);
            let audience = Audience::new(actor, target.id, now);
            let mut request = MergeRequest::new(audience, source.id, &touched)
                .target_rights(&writes.required)
                .protected_by(merging)
                .source_protected_by(source_protection)
                .source_facts(&at_source);
            if let Some(rights) = unreconciled_floors(&self.shared.schema, source)? {
                request = request.requiring(rights);
            }
            let admitted = BranchAuthorization::all_from(policy)
                .merge_gate()
                .admit(facts, &request);
            at_source.settle()?;
            admitted.map(drop).map_err(Error::from)
        })?
    }

    /// Admits a merge that lands no merge commit (up to date, or a
    /// fast-forward) against `root`'s head of `target`, reading the facts
    /// straight from `root`: under the writer lock when `root` is the root
    /// being published over. A fast-forward also passes every gate of the
    /// target's policy over the head it moves to, with no bypass: it makes
    /// no commit to record one on.
    pub(super) fn admit_on_head(
        &self,
        root: &DbRoot,
        (target, source): (BranchId, BranchId),
        (source_rows, keys): (&RowSpace, &BTreeSet<RowKey>),
        judged: (&MergeOptions, Option<&GateLanding>),
        limits: &mut worth_relational::Validity,
    ) -> Result<(), Error> {
        let head = &root.head(target)?.snapshot.rows;
        let facts = Facts::new(&root.home_rows, head);
        let reference = root.reference(target)?;
        let admitted = self.admit_merge(
            (reference, root.reference(source)?),
            (head, source_rows),
            keys,
            (judged.0, None),
            &facts,
        );
        let protection = facts.protection(target, reference.sharing.protection());
        facts.settle()?;
        let admission = admitted?;
        if let Some(actor) = admission.mover {
            for who in std::iter::once(actor.principal()).chain(admission.approvers) {
                for branch in [target, source] {
                    limits.grant(root, Audience::new(who, branch, actor.at()))?;
                }
            }
        }
        if let (Some(landing), Some(policy)) = (
            judged.1,
            self.shared.schema.branch_policy(protection.policy())?,
        ) {
            require_gates(
                policy,
                landing,
                (head, source_rows),
                &self.shared.schema,
                &root.head(source)?.snapshot.indexes,
            )?;
        }
        Ok(())
    }
}

impl MergeAdmitted {
    /// Keep both sides' authority live through publication of a checked merge.
    pub(super) fn record(self, tx: &mut Tx, source: BranchId) -> Result<(), Error> {
        if let Some(mover) = self.mover {
            tx.fence_group_access(Audience::new(mover.principal(), source, mover.at()))?;
            tx.fence_group_access(mover)?;
            for &approver in &self.approvers {
                tx.fence_group_access(Audience::new(approver, mover.branch(), mover.at()))?;
                tx.fence_group_access(Audience::new(approver, source, mover.at()))?;
            }
        }
        tx.record_admission(self.mover, self.approvers, self.bypassed);
        Ok(())
    }
}
