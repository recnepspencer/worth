//! Review and vote on one immutable candidate. Only preparation takes the key.
use super::{MergeReview, RefTransaction, Session};
use crate::{
    home::Core,
    read::{PinnedSnapshot, PreviewSnapshot},
    write::{self, ActionRun, Draft, Repeat},
    ApprovalDigest, ApprovalProposal, ApprovalReadiness, BranchId, CommitId, Error, FreshAuthProof,
    Stamp,
};
use std::{
    marker::PhantomData,
    sync::{Arc, Weak},
};
use worth_home::{CommitPreview, SignedLookup};
use worth_query_decl::{Ability, Action, Declares, EntityId, WorthAction, WorthProgram, WorthRow};
use worth_relational::{Error::MergePlanChanged, Reader};
use worth_value::{encode_column, Value};

#[must_use]
pub struct SignedMergePlan<
    P: WorthProgram,
    A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow,
> {
    inner: SignedCandidate,
    types: PhantomData<fn(P, A) -> (P, A)>,
}

struct SignedCandidate {
    core: Weak<Core>,
    publisher: Reader,
    candidate: worth_home::SignedPlan,
    slots: Vec<Option<Value>>,
    subject: EntityId,
    ticket: [u8; 32],
}

impl<P: WorthProgram, A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow>
    SignedMergePlan<P, A>
{
    pub fn proposal(&self) -> &ApprovalProposal {
        self.inner.candidate.proposal()
    }
    pub fn digest(&self) -> ApprovalDigest {
        self.proposal().digest()
    }
    pub fn ticket(&self) -> [u8; 32] {
        self.inner.ticket
    }
}

#[must_use]
pub struct StagedSignedMerge<P: WorthProgram> {
    preview: Box<CommitPreview>,
    digest: ApprovalDigest,
    ticket: [u8; 32],
    program: PhantomData<fn(P) -> P>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// v2-guard: plain-data
pub struct SignedMergeReceipt {
    pub target: BranchId,
    pub commit: CommitId,
    pub stamp: Stamp,
    pub digest: ApprovalDigest,
}

#[derive(Debug)]
pub enum SignedMergeStatus {
    Unused,
    InFlight,
    Published(SignedMergeReceipt),
    Conflict,
    Withheld,
    Indeterminate(Error),
}

pub enum SignedMergePreparation<P: WorthProgram, R> {
    Staged(StagedSignedMerge<P>, R),
    Answered(SignedMergeStatus),
}

impl<P: WorthProgram> RefTransaction<'_, P> {
    /// Bind the last exact-head review, edits, unbounded ticket and typed
    /// action. The closure runs once and must do no out-of-band work.
    pub fn plan_signed_merge<A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow>(
        self,
        reviewed: &MergeReview<P>,
        ticket: [u8; 32],
        subject: EntityId,
        input: A,
        draft: impl FnOnce(&mut Draft<'_, P, A>, &A) -> Result<(), Error>,
    ) -> Result<SignedMergePlan<P, A>, Error>
    where
        P: Declares<Action, A>,
    {
        let decl = A::ACTION;
        if decl.approval_case().is_some()
            || self.door.proof.is_some()
            || self.door.intent.source_pinned
            || write::sends_effects(&decl)
        {
            return Err(Error::unsupported(
                decl.name(),
                "requires an exact review, local action, unbounded key and no proof at planning",
            ));
        }
        let session = self.door.session;
        let source = reviewed.source()?;
        if !Arc::ptr_eq(&reviewed.core()?, &session.inner.core)
            || !reviewed.conflicts().is_empty()
            || !reviewed.derived_conflicts().is_empty()
            || session.branch()? != self.target
        {
            return Err(MergePlanChanged.into());
        }
        self.door.require(self.target, Ability::Merge)?;
        self.door.require(source, Ability::Enter)?;
        self.enter()?;
        let work = session.inner.core.review_work();
        self.validate(reviewed, &work)?;
        if reviewed.up_to_date() {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::NoMergeContribution,
            ));
        }
        let slots = input.into_slots()?;
        let action = session.bind_action(decl, subject, encode_column(&slots)?.as_bytes())?;
        let plan = self.refs.plan_signed(
            reviewed.proposal(),
            &self.door.intent,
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
                let (_, log) =
                    write::write_in(&session.inner.core, (tx, view), Some(&decl), |d| {
                        draft(d, &A::from_slots(&slots)?)
                    })?;
                write::note(&session.inner.core, tx, session.principal(), log.summary)?;
                Ok(())
            },
        )?;
        Ok(SignedMergePlan {
            inner: SignedCandidate {
                core: Arc::downgrade(&session.inner.core),
                publisher: session.reader(),
                candidate: plan,
                slots,
                subject,
                ticket,
            },
            types: PhantomData,
        })
    }
}

impl<P: WorthProgram> Session<P> {
    #[inline]
    pub fn inspect_signed_merge<A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow, R>(
        &self,
        plan: &SignedMergePlan<P, A>,
        inspect: impl FnOnce(&A, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<(ApprovalReadiness, R), Error>
    where
        P: Declares<Action, A>,
    {
        let (ready, preview) = self.inner.inspect_signed(&plan.inner)?;
        PinnedSnapshot::inspect_preview(&self.inner.core, &preview, self.reader(), |v| {
            Ok((ready, inspect(&A::from_slots(&plan.inner.slots)?, v)?))
        })
    }
    #[inline]
    pub fn prepare_signed_merge<A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow, R>(
        &self,
        plan: &SignedMergePlan<P, A>,
        proof: Option<&FreshAuthProof>,
        inspect: impl FnOnce(&PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<SignedMergePreparation<P, R>, Error>
    where
        P: Declares<Action, A>,
    {
        let preview = match self.inner.prepare_signed(&plan.inner, A::ACTION, proof)? {
            Ok(p) => p,
            Err(status) => return Ok(SignedMergePreparation::Answered(status)),
        };
        let answer =
            PinnedSnapshot::inspect_preview(&self.inner.core, &preview, self.reader(), inspect)?;
        Ok(SignedMergePreparation::Staged(
            StagedSignedMerge {
                preview: Box::new(preview),
                digest: plan.digest(),
                ticket: plan.ticket(),
                program: PhantomData,
            },
            answer,
        ))
    }
    /// Consume the exact staged settlement. Reconcile lost answers by ticket.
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
        plan: &SignedCandidate,
    ) -> Result<(ApprovalReadiness, CommitPreview), Error> {
        if !plan.core.ptr_eq(&Arc::downgrade(&self.core))
            || self.branch()? != plan.candidate.proposal().subject().target()
        {
            return Err(MergePlanChanged.into());
        }
        let ready = self.approval_readiness(plan.candidate.proposal())?;
        let preview = plan.candidate.inspect(&self.core.rel, self.reader())?;
        Ok((ready, preview))
    }

    fn prepare_signed(
        &self,
        plan: &SignedCandidate,
        decl: worth_query_decl::lowering::ActionDecl,
        proof: Option<&FreshAuthProof>,
    ) -> Result<Result<CommitPreview, SignedMergeStatus>, Error> {
        let target = self.branch()?;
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
                worth_query_runtime::ErrorInner::StepUpRequired(plan.subject),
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
                    Ok(run.admission)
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
        let target = self.branch()?;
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
        let target = self.branch()?;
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
