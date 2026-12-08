use worth_relational::facade::mvcc::CompanionPreflightStop;
pub mod comparison;
use super::{
    effect_support::CoupledImages, image::FactReadImage, FactMovement,
    WorthQueryApplicationObservedFact,
};
use worth_execution::ExecutionRequest;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial as Denial;
use WorthQuerySourceCurrentnessFailure as Failure;

pub(super) enum Comparison<'a> {
    SourceCurrentness,
    DecisionEquality,
    Coupled(&'a CoupledImages<'a>),
}

pub(super) enum Stop {
    Observation(Failure),
    Support(Denial),
}

impl From<Failure> for Stop {
    fn from(cause: Failure) -> Self {
        Self::Observation(cause)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQuerySourceCurrentnessFailure {
    /// The fact's own recorded bound refuses the comparison.
    WorkBudgetExceeded,
    Execution(worth_relational::facade::transactions::RelationalExecutionDenialCause),
    Unavailable,
    ManagedIndex(crate::domain_computation::primary_graph::application_query::managed_index::WorthQueryManagedIndexWorkDenial),
    OutputObservation(worth_query_execution_contracts::facade::ConsumedOutputVerificationStop),
}

pub(crate) fn attempt_failure(
    denial: worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial,
) -> Failure {
    use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind as Kind;
    use worth_relational::facade::transactions::RelationalExecutionDenialCause as Cause;
    if let Some(cause) = denial.relational_execution_cause() {
        return Failure::Execution(cause);
    }
    match denial.kind() {
        Kind::DecisionFactBudgetExceeded => Failure::WorkBudgetExceeded,
        Kind::Cancelled => Failure::Execution(Cause::Cancelled),
        Kind::DeadlineExceeded => Failure::Execution(Cause::DeadlineElapsed),
        _ => Failure::Unavailable,
    }
}

impl WorthQueryApplicationObservedFact {
    pub(super) fn reobserve(
        &self,
        image: &FactReadImage<'_>,
        execution: &ExecutionRequest<'_, '_>,
        comparison: Comparison<'_>,
    ) -> Result<bool, Failure> {
        self.compare_observation(image, execution, comparison)
            .map_err(|stop| match stop {
                Stop::Observation(cause) => cause,
                Stop::Support(cause) => attempt_failure(cause),
            })
    }

    pub fn comparison(
        &self,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    ) -> Result<bool, WorthQuerySourceCurrentnessFailure> {
        self.comparison_in_image(runtime, execution, snapshot, None)
    }
    pub fn comparison_in_image(
        &self,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
        applied: Option<
            &worth_relational::facade::runtime::RelationalPinnedRead<
                worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
            >,
        >,
    ) -> Result<bool, WorthQuerySourceCurrentnessFailure> {
        self.reobserve(
            &super::image::FactReadImage {
                runtime,
                before: snapshot,
                applied,
            },
            execution,
            Comparison::SourceCurrentness,
        )
    }

    /// The extent retains actual bodies and its one admitted pin. It cannot
    /// answer for another runtime/image or omit an original control poll.
    pub fn source_currentness_with<'runtime>(
        &self,
        runtime: &'runtime worth_relational::facade::runtime::RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
        reads: &mut Option<
            crate::domain_computation::primary_graph::source_read_verification::SourceReadVerification<
                'runtime,
            >,
        >,
        control: Option<
            &dyn Fn() -> Result<
                (),
                worth_relational::facade::transactions::RelationalExecutionDenialCause,
            >,
        >,
    ) -> Result<Result<FactMovement, WorthQuerySourceCurrentnessFailure>, CompanionPreflightStop>
    {
        if let Some(control) = control {
            control().map_err(CompanionPreflightStop::Execution)?;
        }
        if !matches!(
            self,
            Self::ComponentSelection { .. }
                | Self::Aggregate { .. }
                | Self::StructuralWalk { .. }
                | Self::DerivedSource { .. }
        ) {
            return self.source_currentness_in(runtime, execution, snapshot);
        }
        check_request(execution)?;
        super::super::super::fact_verification_observation::source_currentness();
        if reads.is_none() {
            match crate::domain_computation::primary_graph::source_read_verification::SourceReadVerification::open(runtime, execution, snapshot) {
                Ok(value) => *reads = Some(value),
                Err(stop) => return comparison_result(Err(stop)),
            }
        }
        let reads = reads
            .as_mut()
            .expect("the extent admitted its selected image");
        if !reads.answers_image(runtime, snapshot) {
            return Ok(Err(WorthQuerySourceCurrentnessFailure::Unavailable));
        }
        comparison_result(match self {
            Self::ComponentSelection { observation } => {
                reads.check_component(observation, execution, control)
            }
            Self::Aggregate { observation } => {
                reads.check_aggregate(observation, execution, control)
            }
            Self::DerivedSource { observation } => {
                reads.check_derived(observation, execution, control)
            }
            Self::StructuralWalk { observation } => {
                reads.check_walk(observation, execution, control)
            }
            _ => unreachable!("other facts were handled before the read extent"),
        })
    }

    /// Compare at the genuine selected snapshot under the original execution request.
    pub fn source_currentness_in(
        &self,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    ) -> Result<Result<FactMovement, WorthQuerySourceCurrentnessFailure>, CompanionPreflightStop>
    {
        check_request(execution)?;
        super::super::super::fact_verification_observation::source_currentness();
        if matches!(self, Self::ManagedIndexSource { observation } if observation.key().previous_output)
        {
            return comparison_result(Ok(true));
        }
        if let Self::ManagedIndexSource { observation } = self
            && observation.key().applied_prefix
            && let Err(cause) = observation.position_applied_root(runtime, execution, snapshot)
        {
            use worth_relational::facade::runtime::{
                DerivedRelationReadDenial, ManagedIndexSourcePreparationDenial as Managed,
            };
            return comparison_result(Err(match cause {
                Managed::Source(DerivedRelationReadDenial::Request(cause)) => {
                    Failure::Execution(cause)
                }
                _ => Failure::Unavailable,
            }));
        }
        comparison_result(self.comparison(runtime, execution, snapshot))
    }
}
fn comparison_result(
    result: Result<bool, WorthQuerySourceCurrentnessFailure>,
) -> Result<Result<FactMovement, WorthQuerySourceCurrentnessFailure>, CompanionPreflightStop> {
    match result {
        Ok(equal) => Ok(Ok(FactMovement::from_equal(equal))),
        Err(WorthQuerySourceCurrentnessFailure::Execution(cause)) => {
            Err(CompanionPreflightStop::Execution(cause))
        }
        Err(stop) => Ok(Err(stop)),
    }
}
fn check_request(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<(), CompanionPreflightStop> {
    if let Err(stop) = execution.consult() {
        if let worth_execution::WorkCeilingDenial::Stopped(stopped) = stop
            && let Ok(event) = worth_relational::facade::mvcc::RelationalInterruptionEvent::from_request_stop(
                stopped, worth_relational::facade::mvcc::RelationalInterruptionBoundary::ObservationAdmission,
            ) {
                return Err(CompanionPreflightStop::Interrupted(event));
            }
        return Err(CompanionPreflightStop::Execution(stop.into()));
    }
    Ok(())
}

mod court_doors_for_test;
