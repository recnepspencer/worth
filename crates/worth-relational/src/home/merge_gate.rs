//! The merge gate. Whether a merge into a branch is governed is decided in
//! one place, [`MergeGovernance::of`], from the branch's protection and
//! sharing; a merge that names an actor is judged by the ReBAC gate
//! whatever the target's governance, and only an actorless merge into an
//! ungoverned branch passes without it.

use std::collections::BTreeSet;

use worth_authz::{
    Ability, Audience, Authorizer, BranchAuthorization, BranchOperation, BranchProtection,
    MergeRequest, RowRef,
};
use worth_id::BranchId;

use super::merge_policy::{triggered, MergeAdmitted, MergeEvidence};
use super::merging::MergeOptions;
use super::Home;
use crate::commit::{with_bypass, DbRoot, Tx};
use crate::constraints::{require_gates, Facts};
use crate::git::{BranchRef, Sharing};
use crate::rows::{directory_key, ClusterSpec, DirectoryRow, RowKey, RowRead, RowSpace};
use crate::schema::GateLanding;
use crate::Error;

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

/// The rows `keys` touch: every entity a key belongs to — both endpoints
/// of an edge, rights-bearing edges included — at its partition on each of
/// `sides` where it exists there, so moving an entity across partitions
/// touches both.
pub(super) fn touched_rows<const N: usize>(
    keys: &BTreeSet<RowKey>,
    sides: [&RowSpace; N],
) -> Result<Vec<RowRef>, Error> {
    Ok(touches(keys, sides)?.0)
}

/// Naming changes also need read on the target, just as a direct split
/// does. Include last placements, even when a directory is already gone.
pub(super) fn touches<const N: usize>(
    keys: &BTreeSet<RowKey>,
    sides: [&RowSpace; N],
) -> Result<(Vec<RowRef>, BTreeSet<RowRef>), Error> {
    let mut touched = BTreeSet::new();
    let mut holders = BTreeSet::new();
    for key in keys {
        if crate::naming::is_lineage_row(key) {
            for side in sides {
                if let Some(row) = side.get(key)? {
                    holders.extend(crate::naming::Record::decode(row.cell())?.holder_rows());
                }
            }
            continue;
        }
        for entity in ClusterSpec::of(key)?
            .endpoints
            .of(key)
            .into_iter()
            .flatten()
        {
            for side in sides {
                if let Some(row) = side.get(&directory_key(entity))? {
                    touched.insert(RowRef::new(entity, DirectoryRow::decode(row.cell())?.scope));
                }
            }
        }
    }
    touched.extend(&holders);
    Ok((touched.into_iter().collect(), holders))
}

impl Home {
    fn read_holders(
        &self,
        facts: &dyn worth_authz::FactReader,
        audience: Audience,
        holders: &BTreeSet<RowRef>,
    ) -> Result<(), Error> {
        if holders.is_empty() {
            return Ok(());
        }
        let access = Authorizer::new(facts, self.shared.schema.policy()).access(audience)?;
        let mut unreachable = 0;
        for &row in holders {
            if !access.check(Ability::Read, row)?.is_allowed() {
                unreachable += 1;
            }
        }
        if unreachable > 0 {
            return Err(worth_authz::Error::RowsOutOfReach {
                ability: Ability::Read,
                branch: audience.branch(),
                unreachable,
            }
            .into());
        }
        Ok(())
    }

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
        let (touched, mut holders) = touches(keys, [rows.0, rows.1])?;
        // Source admission alone does not disclose the target balance.
        // Include old and incoming placements even on a ref-only landing.
        holders.extend(
            touched
                .iter()
                .filter(|row| schema.protects_group(row.entity().table()))
                .copied(),
        );
        let audience = Audience::new(actor, target.id, self.now()?);
        self.read_holders(facts, audience, &holders)?;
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
            .protected_by(protection)
            .source_protected_by(source_protection)
            .source_facts(at_source)
            .approved_by_all(&approvers)
            .resolving(resolving);
        if schema.has_floors() && !source.reconciled.covers(schema.invariant_digest()) {
            // A complete check also judges classes outside the source diff.
            let admin = schema
                .transition_ability()
                .ok_or(Error::BranchNeedsReconciliation { branch: source.id })?;
            request = request.requiring(worth_authz::Rights::of(&[admin]));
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

    /// Admits telling `actor` a merge into `target` has conflicts: an
    /// actorless merge only into an ungoverned branch, and an actor only
    /// when it may merge every row `keys` touch — enter and read at the
    /// source, merge on the target and write there — so a conflict on a
    /// row it may not read is refused as that, never counted (S8).
    pub(super) fn admit_before_conflicts(
        &self,
        tx: &mut Tx,
        (target, source): (&BranchRef, &BranchRef),
        source_rows: &RowSpace,
        keys: &BTreeSet<RowKey>,
        actor: Option<worth_id::EntityId>,
    ) -> Result<(), Error> {
        let head = tx.rows.base().clone();
        let (touched, holders) = touches(keys, [&head, source_rows])?;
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
            let at_source = facts.with_branch(source_rows);
            let audience = Audience::new(actor, target.id, now);
            self.read_holders(facts, audience, &holders)?;
            let request = MergeRequest::new(audience, source.id, &touched)
                .protected_by(merging)
                .source_protected_by(source_protection)
                .source_facts(&at_source);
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
        admitted?;
        if let (Some(landing), Some(policy)) = (
            judged.1,
            self.shared.schema.branch_policy(protection.policy())?,
        ) {
            require_gates(policy, landing, (head, source_rows))?;
        }
        Ok(())
    }
}

impl MergeAdmitted {
    /// Keep both sides' authority live through publication of a checked merge.
    pub(super) fn record(self, tx: &mut Tx, source: BranchId) -> Result<(), Error> {
        if let Some(mover) = self.mover
            && tx.schema.has_floors()
        {
            tx.fence_group_access(Audience::new(mover.principal(), source, mover.at()))?;
            tx.fence_group_access(mover)?;
        }
        tx.governed.mover = self.mover;
        tx.governed.approvers = self.approvers;
        tx.governed.bypassed = self.bypassed;
        Ok(())
    }
}
