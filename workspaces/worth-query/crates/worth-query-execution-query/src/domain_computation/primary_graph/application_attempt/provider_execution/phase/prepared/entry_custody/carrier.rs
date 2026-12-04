//! Closed correspondence to each existing typed program's actual admission.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::effect_program::WorthQueryCommitEntryRefusal;
use worth_query_execution_attempt::facade::primary_graph::application_attempt::governance_materialization::{
    GovernanceLifecycleKind, GovernanceLifecycleProgram,
};
use worth_query_execution_attempt::facade::ports::{
    CompleteReadSetInternalPort as _, EffectProgramInternalPort as _,
};
mod sealed {
    pub trait Sealed {}
}

/// A foreign committed receipt cannot become this carrier's refusal.
pub trait CommitCarrier<Schema>: sealed::Sealed {
    type Operation;
    type Input;
    type Scope;
    type Refusal;
    fn refuse(self, refusal: WorthQueryCommitEntryRefusal) -> Self::Refusal;
    fn admission(
        &self,
    ) -> &WorthQueryAdmittedApplicationOperation<Schema, Self::Operation, Self::Input, Self::Scope>;
}

impl<S, O, I, E> sealed::Sealed for WorthQueryApplicationEffectProgram<S, O, I, E> {}
impl<S, O, I, E> CommitCarrier<S> for WorthQueryApplicationEffectProgram<S, O, I, E> {
    type Operation = O;
    type Input = I;
    type Scope = E;
    type Refusal = WorthQueryApplicationCommitOutcome;
    fn refuse(self, refusal: WorthQueryCommitEntryRefusal) -> Self::Refusal {
        refusal.into_outcome()
    }
    fn admission(&self) -> &WorthQueryAdmittedApplicationOperation<S, O, I, E> {
        &self.read_set().admission()
    }
}

impl<K: GovernanceLifecycleKind, S, O, I, E> sealed::Sealed
    for GovernanceLifecycleProgram<K, S, O, I, E>
{
}
impl<K: GovernanceLifecycleKind, S, O, I, E> CommitCarrier<S>
    for GovernanceLifecycleProgram<K, S, O, I, E>
{
    type Operation = O;
    type Input = I;
    type Scope = E;
    type Refusal = K::Outcome;

    fn admission(&self) -> &WorthQueryAdmittedApplicationOperation<S, O, I, E> {
        self.governance_admission()
    }

    fn refuse(self, refusal: WorthQueryCommitEntryRefusal) -> Self::Refusal {
        let (_, binding) = self.into_governance_commit_parts();
        K::outcome(refusal.into_outcome(), binding)
    }
}
