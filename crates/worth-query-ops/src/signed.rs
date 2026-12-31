//! Joint signed-merge plan, staged preview, and persistent ticket handles.

use std::marker::PhantomData;

use worth_query_decl::{WorthAction, WorthProgram, WorthRow};
use worth_query_host::{ApprovalDigest, ApprovalProposal, Session};
use worth_query_runtime::{
    RuntimeSessionOps, SignedMergeStatus, SignedPlanState, StagedSignedState,
};

/// An immutable joint merge + action candidate awaiting reviewer votes.
#[must_use]
pub struct SignedMergePlan<
    P: WorthProgram,
    A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow,
> {
    pub(crate) state: SignedPlanState,
    proposal: ApprovalProposal,
    types: PhantomData<fn(P, A) -> (P, A)>,
}

impl<P: WorthProgram, A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow>
    SignedMergePlan<P, A>
{
    pub(crate) fn from_state(state: SignedPlanState) -> Self {
        let proposal = <Session<P> as RuntimeSessionOps<P>>::runtime_wrap_proposal(
            state.candidate.proposal().clone(),
        );
        Self {
            state,
            proposal,
            types: PhantomData,
        }
    }

    pub fn proposal(&self) -> &ApprovalProposal {
        &self.proposal
    }

    pub fn digest(&self) -> ApprovalDigest {
        self.state.candidate.proposal().digest()
    }

    pub fn ticket(&self) -> [u8; 32] {
        self.state.ticket
    }
}

/// An inspected, staged signed merge ready for single-shot publication.
#[must_use]
pub struct StagedSignedMerge<P: WorthProgram> {
    pub(crate) state: StagedSignedState,
    program: PhantomData<fn(P) -> P>,
}

impl<P: WorthProgram> StagedSignedMerge<P> {
    pub(crate) fn from_state(state: StagedSignedState) -> Self {
        Self {
            state,
            program: PhantomData,
        }
    }
}

/// Result of preparing a [`SignedMergePlan`].
pub enum SignedMergePreparation<P: WorthProgram, R> {
    Staged(StagedSignedMerge<P>, R),
    Answered(SignedMergeStatus),
}
