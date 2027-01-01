//! A declared action can be reviewed against a source contribution while
//! remaining a direct write. Its transaction cannot rebase or switch sources.
use super::{
    merge_inputs::merge_inputs, merge_policy::MergeEvidence, merge_touches::Writes,
    proposal::Publication,
};
use crate::{ApprovalProposal, ApprovalReadiness, BranchIntent, Error, Home, MergeOptions};
use worth_authz::{Ability, ApprovalSubject, Audience, FreshAuthProof};
use worth_exec::Work;
use worth_id::BranchMergePair;
use worth_relational::{admit, authors_of, ActionPlan, PreviewMergeOp, Reader, Tx};
impl Home {
    pub fn review_branch_action(
        &self,
        pair: BranchMergePair,
        reader: Reader,
        action: ActionPlan,
        terms: &BranchIntent,
        work: &Work,
    ) -> Result<(ApprovalProposal, ApprovalReadiness), Error> {
        let publication = Publication::new(terms, None, crate::proposal::Route::Direct(action));
        let (landing, readiness) = self.review_merge(
            pair,
            &Default::default(),
            (reader, reader.principal()),
            &publication,
            work,
        )?;
        if !landing.preview.conflicts.is_empty() {
            return Err(Error::MergePlanChanged);
        }
        Ok((landing.preview.proposal, readiness))
    }
    /// Reviews the contribution again under `work`, then spends the approval
    /// in the action's own transaction.
    pub fn spend_approval(
        &self,
        tx: &mut Tx,
        plan: &ApprovalProposal,
        proof: Option<&FreshAuthProof>,
        declared: Option<worth_authz::FreshAuthAdmission>,
        work: &Work,
    ) -> Result<(), Error> {
        if plan.subject().target() != tx.branch() {
            return Err(Error::StalePlan(
                worth_relational::StalePlanReason::WrongBranch,
            ));
        }
        let who = tx.actor().ok_or(Error::Schema("missing action actor"))?;
        let ApprovalSubject::BranchSource { target, source, .. } = plan.subject() else {
            let case = self.reviewed_case(plan)?.ok_or(Error::StalePlan(
                worth_relational::StalePlanReason::EvidenceChanged,
            ))?;
            return tx.spend_action_approval(case, plan.digest().to_bytes(), proof, declared);
        };
        if let Some(admission) = declared {
            tx.spend_fresh_auth(who, plan.intent(), admission)?;
        }
        let publication = plan.publication()?;
        if !matches!(publication.route, crate::proposal::Route::Direct(_)) {
            return Err(Error::StalePlan(
                worth_relational::StalePlanReason::EvidenceChanged,
            ));
        }
        let now = self.now()?;
        tx.require_branch_ability((who, now), source, Ability::Enter)?;
        let root = tx.opening_root().clone();
        let (into, from, (_, bases)) = self.plan(&root, target, source)?;
        let inputs = merge_inputs(&root, (into, from), &bases)?;
        let head = &root.head(target)?.snapshot.rows;
        let keys = &inputs.source_keys;
        let current = publication.proposal(
            root.home,
            BranchMergePair { target, source },
            (into, from),
            &Default::default(),
            Some((&bases, head, keys)),
        )?;
        if current.digest() != plan.digest() {
            return Err(Error::MergePlanChanged);
        }
        let evidence = MergeEvidence {
            writes: Writes::merging(self.schema(), keys, [head, &inputs.source])?,
            authors: authors_of(&root, plan.subject(), &bases)?.0,
            proposal: current,
            resolving: Vec::new(),
        };
        let options = MergeOptions {
            intent: publication.terms.clone(),
            actor: Some(who),
            proof,
            ..Default::default()
        };
        let pair = crate::merge_gate::MergeRefs {
            target: root.reference(target)?,
            source: root.reference(source)?,
        };
        let admitted = tx.with_facts(|facts| {
            self.admit_merge(
                pair,
                (head, &inputs.source),
                keys,
                (&options, &evidence),
                facts,
            )
        })??;
        let pass = admit::<PreviewMergeOp>(&self.shared.admission)?;
        let review = self.reviewed(
            (&pass, work),
            &root,
            BranchMergePair { target, source },
            (&Default::default(), publication),
            None,
        )?;
        if !review.landing.preview.conflicts.is_empty() {
            return Err(Error::MergePlanChanged);
        }
        for principal in &admitted.approvers {
            for branch in [source, target] {
                tx.fence_group_access(Audience::new(*principal, branch, now))?;
            }
        }
        spend_step(tx, who, plan, declared, admitted.step)?;
        tx.record_branch_action(source, plan.digest().to_bytes(), admitted.approvers)
    }
}

pub(crate) fn spend_step(
    tx: &mut Tx,
    who: worth_id::EntityId,
    plan: &ApprovalProposal,
    declared: Option<worth_authz::FreshAuthAdmission>,
    step: Option<worth_authz::FreshAuthAdmission>,
) -> Result<(), Error> {
    if let Some(admission) = step {
        // Both policies inspect the same proof. Retire a shared
        // nonce once while fencing the earlier of the two deadlines.
        if admission.spends().is_some() && admission.spends() == declared.and_then(|a| a.spends()) {
            tx.retain_boundary(
                admission
                    .deadline(who, plan.intent())
                    .map_err(worth_authz::Error::from)?,
            );
        } else {
            tx.spend_fresh_auth(who, plan.intent(), admission)?;
        }
    }
    Ok(())
}
