//! Every actor goes through ReBAC. Only ungoverned private targets accept actorless merges.

use super::{
    merge_policy::{triggered, MergeAdmitted, MergeEvidence},
    Home, MergeOptions,
};
use crate::Error;
use std::collections::BTreeSet;
use worth_authz::{
    Audience, BranchAuthorization, BranchOperation, BranchProtection, MergeRequest, Rights,
};
use worth_id::{BranchId, BranchMergePair, CommitId, EntityId};
use worth_relational::{
    with_bypass, BranchRef, DbRoot, Facts, GateLanding, RowKey, RowRead, RowSpace, Schema, Sharing,
    Tx,
};

/// Whether every merge into a branch must pass the merge gate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MergeGovernance {
    /// A private branch under no protection: a merge naming an actor is
    /// still judged, and an actorless (system) merge lands.
    Ungoverned,
    /// A shared branch, or one carrying protection: every merge names an actor the gate admits.
    Governed,
}
impl MergeGovernance {
    /// The one decision: a branch is ungoverned exactly when it is private and its protection —
    /// its row, else what its sharing stands for — is open. Sharing is not protection: a branch
    /// shared under an open protection is still governed.
    pub(crate) fn of(protection: BranchProtection, sharing: Sharing) -> Self {
        match (sharing, protection == BranchProtection::open()) {
            (Sharing::Private, true) => Self::Ungoverned,
            (Sharing::Private, false) | (Sharing::Shared(_), _) => Self::Governed,
        }
    }
}

use super::merge_touches::Writes;

/// The rights merging `source` asks beyond its rows: a source not reconciled to the program's
/// floors is judged completely, classes outside its diff included, so only the program's
/// transition ability may merge it, and a program declaring none refuses it.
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
    /// Check permissions at both placements of each row and both edge endpoints.
    /// With evidence, require the triggered quorums on the same tracked facts.
    pub(super) fn admit_merge<H: RowRead + ?Sized, B: RowRead + ?Sized>(
        &self,
        MergeRefs { target, source }: MergeRefs<'_>,
        rows: (&RowSpace, &RowSpace),
        keys: &BTreeSet<RowKey>,
        judged: (&MergeOptions, &MergeEvidence),
        facts: &Facts<'_, H, B>,
    ) -> Result<MergeAdmitted, Error> {
        let at_source = facts.with_branch(rows.1);
        let admitted = self.admit_merge_on(
            MergeRefs { target, source },
            rows,
            keys,
            judged,
            (facts, &at_source),
        );
        at_source.settle()?;
        admitted
    }
    fn admit_merge_on<H: RowRead + ?Sized, B: RowRead + ?Sized>(
        &self,
        MergeRefs { target, source }: MergeRefs<'_>,
        rows: (&RowSpace, &RowSpace),
        keys: &BTreeSet<RowKey>,
        (options, evidence): (&MergeOptions, &MergeEvidence),
        (facts, at_source): (&Facts<'_, H, B>, &dyn worth_authz::FactReader),
    ) -> Result<MergeAdmitted, Error> {
        // The source's protection binds whatever the target admits, actor
        // or not, so a sandbox that forbids merging out never lands.
        let source_protection = facts.protection(source.id, source.sharing.protection());
        let publication = evidence.proposal.publication()?;
        if !publication.refs_only() {
            source_protection.require(BranchOperation::MergeAsSource, source.id)?;
        }
        let protection = facts.protection(target.id, target.sharing.protection());
        let schema = &self.shared.schema;
        let policy = schema.branch_policy(protection.policy())?;
        let actor = match (
            options.actor,
            MergeGovernance::of(protection, target.sharing),
        ) {
            (Some(actor), MergeGovernance::Ungoverned | MergeGovernance::Governed) => actor,
            (None, MergeGovernance::Ungoverned)
                if options.intent.extra.rules().next().is_none()
                    && !options.intent.extra.require_fresh_auth =>
            {
                return Ok(MergeAdmitted::default())
            }
            (None, MergeGovernance::Governed | MergeGovernance::Ungoverned) => {
                return Err(Error::Schema(
                    "a shared or protected branch merges only with an actor",
                ))
            }
        };
        let writes = &evidence.writes;
        let touched = writes.touched();
        let audience = Audience::new(actor, target.id, self.now()?);
        let extra = publication.additional();
        let rules = triggered(
            policy,
            &extra,
            publication,
            keys,
            &touched,
            [rows.0, rows.1],
        )?;
        let approvers = if rules.is_empty() && options.approver.is_none() {
            Vec::new()
        } else {
            facts.approvers(evidence.proposal.subject(), evidence.proposal.digest())?
        };
        let resolving = &evidence.resolving;
        let mut request = MergeRequest::new(audience, source.id, &touched)
            .target_rights(&writes.required)
            .protected_by(protection)
            .source_protected_by(source_protection)
            .source_facts(at_source)
            .approved_by_all(&approvers)
            .resolving(resolving);
        // A missing or mismatched proof discloses nothing about which
        // principals have already voted. The writer retires it only on success.
        let fresh = options.intent.extra.require_fresh_auth
            || policy.is_some_and(|p| p.requires_fresh_auth());
        let step = fresh
            .then(|| self.branch_step(audience, &evidence.proposal, options.proof))
            .transpose()?;
        let authorization = BranchAuthorization::all_from(schema.policy().clone());
        if publication.refs_only() {
            // Each edit has already passed its own rights and direct-write
            // checks. There is no merge right or commit to audit a bypass.
            if publication.action().is_some() {
                authorization.authorize_source_read(
                    at_source,
                    audience.on_branch(source.id),
                    &touched,
                )?;
                authorization.authorize_source_read(facts, audience, &touched)?;
            }
            let demanded: Vec<_> = rules
                .iter()
                .map(|rule| (rule.id(), rule.quorum()))
                .collect();
            let request = request.authored_by(&evidence.authors).quorum(&demanded);
            let approvers = authorization.require_quorum(facts, &request)?;
            return Ok(MergeAdmitted {
                mover: Some(audience),
                step,
                approvers,
                bypassed: Vec::new(),
            });
        }
        if let Some(rights) = unreconciled_floors(schema, source)? {
            request = request.requiring(rights);
        }
        request = request.authored_by(&evidence.authors);
        if let Some(approver) = options.approver {
            request = request.approved_by(approver);
        }
        let gate = authorization.merge_gate();
        let (admission, bypassed) =
            with_bypass(&rules, (facts, schema.policy(), audience), |quorum| {
                Ok(gate.admit(facts, &request.quorum(quorum))?)
            })?;
        if options
            .approver
            .is_some_and(|who| !approvers.contains(&who))
        {
            return Err(Error::MergePlanChanged);
        }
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
            step,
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
        (options, purpose): (&MergeOptions, Option<worth_authz::PurposeId>),
        evidence: &MergeEvidence,
    ) -> Result<Option<worth_authz::FreshAuthAdmission>, Error> {
        let (reference, head) = (tx.opening_ref(), tx.branch_draft().base().clone());
        let source_ref = *tx.opening_root().reference(source)?;
        let mut admitted = tx.with_facts(|facts| {
            self.admit_merge(
                MergeRefs {
                    target: &reference,
                    source: &source_ref,
                },
                (&head, &inputs.source),
                keys,
                (options, evidence),
                facts,
            )
        })??;
        let step = admitted.step;
        // The merge right is judged for no purpose, but the target's gates
        // explain a refusal as the mover reads.
        admitted.mover = (admitted.mover).map(|mover| mover.with_purpose(purpose));
        admitted.record(tx, source)?;
        Ok(step)
    }
    /// Admits telling `actor` a merge into `target` has conflicts: an actorless merge only into
    /// an ungoverned branch, and an actor only when it may merge every row `keys` touch — enter
    /// and read at the source, merge and the required row rights on the target — so a conflict
    /// on a row it may not read is refused as that, never counted (S8).
    pub(super) fn admit_before_conflicts(
        &self,
        tx: &mut Tx,
        MergeRefs { target, source }: MergeRefs<'_>,
        inputs: &super::merge_inputs::MergeInputs,
        keys: &BTreeSet<RowKey>,
        actor: Option<worth_id::EntityId>,
    ) -> Result<(), Error> {
        let writes = Writes::landing(tx, inputs, keys, None)?;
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
    /// Admits a merge that lands no merge commit (up to date, or a fast-forward) against
    /// `root`'s head of `target`, reading the facts straight from `root`: under the writer lock
    /// when `root` is the root being published over. A fast-forward also passes every gate of
    /// the target's policy over the head it moves to, with no bypass: it makes no commit to
    /// record one on.
    pub(super) fn admit_on_head(
        &self,
        root: &DbRoot,
        BranchMergePair { target, source }: BranchMergePair,
        (source_rows, keys, authored): (&RowSpace, &BTreeSet<RowKey>, &BTreeSet<EntityId>),
        judged: HeadReview<'_>,
        limits: &mut worth_relational::Validity,
    ) -> Result<Option<worth_relational::LoggedWrite>, Error> {
        let head = &root.head(target)?.snapshot.rows;
        let facts = Facts::new(&root.home_rows, head);
        let reference = root.reference(target)?;
        let sides = [head, source_rows];
        let authority = super::merge_touches::Changes::between(sides)
            .with_authored(authored)
            .authority_keys(self.schema(), keys)?;
        let evidence = MergeEvidence {
            writes: Writes::merging(self.schema(), &authority, sides)?,
            proposal: judged.proposal.clone(),
            // Never manufacture an empty author set for an advancing head.
            authors: match judged.advance {
                Some((bases, _)) => {
                    worth_relational::authors_of(root, judged.proposal.subject(), bases)?.0
                }
                None if keys.is_empty() => worth_authz::AuthorSet::known([]),
                None => worth_authz::AuthorSet::Unknown,
            },
            resolving: Vec::new(),
        };
        let admitted = self.admit_merge(
            MergeRefs {
                target: reference,
                source: root.reference(source)?,
            },
            (head, source_rows),
            keys,
            (judged.options, &evidence),
            &facts,
        );
        let protection = facts.protection(target, reference.sharing.protection());
        facts.settle()?;
        let admission = admitted?;
        if judged.advance.is_some() {
            self.schema().check_frozen_forward(
                head,
                source_rows,
                keys,
                &root.home_rows,
                admission.mover,
            )?;
        }
        if let Some(actor) = admission.mover {
            for who in std::iter::once(actor.principal()).chain(admission.approvers) {
                for branch in [target, source] {
                    limits.grant(root, Audience::new(who, branch, actor.at()))?;
                }
            }
        }
        if let (Some((bases, purpose)), Some(policy)) = (
            judged.advance,
            self.shared.schema.branch_policy(protection.policy())?,
        ) && !policy.gates().is_empty()
        {
            let actor = admission
                .mover
                .ok_or(Error::Schema("missing merge actor"))?;
            let landing = GateLanding {
                target,
                now: actor.at(),
                movement: worth_relational::RefMove::FastForward,
                actor: Some(actor.principal()),
                source_head: Some(judged.proposal.merge_source()?.1),
                bases: bases.to_vec(),
                edits: judged.proposal.publication()?.edits.clone(),
            };
            self.ref_gates(
                root,
                policy,
                landing,
                &root.head(source)?.snapshot,
                (Some(source), purpose),
                limits,
            )?;
        }
        if let Some(step) = admission.step {
            let actor = admission
                .mover
                .ok_or(Error::Schema("missing publication actor"))?;
            return self.step_write(root, actor, judged.proposal, step, limits);
        }
        Ok(None)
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

pub(super) struct MergeRefs<'a> {
    pub target: &'a BranchRef,
    pub source: &'a BranchRef,
}
pub(super) struct HeadReview<'a> {
    pub options: &'a MergeOptions<'a>,
    pub advance: Option<(&'a [CommitId], Option<worth_authz::PurposeId>)>,
    pub proposal: &'a crate::ApprovalProposal,
}
