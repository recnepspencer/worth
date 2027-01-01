//! The only vote writer. Both subject kinds are checked on the publication
//! root. The record is outside branch history and replaces one signer's vote.
use super::{merge_inputs::merge_inputs, proposal::Operation};
use crate::{ApprovalProposal, Error, Home};
use worth_authz::{ApprovalSubject, Audience, BranchAuthorization};
use worth_id::BranchMergePair;
use worth_relational::{
    admit, approval_key, ApprovalOutcome, ApprovalRow, Facts, LoggedWrite, RecordApprovalOp,
    RootDelta,
};
impl Home {
    pub fn reviewed_case<'a>(
        &self,
        proposal: &'a ApprovalProposal,
    ) -> Result<Option<&'a worth_relational::CaseReview>, Error> {
        let case = proposal.reviewed_case();
        if case.is_some_and(|case| case.home() != self.home_id()) {
            return Err(Error::StalePlan(
                worth_relational::StalePlanReason::EvidenceChanged,
            ));
        }
        Ok(case)
    }

    /// Reconstruct the proposal on the reader's current, disclosed landing.
    pub fn branch_readiness(
        &self,
        proposal: &ApprovalProposal,
        reader: worth_relational::Reader,
        work: &worth_exec::Work,
    ) -> Result<crate::ApprovalReadiness, Error> {
        let ApprovalSubject::BranchSource { target, source, .. } = proposal.subject() else {
            return Err(Error::StalePlan(
                worth_relational::StalePlanReason::EvidenceChanged,
            ));
        };
        let Operation::Branch(publication, choices) = &proposal.operation else {
            return Err(Error::StalePlan(
                worth_relational::StalePlanReason::EvidenceChanged,
            ));
        };
        let (landing, readiness) = self.review_merge(
            BranchMergePair { target, source },
            choices,
            (reader, reader.principal()),
            publication,
            work,
        )?;
        if landing.preview.proposal.digest() != proposal.digest()
            || !landing.preview.conflicts.is_empty()
            || !landing.preview.derived.is_empty()
            || landing.preview.unassignable
        {
            return Err(Error::MergePlanChanged);
        }
        Ok(readiness)
    }
    pub fn record_approval(
        &self,
        approver: impl Into<worth_relational::Reader>,
        proposal: &ApprovalProposal,
    ) -> Result<ApprovalOutcome, Error> {
        let reader = approver.into();
        let approver = reader.principal();
        let pass = admit::<RecordApprovalOp>(&self.shared.admission)?;
        let subject = proposal.subject();
        let target = subject.target();
        let expected = proposal.digest();
        let review = if let Operation::Branch(p, choices) = &proposal.operation
            && (p.signed().is_some() || choices.has_derived_choices())
        {
            let root = self.root()?;
            let (BranchMergePair { target: _, source }, _) = proposal.merge_source()?;
            let pair = BranchMergePair { target, source };
            let views = self.views_of(&root, pair, reader)?;
            choices.require_disclosed([&views.0, &views.1])?;
            if let Some(s) = p.signed() {
                s.check(self.review_basis(&root, pair)?, &views)?;
            }
            Some((root, views))
        } else {
            None
        };
        let mut outcome = None;
        self.moved(&pass, &[], |root, limits| {
            let at = self.now()?;
            let actor = Audience::new(approver, target, at);
            limits.grant(root, actor)?;
            let (key, vote) = match (&proposal.operation, subject) {
                (Operation::Action(case), ApprovalSubject::Entity { .. }) => {
                    limits.retain(case.deadline());
                    case.vote(
                        root,
                        self.schema(),
                        actor.with_purpose(reader.purpose()),
                        expected.to_bytes(),
                    )?
                }
                (
                    Operation::Branch(publication, choices),
                    ApprovalSubject::BranchSource { source, .. },
                ) => {
                    limits.grant(root, actor.on_branch(source))?;
                    let (into, from, (_, bases)) = self.plan(root, target, source)?;
                    let mut inputs = merge_inputs(root, (into, from), &bases)?;
                    inputs.source_keys.extend(choices.derived_writes());
                    let head = &root.commit(into)?.snapshot.rows;
                    if let Some((old, views)) = &review
                        && ((into, from) != (views.0.commit(), views.1.commit())
                            || !root.authority_unchanged(old, [target, source])?
                            || self.posture_on_root(old, target, reader, at)?
                                != views.0.posture()?
                            || self.posture_on_root(old, source, reader, at)?
                                != views.1.posture()?)
                    {
                        return Err(Error::MergePlanChanged);
                    }
                    let touched = if let Some(s) = publication.signed() {
                        if s.basis != self.review_basis(root, BranchMergePair { target, source })? {
                            return Err(Error::MergePlanChanged);
                        }
                        s.touched.clone()
                    } else {
                        inputs.touched(self.schema(), &inputs.source_keys, head, None)?
                    };
                    let facts = Facts::new(&root.home_rows, head);
                    let at_source = facts.with_branch(&inputs.source);
                    let auth = BranchAuthorization::all_from(self.schema().policy().clone());
                    let allowed =
                        auth.authorize_approval(&facts, actor, (source, &at_source), &touched);
                    at_source.settle()?;
                    facts.settle()?;
                    allowed?;
                    let current = publication.proposal(
                        root.home,
                        BranchMergePair { target, source },
                        (into, from),
                        choices,
                        Some((&bases, head, &inputs.source_keys)),
                    )?;
                    if current.digest() != expected {
                        return Err(Error::MergePlanChanged);
                    }
                    (
                        approval_key(subject, "").with_item(approver),
                        ApprovalOutcome::Recorded,
                    )
                }
                _ => {
                    return Err(Error::StalePlan(
                        worth_relational::StalePlanReason::EvidenceChanged,
                    ))
                }
            };
            outcome = Some(vote);
            let row = ApprovalRow {
                digest: expected.to_bytes(),
                at,
                fields: proposal
                    .reviewed_case()
                    .map_or_else(Vec::new, |case| case.vote_fields().to_vec()),
            };
            Ok(RootDelta::transaction(
                Vec::new(),
                vec![LoggedWrite::authored(key, Some(row.cell()))],
            ))
        })?;
        outcome.ok_or(Error::Poisoned)
    }
}
impl ApprovalProposal {
    pub fn entity_readiness(
        &self,
        view: &worth_relational::ReadView,
    ) -> Result<crate::ApprovalReadiness, Error> {
        let Operation::Action(case) = &self.operation else {
            return Err(Error::StalePlan(
                worth_relational::StalePlanReason::EvidenceChanged,
            ));
        };
        if self.subject().target() != view.branch() {
            return Err(Error::StalePlan(
                worth_relational::StalePlanReason::WrongBranch,
            ));
        }
        let action = case.action();
        let progress = view.entity_progress(case, self.digest().to_bytes())?;
        Ok(crate::ApprovalReadiness {
            approvals: vec![(action.rule().id(), progress)],
            require_fresh_auth: action.requires_fresh_auth(),
            ..Default::default()
        })
    }
}
