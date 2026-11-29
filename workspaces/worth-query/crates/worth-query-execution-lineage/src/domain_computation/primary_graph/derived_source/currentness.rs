//! Reacquire through the same Native owner at a genuinely admitted selected pin.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::WorthQuerySourceCurrentnessFailure as Failure;
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    runtime::{
        DerivedRelationReadDenial as Denial, DerivedRelationReadShape, PinnedDerivedRelationScope,
        RelationalAppliedCandidateReadIdentity, RelationalPinnedRead,
        RelationalPinnedReadAdmissionDenial, RelationalRuntime, StructuralReadError,
        StructuralWalkDenialKind,
    },
    schema::DerivedRelationDenial as Definition,
};
impl DerivedSourceObservation {
    pub fn remains_equal(
        &self,
        runtime: &RelationalRuntime,
        execution: &ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
    ) -> Result<bool, Failure> {
        let pin = runtime
            .read_truth()
            .pin_read_capability(snapshot, &[], execution)
            .map_err(|stop| match stop {
                RelationalPinnedReadAdmissionDenial::Request(cause) => Failure::Execution(cause),
                _ => Failure::Unavailable,
            })?;
        let result = execution.run_native_with_checkpoint(|context| {
            self.remains_equal_at(&pin, execution, context, None)
        });
        match result {
            Ok((value, _)) => value,
            Err(stop) => Err(Failure::Execution(stop.into())),
        }
    }
    pub fn remains_equal_at(
        &self,
        pin: &RelationalPinnedRead,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        control: Option<&dyn Fn() -> Result<(), Cause>>,
    ) -> Result<bool, Failure> {
        self.remains_equal_on_pin(pin, pin.snapshot().into(), execution, context, control)
    }
    pub(crate) fn remains_equal_applied(
        &self,
        pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        control: Option<&dyn Fn() -> Result<(), Cause>>,
    ) -> Result<bool, Failure> {
        let origin = crate::domain_computation::primary_graph::projection_read_origin::ProjectionReadOriginRef::Applied(
            pin.candidate_identity().qualification(),
        );
        self.remains_equal_on_pin(pin, origin, execution, context, control)
    }

    fn remains_equal_on_pin<Phase>(
        &self,
        pin: &RelationalPinnedRead<Phase>,
        origin: crate::domain_computation::primary_graph::projection_read_origin::ProjectionReadOriginRef<'_>,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        control: Option<&dyn Fn() -> Result<(), Cause>>,
    ) -> Result<bool, Failure> {
        Self::checkpoint(context).map_err(Failure::Execution)?;
        if let Some(control) = control {
            control().map_err(Failure::Execution)?;
        }
        if self.source() == &origin {
            return Ok(true);
        }
        if self.source().runtime_instance_id() != origin.runtime_instance_id() {
            return Err(Failure::Unavailable);
        }
        let Some(current) = self.observe_on_pin(pin, execution, control)? else {
            return Ok(false);
        };
        same_data(self.native.data(), current.data(), || {
            Self::checkpoint(context).map_err(Failure::Execution)?;
            if let Some(control) = control {
                control().map_err(Failure::Execution)?;
            }
            Ok::<_, Failure>(())
        })
    }
    pub fn support_equal_between<A, B>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        left: &RelationalPinnedRead<A>,
        right: &RelationalPinnedRead<B>,
    ) -> Result<bool, Failure> {
        execution
            .run_native_with_checkpoint(|context| {
                let left = self.observe_on_pin(left, execution, None)?;
                let right = self.observe_on_pin(right, execution, None)?;
                match (left, right) {
                    (Some(left), Some(right)) => same_data(left.data(), right.data(), || {
                        Self::checkpoint(context).map_err(Failure::Execution)
                    }),
                    (None, None) => Ok(true),
                    _ => Ok(false),
                }
            })
            .map_err(|stop| Failure::Execution(stop.into()))?
            .0
    }

    fn observe_on_pin<Phase>(
        &self,
        pin: &RelationalPinnedRead<Phase>,
        execution: &ExecutionRequest<'_, '_>,
        control: Option<&dyn Fn() -> Result<(), Cause>>,
    ) -> Result<Option<PinnedDerivedRelationRead>, Failure> {
        let mut scope = PinnedDerivedRelationScope::new(
            &self.definition,
            self.key.root(),
            DerivedRelationReadShape::Adjacency {
                reverse: self.key.direction()
                    == worth_foundational::facade::RelationDirection::Reverse,
            },
        );
        if let Some(control) = control {
            scope = scope.with_control(control);
        }
        match pin.read_derived_source(execution, scope) {
            Ok(body) => Ok(Some(body)),
            Err(stop) => match stop.kind {
                Denial::Request(cause) => Err(Failure::Execution(cause)),
                Denial::Definition(Definition::WorkBudgetExceeded)
                    | Denial::Structural(StructuralWalkDenialKind::Read(StructuralReadError::WorkBudgetExceeded)) => Err(Failure::WorkBudgetExceeded),
                Denial::Structural(StructuralWalkDenialKind::Read(_)) | Denial::Definition(_) => Ok(None),
                Denial::Structural(StructuralWalkDenialKind::Interrupted(stop)) => Err(Failure::Execution(match stop { worth_relational::facade::runtime::CustomInvariantInterruption::Cancelled => Cause::Cancelled, worth_relational::facade::runtime::CustomInvariantInterruption::DeadlineElapsed => Cause::DeadlineElapsed })),
                Denial::Structural(StructuralWalkDenialKind::MemoryBudgetExceeded) => Err(Failure::Unavailable),
                Denial::Structural(StructuralWalkDenialKind::MemoryAdmission(stop)) => Err(Failure::Execution(Cause::from(worth_execution::WorkCeilingDenial::Admission(worth_execution::LeaseDenial::MemoryExhausted(stop))))),
            },
        }
    }
}
