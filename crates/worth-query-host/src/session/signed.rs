//! Review and vote on one immutable candidate. Only preparation takes the key.
use super::{MergeReview, RefTransaction, Session};
use crate::{
    home::Core,
    lifecycle::FrontDoorOp,
    read::{PinnedSnapshot, PreviewSnapshot},
    write::{self, ActionRun, Draft, Run},
    Ability, ApprovalDigest, ApprovalProposal, ApprovalReadiness, BranchId, CommitId, EntityId,
    Error, FreshAuthProof, Stamp, TransactionKind,
};
use std::{
    marker::PhantomData,
    sync::{Arc, Weak},
};
use worth_home::{CommitPreview, SignedClaim, SignedLookup};
use worth_query_decl::{Action, Declares, WorthAction, WorthProgram, WorthRow};
use worth_relational::{Error::MergePlanChanged, Reader};
use worth_value::{encode_column, Value};

#[must_use]
pub struct SignedMergePlan<P: WorthProgram, A: WorthAction + WorthRow> {
    core: Weak<Core>,
    publisher: Reader,
    plan: worth_home::SignedPlan,
    slots: Vec<Option<Value>>,
    subject: EntityId,
    ticket: [u8; 32],
    types: PhantomData<fn(P, A) -> (P, A)>,
}

impl<P: WorthProgram, A: WorthAction + WorthRow> SignedMergePlan<P, A> {
    pub fn proposal(&self) -> &ApprovalProposal {
        self.plan.proposal()
    }
    pub fn digest(&self) -> ApprovalDigest {
        self.proposal().digest()
    }
    pub fn ticket(&self) -> [u8; 32] {
        self.ticket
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
    pub fn plan_signed_merge<A: WorthAction + WorthRow>(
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
        if self.door.proof.is_some()
            || self.door.intent.source_pinned
            || write::sends_effects(&decl)
        {
            return Err(Error::unsupported(
                decl.name(),
                "requires an exact review, local action, unbounded key and no proof at planning",
            ));
        }
        let session = self.door.session;
        let choices = reviewed.resolutions();
        let (_, source, _) = choices.binding.branches()?;
        if !Arc::ptr_eq(&reviewed.bound(&choices)?, &session.core)
            || !reviewed.conflicts().is_empty()
            || session.branch()? != self.target
        {
            return Err(MergePlanChanged.into());
        }
        self.door.require(self.target, Ability::Merge)?;
        self.door.require(source, Ability::Enter)?;
        self.enter()?;
        self.validate(source, &choices)?;
        if reviewed.up_to_date() {
            return Err(Error::NoMergeContribution);
        }
        let slots = input.into_slots()?;
        let action = session.bind_action(decl, subject, encode_column(&slots)?.as_bytes())?;
        let plan = self.refs.plan_signed(
            reviewed.proposal(),
            &self.door.intent,
            action,
            ticket,
            |tx, view| -> Result<(), Error> {
                if let Some(right) = decl.required_ability() {
                    if !tx.permits(right, subject)? {
                        return Err(Error::ReleaseUnavailable);
                    }
                    tx.require(right, subject);
                }
                tx.bind_action_subject(subject)?;
                let (_, log) = write::write_in(&session.core, (tx, view), Some(&decl), |d| {
                    draft(d, &A::from_slots(&slots)?)
                })?;
                write::note(&session.core, tx, session.principal(), log.summary)?;
                Ok(())
            },
        )?;
        Ok(SignedMergePlan {
            core: Arc::downgrade(&session.core),
            publisher: session.reader(),
            plan,
            slots,
            subject,
            ticket,
            types: PhantomData,
        })
    }
}

impl<P: WorthProgram> Session<P> {
    fn lend_signed<R>(
        &self,
        preview: &CommitPreview,
        inspect: impl FnOnce(&PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let reader = self.reader();
        let view = self.core.preview_view(preview, reader)?;
        let snapshot =
            PinnedSnapshot::previewed((&self.core, preview.blobs().clone()), view, reader);
        let answer = inspect(&PreviewSnapshot::lend(&snapshot));
        snapshot.release_preview(preview, None, answer)
    }
    pub fn inspect_signed_merge<A: WorthAction + WorthRow, R>(
        &self,
        plan: &SignedMergePlan<P, A>,
        inspect: impl FnOnce(&A, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<(ApprovalReadiness, R), Error>
    where
        P: Declares<Action, A>,
    {
        if !plan.core.ptr_eq(&Arc::downgrade(&self.core))
            || self.branch()? != plan.proposal().subject().target()
        {
            return Err(MergePlanChanged.into());
        }
        let ready = self.approval_readiness(plan.proposal())?;
        let preview = plan.plan.inspect(&self.core.rel, self.reader())?;
        self.lend_signed(&preview, |v| {
            Ok((ready, inspect(&A::from_slots(&plan.slots)?, v)?))
        })
    }
    pub fn prepare_signed_merge<A: WorthAction + WorthRow, R>(
        &self,
        plan: &SignedMergePlan<P, A>,
        proof: Option<&FreshAuthProof>,
        inspect: impl FnOnce(&PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<SignedMergePreparation<P, R>, Error>
    where
        P: Declares<Action, A>,
    {
        let target = self.branch()?;
        if !plan.core.ptr_eq(&Arc::downgrade(&self.core))
            || self.reader() != plan.publisher
            || target != plan.proposal().subject().target()
        {
            return Err(MergePlanChanged.into());
        }
        let claim = match self.lookup_signed(plan.ticket, plan.digest(), true)? {
            Ok(c) => c,
            Err(s) => return Ok(SignedMergePreparation::Answered(s)),
        };
        // A joint challenge names the action subject explicitly. A branch-wide
        // proof alone suffices for some standalone actions.
        if A::ACTION.fresh_auth_policy().is_some()
            && !proof.is_some_and(|p| p.covers(worth_authz::GrantTarget::Entity(plan.subject)))
        {
            return Err(Error::StepUpRequired(plan.subject));
        }
        let run = ActionRun::admit(
            &self.core,
            (target, self.reader()),
            (A::ACTION, plan.subject, plan.proposal().intent()),
            proof,
            Some(plan.proposal()),
            Run::Fresh,
        )?;
        let preview =
            plan.plan
                .prepare(&self.core.rel, claim, proof, |tx| -> Result<_, Error> {
                    run.fence(tx, self.principal())?;
                    Ok(run.admission)
                })?;
        let answer = self.lend_signed(&preview, inspect)?;
        Ok(SignedMergePreparation::Staged(
            StagedSignedMerge {
                preview: Box::new(preview),
                digest: plan.digest(),
                ticket: plan.ticket,
                program: PhantomData,
            },
            answer,
        ))
    }
    /// Consume the exact staged settlement. Reconcile lost answers by ticket.
    pub fn publish_signed_merge(
        &self,
        staged: StagedSignedMerge<P>,
    ) -> Result<SignedMergeStatus, Error> {
        self.core.admit(FrontDoorOp::Act)?;
        let target = self.branch()?;
        match self
            .core
            .rel
            .publish_signed(target, self.reader(), *staged.preview)?
            .into_result()
        {
            Ok(receipt) => {
                self.core
                    .announce((TransactionKind::Merge, self.principal()), target, &receipt);
                Ok(
                    match self.lookup_signed(staged.ticket, staged.digest, false) {
                        Ok(Err(SignedMergeStatus::Published(r))) if r.target == target => {
                            SignedMergeStatus::Published(r)
                        }
                        _ => SignedMergeStatus::Withheld,
                    },
                )
            }
            Err(e @ worth_relational::Error::OutcomeUnknown(_)) => {
                Ok(SignedMergeStatus::Indeterminate(e.into()))
            }
            Err(e) => Err(e.into()),
        }
    }
    pub fn signed_merge_status(
        &self,
        ticket: [u8; 32],
        expected: ApprovalDigest,
    ) -> Result<SignedMergeStatus, Error> {
        Ok(self
            .lookup_signed(ticket, expected, false)?
            .err()
            .unwrap_or(SignedMergeStatus::Unused))
    }
    fn lookup_signed(
        &self,
        ticket: [u8; 32],
        digest: ApprovalDigest,
        claim: bool,
    ) -> Result<Result<SignedClaim, SignedMergeStatus>, Error> {
        use SignedMergeStatus as Status;
        self.core.admit(FrontDoorOp::Read)?;
        let target = self.branch()?;
        let Some(fenced) = self.core.try_open_view(target, self.reader(), None)? else {
            return Ok(Err(Status::Withheld));
        };
        let view = &fenced.view;
        self.core
            .release_after(worth_home::ReleaseFence::Review(view), None, || {
                if !view.has_unrestricted_read_disclosure(true)?
                    || !view.allows_on_branch(Ability::Commit)?
                {
                    return Ok(Err(Status::Withheld));
                }
                Ok(Err(
                    match self.core.rel.signed_lookup(
                        target,
                        self.principal(),
                        ticket,
                        digest,
                        claim,
                    ) {
                        Ok(SignedLookup::Available(Some(c))) => return Ok(Ok(c)),
                        Ok(SignedLookup::Available(None)) => Status::Unused,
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
                                && !view.permits(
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
