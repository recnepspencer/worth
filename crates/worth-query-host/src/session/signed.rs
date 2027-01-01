//! Review and vote on one immutable candidate. Only preparation takes the key.
use super::{ConflictReview, RefTransaction, Session};
use crate::home::ApprovalReadiness;
use crate::{
    read::{ReadHead, WorldRead},
    write::{self, ActionRun, InstalledAction, Repeat},
    ApprovalDigest, Error, FreshAuthProof,
};
use std::sync::Arc;
use worth_home::{CommitPreview, SignedLookup};
use worth_query_decl::lowering::{Action, Declares, Latest, WorthAction, WorthRow};
use worth_query_decl::{Ability, EntityId, WorthProgram};
use worth_query_runtime::{SignedMergeReceipt, SignedMergeStatus};
use worth_relational::Error::MergePlanChanged;

use crate::ApprovalProposal;
use std::marker::PhantomData;

pub(super) struct Signing<P: WorthProgram> {
    resources: Arc<std::sync::OnceLock<P::Resources>>,
    refs: worth_home::ReviewedRefs,
    sharing: Vec<crate::BranchId>,
}

impl<P: WorthProgram> RefTransaction<'_, P> {
    pub(super) fn signing(&self) -> Arc<Signing<P>> {
        Arc::new(Signing {
            resources: self.door.session.resources.clone(),
            refs: self.refs.reviewed_refs(),
            sharing: self.sharing.clone(),
        })
    }
}

/// A joint candidate whose immutable proposal is the only subject of votes.
#[must_use]
pub struct SignedMergePlan<P: WorthProgram, A> {
    state: SignedPlanState,
    proposal: ApprovalProposal,
    types: PhantomData<fn(P, A) -> (P, A)>,
}

struct SignedPlanState {
    core: std::sync::Weak<crate::home::Core>,
    publisher: worth_relational::Reader,
    candidate: worth_home::SignedPlan,
    slots: Vec<Option<worth_value::Value>>,
    subject: EntityId,
    ticket: [u8; 32],
}

impl<P: WorthProgram, A> SignedMergePlan<P, A> {
    pub fn proposal(&self) -> &ApprovalProposal {
        &self.proposal
    }
    pub fn digest(&self) -> ApprovalDigest {
        self.proposal.digest()
    }
    pub fn ticket(&self) -> [u8; 32] {
        self.state.ticket
    }
}

/// A single-use joint settlement, including its receipt claim.
#[must_use]
pub struct StagedSignedMerge<P: WorthProgram> {
    preview: Box<CommitPreview>,
    digest: ApprovalDigest,
    ticket: [u8; 32],
    program: PhantomData<fn(P) -> P>,
}

pub enum SignedMergePreparation<P: WorthProgram, R> {
    Staged(StagedSignedMerge<P>, R),
    Answered(SignedMergeStatus),
}

impl<P: WorthProgram> ConflictReview<P> {
    /// Choose a durable idempotency ticket before binding the action.
    pub fn with_ticket(mut self, ticket: [u8; 32]) -> Self {
        if let super::review::ReviewKind::Merge(state) = &mut self.kind {
            state.ticket = Some(ticket);
        }
        self
    }

    /// Bind the choices and installed action to one immutable proposal.
    /// Approve its proposal, then prepare and publish that same candidate.
    /// By default the original review identifies the ticket.
    pub fn land_with<A: InstalledAction<P, Refusal = Error> + WorthAction<Basis = Latest>>(
        &self,
        input: A,
    ) -> Result<SignedMergePlan<P, A>, Error>
    where
        P: Declares<Action, A>,
    {
        let state = self.merge_state()?;
        let names = self
            .unanswered()
            .map(|entry| entry.map(|(index, item)| format!("#{} {item:?}", index + 1)))
            .collect::<Result<Vec<_>, _>>()?;
        if !names.is_empty() {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::UnresolvedConflicts(names),
            ));
        }
        let decl = A::ACTION;
        if decl.declares_once_per()
            || input.once_per()?.is_some()
            || decl.approval_case().is_some()
            || state.intent.source_pinned
            || write::sends_effects(&decl)
        {
            return Err(Error::unsupported(
                decl.name(),
                "requires an exact review, local action, unbounded key and no proof at planning",
            ));
        }
        let core = state.core()?;
        let reader = state.binding.reader;
        let (pair, _) = state.binding.branches()?;
        let signing = state.signing.as_ref().ok_or(MergePlanChanged)?;
        core.require_open()?;
        core.require(pair.target, reader, Ability::Merge)?;
        core.require(pair.source, reader, Ability::Enter)?;
        for &branch in &signing.sharing {
            if branch != pair.target {
                core.require_live(pair.target)?;
            }
            core.require(branch, reader, Ability::Enter)?;
        }
        let refs = signing.refs.on(&core.rel)?;
        let work = core.review_work();
        let proposal = state.proposal()?;
        let ticket = state.ticket.unwrap_or_else(|| proposal.digest().to_bytes());
        if state.up_to_date {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::NoMergeContribution,
            ));
        }
        let operation = crate::Plan::bind(
            core.program.name(),
            pair.target,
            reader.principal(),
            input,
            None,
        )?;
        let subject: EntityId = operation.subject().into();
        let slots = operation.slots().clone();
        let resources = signing
            .resources
            .get()
            .ok_or_else(Error::release_unavailable)?;
        let action = core.bind_action(decl, subject, operation.intent())?;
        let plan = refs.plan_signed(
            (proposal.inner(), &state.choices),
            &state.intent,
            action,
            ticket,
            &work,
            |tx, view| -> Result<(), Error> {
                if let Some(right) = decl.required_ability() {
                    if !tx.permits(right, subject)? {
                        return Err(Error::release_unavailable());
                    }
                    tx.require(right, subject);
                }
                tx.bind_action_subject(subject)?;
                let (_, log) = write::write_in(&core, (tx, view), Some(&decl), resources, |d| {
                    A::apply(d, A::from_slots(&slots)?, resources).map(drop)
                })?;
                write::note(&core, tx, reader.principal(), log.summary)?;
                Ok(())
            },
        )?;
        Ok(SignedMergePlan {
            proposal: ApprovalProposal::new(plan.proposal().clone()),
            types: PhantomData,
            state: SignedPlanState {
                core: Arc::downgrade(&core),
                publisher: reader,
                candidate: plan,
                slots,
                subject,
                ticket,
            },
        })
    }
}

impl<P: WorthProgram> Session<P> {
    #[inline]
    pub fn inspect_signed_merge<A: WorthAction<Basis = Latest> + WorthRow, R>(
        &self,
        plan: &SignedMergePlan<P, A>,
        inspect: impl FnOnce(&A, &WorldRead<'_, P>) -> Result<R, Error>,
    ) -> Result<(ApprovalReadiness, R), Error>
    where
        P: Declares<Action, A>,
    {
        let plan = &plan.state;
        let (ready, preview) = self.inner.inspect_signed(plan)?;
        ReadHead::inspect_preview(&self.inner.core, &preview, self.reader(), |v| {
            Ok((ready, inspect(&A::from_slots(&plan.slots)?, v)?))
        })
    }
    #[inline]
    pub fn prepare_signed_merge<A: WorthAction<Basis = Latest> + WorthRow, R>(
        &self,
        plan: &SignedMergePlan<P, A>,
        proof: Option<&FreshAuthProof>,
        inspect: impl FnOnce(&WorldRead<'_, P>) -> Result<R, Error>,
    ) -> Result<SignedMergePreparation<P, R>, Error>
    where
        P: Declares<Action, A>,
    {
        let plan = &plan.state;
        let preview = match self.inner.prepare_signed(plan, A::ACTION, proof)? {
            Ok(p) => p,
            Err(status) => return Ok(SignedMergePreparation::Answered(status)),
        };
        let answer = ReadHead::inspect_preview(&self.inner.core, &preview, self.reader(), inspect)?;
        Ok(SignedMergePreparation::Staged(
            StagedSignedMerge {
                program: PhantomData,
                preview: Box::new(preview),
                digest: plan.candidate.proposal().digest(),
                ticket: plan.ticket,
            },
            answer,
        ))
    }
    #[inline]
    pub fn publish_signed_merge(
        &self,
        staged: StagedSignedMerge<P>,
    ) -> Result<SignedMergeStatus, Error> {
        self.inner
            .publish_signed(*staged.preview, staged.ticket, staged.digest)
    }
    #[inline]
    pub fn signed_merge_status(
        &self,
        ticket: [u8; 32],
        expected: ApprovalDigest,
    ) -> Result<SignedMergeStatus, Error> {
        Ok(self
            .inner
            .lookup_signed(ticket, expected, worth_home::Home::signed_status)?
            .err()
            .unwrap_or(SignedMergeStatus::Unused))
    }
}

impl super::SessionCore {
    fn inspect_signed(
        &self,
        plan: &SignedPlanState,
    ) -> Result<(ApprovalReadiness, CommitPreview), Error> {
        if !plan.core.ptr_eq(&Arc::downgrade(&self.core))
            || self.current_branch()? != plan.candidate.proposal().subject().target()
        {
            return Err(MergePlanChanged.into());
        }
        let ready = self.approval_readiness(plan.candidate.proposal())?;
        let preview = plan.candidate.inspect(&self.core.rel, self.reader())?;
        Ok((ready, preview))
    }

    fn prepare_signed(
        &self,
        plan: &SignedPlanState,
        decl: worth_query_decl::lowering::ActionDecl,
        proof: Option<&FreshAuthProof>,
    ) -> Result<Result<CommitPreview, SignedMergeStatus>, Error> {
        let target = self.current_branch()?;
        if !plan.core.ptr_eq(&Arc::downgrade(&self.core))
            || self.reader() != plan.publisher
            || target != plan.candidate.proposal().subject().target()
        {
            return Err(MergePlanChanged.into());
        }
        let claim: worth_home::SignedClaim = match self.lookup_signed(
            plan.ticket,
            plan.candidate.proposal().digest(),
            worth_home::Home::claim_signed,
        )? {
            Ok(c) => c,
            Err(s) => return Ok(Err(s)),
        };
        // A joint challenge names the action subject explicitly. A branch-wide
        // proof alone suffices for some standalone actions.
        if decl.fresh_auth_policy().is_some()
            && !proof.is_some_and(|p| p.covers(worth_authz::GrantTarget::Entity(plan.subject)))
        {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::StepUpRequired(plan.subject, None),
            ));
        }
        let run = ActionRun::admit(
            &self.core,
            (target, self.reader()),
            (decl, plan.subject, plan.candidate.proposal().intent()),
            proof,
            Some(plan.candidate.proposal()),
            Repeat::Fresh,
        )?;
        let preview =
            plan.candidate
                .prepare(&self.core.rel, claim, proof, |tx| -> Result<_, Error> {
                    run.fence(tx, self.principal())?;
                    Ok(run.admission())
                })?;
        Ok(Ok(preview))
    }

    fn publish_signed(
        &self,
        preview: CommitPreview,
        ticket: [u8; 32],
        digest: ApprovalDigest,
    ) -> Result<SignedMergeStatus, Error> {
        self.core.require_open()?;
        let target = self.current_branch()?;
        match self
            .core
            .rel
            .publish_signed(target, self.reader(), preview)?
            .into_result()
        {
            Ok(_) => Ok(
                match self.lookup_signed(ticket, digest, worth_home::Home::signed_status) {
                    Ok(Err(SignedMergeStatus::Published(r))) if r.target == target => {
                        SignedMergeStatus::Published(r)
                    }
                    _ => SignedMergeStatus::Withheld,
                },
            ),
            Err(e @ worth_relational::Error::OutcomeUnknown(_)) => {
                Ok(SignedMergeStatus::Indeterminate(e.into()))
            }
            Err(e) => Err(e.into()),
        }
    }
    fn lookup_signed<T>(
        &self,
        ticket: [u8; 32],
        digest: ApprovalDigest,
        lookup: impl FnOnce(
            &worth_home::Home,
            crate::BranchId,
            worth_query_decl::EntityId,
            [u8; 32],
            ApprovalDigest,
        ) -> Result<SignedLookup<T>, worth_relational::Error>,
    ) -> Result<Result<T, SignedMergeStatus>, Error> {
        use SignedMergeStatus as Status;
        self.core.require_open()?;
        let target = self.current_branch()?;
        let Some(fenced) = self.core.try_open_view(target, self.reader(), None)? else {
            return Ok(Err(Status::Withheld));
        };
        let view = &fenced.view;
        self.core
            .release_after(worth_home::ReleaseFence::Review(&[view]), None, || {
                if !view.has_unrestricted_read_disclosure(true)?
                    || !view.allows_on_branch(Ability::Commit)?
                {
                    return Ok(Err(Status::Withheld));
                }
                Ok(Err(
                    match lookup(&self.core.rel, target, self.principal(), ticket, digest) {
                        Ok(SignedLookup::Available(c)) => return Ok(Ok(c)),
                        Ok(SignedLookup::Busy) => Status::InFlight,
                        Ok(SignedLookup::Conflict) => Status::Conflict,
                        Ok(SignedLookup::Published(action, commit, stamp)) => {
                            let Some(decl) =
                                self.core.program.parts().actions.iter().find(|d| {
                                    d.name() == action.name && d.version() == action.version
                                })
                            else {
                                return Ok(Err(Status::Withheld));
                            };
                            if let Some(right) = decl.required_ability()
                                && !view.permits_acting(
                                    right,
                                    worth_authz::GrantTarget::Entity(action.subject),
                                )?
                            {
                                return Ok(Err(Status::Withheld));
                            }
                            Status::Published(SignedMergeReceipt {
                                target,
                                commit,
                                stamp,
                                digest,
                            })
                        }
                        Err(worth_relational::Error::ReleaseUnavailable) => Status::Withheld,
                        Err(e) => Status::Indeterminate(e.into()),
                    },
                ))
            })
    }
}
