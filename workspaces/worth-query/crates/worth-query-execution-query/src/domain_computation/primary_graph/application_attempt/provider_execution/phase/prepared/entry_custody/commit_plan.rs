//! Commit options and the sealed choice of publication guards.

use super::*;
use crate::domain_computation::application_aftermath::ApplicationCommitCausality;
use crate::domain_computation::primary_graph::application_contribution::authored_edit::UnseenAuthoredEnvelope;
use crate::domain_computation::primary_graph::program_occurrence::WorthQueryPresentedProgram;
use crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination;
use worth_query_declaration::facade::application_program::{
    ApplicationProgramIdentity, ApplicationProgramRevision,
};
use worth_query_execution_attempt::facade::primary_graph::application_attempt::governance_materialization::{
    GovernanceLifecycleKind, GovernanceLifecycleProgram,
};

/// An allocation-free commit plan. Ordinary builders preserve the ordinary guards.
///
/// ```
/// use worth_query_execution_query::facade::primary_graph::application_attempt::{
///     CommitPlan, WorthQueryApplicationIdempotencyBinding,
/// };
///
/// fn plan<S>(idempotency: WorthQueryApplicationIdempotencyBinding) -> CommitPlan<'static, S> {
///     CommitPlan::ordinary(idempotency).retain_output_observation()
/// }
/// ```
///
/// ```compile_fail,E0624
/// use worth_query_execution_query::facade::primary_graph::application_attempt::{
///     CommitPlan, WorthQueryApplicationEffectProgram, WorthQueryApplicationIdempotencyBinding,
/// };
///
/// fn forge<S, O, I, E>(
///     program: WorthQueryApplicationEffectProgram<S, O, I, E>,
///     idempotency: WorthQueryApplicationIdempotencyBinding,
/// ) {
///     let _ = CommitPlan::lifecycle(program, idempotency);
/// }
/// ```
pub struct CommitPlan<'a, Schema> {
    idempotency: WorthQueryApplicationIdempotencyBinding,
    kind: CommitKind<'a, Schema>,
    pub(in super::super::super::super) advancement: Option<CommitAdvancement<'a>>,
}

enum CommitKind<'a, Schema> {
    Ordinary(OrdinaryCommit<'a, Schema>),
    Lifecycle(WorthQueryElevationCommitCurrentness),
}

struct OrdinaryCommit<'a, Schema> {
    lane: PublicationLane<'a, Schema>,
    causality: ApplicationCommitCausality,
    expected_head: Option<&'a worth_query_execution_contracts::facade::WorthQueryExpectedHead>,
    observation: OutputObservation,
    client: ClientObservation,
}

#[derive(Clone, Copy)]
pub(in super::super::super::super) struct CommitAdvancement<'a> {
    pub phase: &'a WorthQueryAdvancementPhase<'a>,
    pub execution: Option<worth_execution::ExecutionRequest<'a, 'a>>,
}

pub(super) enum PublicationLane<'a, Schema> {
    Direct,
    Conditional,
    ProgramAction(&'a WorthQueryPresentedProgram<'a>),
    OutputProducer(
        Option<(
            &'a ApplicationProgramIdentity,
            &'a ApplicationProgramRevision,
        )>,
    ),
    RequiredSource(&'a WorthQueryPresentedProgram<'a>),
    EditEnvelope {
        presented: &'a WorthQueryPresentedProgram<'a>,
        unseen: &'a UnseenAuthoredEnvelope<'a>,
        application: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    },
}

#[derive(Clone, Copy)]
enum OutputObservation {
    Discard,
    Retain,
}

#[derive(Clone, Copy)]
enum ClientObservation {
    Discard,
    Retain,
}

impl<'a, Schema> CommitPlan<'a, Schema> {
    pub fn ordinary(idempotency: WorthQueryApplicationIdempotencyBinding) -> Self {
        Self {
            idempotency,
            kind: CommitKind::Ordinary(OrdinaryCommit {
                lane: PublicationLane::Direct,
                causality: ApplicationCommitCausality::Ordinary,
                expected_head: None,
                observation: OutputObservation::Discard,
                client: ClientObservation::Discard,
            }),
            advancement: None,
        }
    }

    pub fn in_advancement(mut self, phase: &'a WorthQueryAdvancementPhase<'a>) -> Self {
        self.advancement = Some(CommitAdvancement {
            phase,
            execution: None,
        });
        self
    }

    pub fn within_request(
        mut self,
        phase: &'a WorthQueryAdvancementPhase<'a>,
        execution: &worth_execution::ExecutionRequest<'a, 'a>,
    ) -> Self {
        self.advancement = Some(CommitAdvancement {
            phase,
            execution: Some(*execution),
        });
        self
    }

    pub fn causality(mut self, causality: ApplicationCommitCausality) -> Self {
        if let CommitKind::Ordinary(ordinary) = &mut self.kind {
            ordinary.causality = causality;
        }
        self
    }

    pub fn at_expected_head(
        mut self,
        expected: &'a worth_query_execution_contracts::facade::WorthQueryExpectedHead,
    ) -> Self {
        if let CommitKind::Ordinary(ordinary) = &mut self.kind {
            ordinary.expected_head = Some(expected);
        }
        self
    }

    pub fn retain_output_observation(mut self) -> Self {
        if let CommitKind::Ordinary(ordinary) = &mut self.kind {
            ordinary.observation = OutputObservation::Retain;
        }
        self
    }

    pub fn retain_client_observation(mut self) -> Self {
        if let CommitKind::Ordinary(ordinary) = &mut self.kind {
            ordinary.client = ClientObservation::Retain;
        }
        self
    }

    pub fn for_program_action(self, presented: &'a WorthQueryPresentedProgram<'a>) -> Self {
        self.with_lane(PublicationLane::ProgramAction(presented))
    }

    pub fn for_output_producer(
        self,
        selection: Option<(
            &'a ApplicationProgramIdentity,
            &'a ApplicationProgramRevision,
        )>,
    ) -> Self {
        self.with_lane(PublicationLane::OutputProducer(selection))
    }

    pub fn for_required_source(self, presented: &'a WorthQueryPresentedProgram<'a>) -> Self {
        self.with_lane(PublicationLane::RequiredSource(presented))
    }

    pub fn in_edit_envelope(
        self,
        presented: &'a WorthQueryPresentedProgram<'a>,
        unseen: &'a UnseenAuthoredEnvelope<'a>,
        application: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> Self {
        let plan = self.with_lane(PublicationLane::EditEnvelope {
            presented,
            unseen,
            application,
        });
        match unseen.expected_head.as_ref() {
            Some(expected) => plan.at_expected_head(expected),
            None => plan,
        }
    }

    pub fn for_conditional_operation(self) -> Self {
        self.with_lane(PublicationLane::Conditional)
    }

    fn with_lane(mut self, lane: PublicationLane<'a, Schema>) -> Self {
        if let CommitKind::Ordinary(ordinary) = &mut self.kind {
            ordinary.lane = lane;
        }
        self
    }

    // Consuming the sealed program ties the declared currentness to the exact
    // effect program passed into the shared pipeline by settle_lifecycle.
    fn lifecycle<K: GovernanceLifecycleKind, O, I, E>(
        program: GovernanceLifecycleProgram<K, Schema, O, I, E>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> (
        Self,
        WorthQueryApplicationEffectProgram<Schema, O, I, E>,
        K::Binding,
    ) {
        let (program, binding) = program.into_governance_commit_parts();
        (
            Self {
                idempotency,
                kind: CommitKind::Lifecycle(K::currentness(&binding)),
                advancement: None,
            },
            program,
            binding,
        )
    }
}

impl<'a, Schema> PublicationLane<'a, Schema> {
    pub(super) fn check_envelope_prefix<O, I, E>(
        &self,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        program: &WorthQueryApplicationEffectProgram<Schema, O, I, E>,
    ) -> Result<(), WorthQueryApplicationCommitOutcome> {
        use crate::domain_computation::primary_graph::application_attempt::effect_program::candidate_planning::EffectProgramCandidatePlanningExt as _;
        if let Self::EditEnvelope {
            unseen,
            application: installed,
            ..
        } = self
            && (!std::ptr::eq(*installed, application)
                || !program.is_admitted_envelope_prefix(unseen, idempotency))
        {
            return Err(WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::idempotency_intent_drift(),
            ));
        }
        Ok(())
    }

    pub(super) fn coordination(
        &self,
    ) -> Option<&'a WorthQueryApplicationBranchCommitCoordination<'a>> {
        match self {
            Self::EditEnvelope { unseen, .. } => Some(unseen.coordination),
            _ => None,
        }
    }
}

impl<Schema: ApplicationSchema, K: GovernanceLifecycleKind, Operation, Input, Scope>
    CurrentCommitProgram<
        '_,
        '_,
        '_,
        Schema,
        GovernanceLifecycleProgram<K, Schema, Operation, Input, Scope>,
    >
{
    pub(super) fn settle_lifecycle(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        direct_denial: Option<WorthQueryApplicationCommitDenial>,
    ) -> K::Outcome
    where
        Operation: 'static,
        Input: Clone + Send + Sync + 'static,
    {
        let Self {
            application,
            program,
            phase,
        } = self;
        let (plan, program, binding) = CommitPlan::lifecycle(program, idempotency);
        CurrentCommitProgram {
            application,
            program,
            phase,
        }
        .settle_exact_lifecycle(execution, plan, direct_denial, |outcome| {
            K::outcome(outcome, binding)
        })
    }
}

mod lowering;
