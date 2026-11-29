//! Completed exact-Arc comparisons live only in one selected-pin verification extent.
use super::{
    aggregate_observation::AggregateObservation, source_read_memo::SourceReadMemoBudget,
    structural_walk::StructuralWalkObservation,
};
use crate::domain_computation::primary_graph::application_attempt::WorthQuerySourceCurrentnessFailure as Failure;
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_relational::facade::runtime::{RelationalPinnedRead, RelationalRuntime};
use worth_relational::facade::{
    snapshots::SnapshotHandle, transactions::RelationalExecutionDenialCause as Cause,
};

pub struct SourceReadVerification<'runtime> {
    runtime: &'runtime RelationalRuntime,
    pin: image::VerificationImage<'runtime>,
    completed: BTreeMap<usize, (Arc<StructuralWalkObservation>, bool)>,
    derived: BTreeMap<usize, (Arc<super::derived_source::DerivedSourceObservation>, bool)>,
    aggregates: BTreeMap<usize, (Arc<AggregateObservation>, bool)>,
    derived_aggregates: BTreeMap<
        usize,
        (
            Arc<AggregateObservation<worth_relational::facade::schema::NativeMemberKey>>,
            bool,
        ),
    >,
    memo_budget: SourceReadMemoBudget,
}
pub mod components;
pub mod derived;
pub mod image;
impl<'runtime> SourceReadVerification<'runtime> {
    pub fn open(
        runtime: &'runtime RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
    ) -> Result<Self, Failure> {
        let result = execution.run_native_with_checkpoint(|context| {
            StructuralWalkObservation::checkpoint(context).map_err(Failure::Execution)?;
            runtime.read_truth().pin_read_capability(snapshot, &[], execution)
                .map_err(|stop| match stop {
                    worth_relational::facade::runtime::RelationalPinnedReadAdmissionDenial::Request(stop) => Failure::Execution(stop),
                    _ => Failure::Unavailable,
                })
        });
        let pin = match result {
            Ok((value, _)) => value?,
            Err(stop) => return Err(Failure::Execution(stop.into())),
        };
        Ok(Self::from_image(
            runtime,
            image::VerificationImage::Committed(pin),
        ))
    }
    pub fn open_applied(
        runtime: &'runtime RelationalRuntime,
        snapshot: &'runtime SnapshotHandle,
        candidate: &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
    ) -> Self {
        Self::from_image(
            runtime,
            image::VerificationImage::Applied {
                pin: candidate.clone(),
                authorization: snapshot,
            },
        )
    }
    fn from_image(
        runtime: &'runtime RelationalRuntime,
        pin: image::VerificationImage<'runtime>,
    ) -> Self {
        Self {
            runtime,
            pin,
            completed: BTreeMap::new(),
            derived: BTreeMap::new(),
            aggregates: BTreeMap::new(),
            derived_aggregates: BTreeMap::new(),
            memo_budget: SourceReadMemoBudget::default(),
        }
    }

    pub fn answers_image(&self, runtime: &RelationalRuntime, snapshot: &SnapshotHandle) -> bool {
        std::ptr::eq(self.runtime, runtime)
            && matches!(&self.pin, image::VerificationImage::Committed(pin) if pin.snapshot() == snapshot)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "Addresses serve live allocation lookup and custody; canonical order uses declared identity"
    )]
    pub fn check_walk(
        &mut self,
        body: &Arc<StructuralWalkObservation>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        control: Option<&dyn Fn() -> Result<(), Cause>>,
    ) -> Result<bool, Failure> {
        let result = execution.run_native_with_checkpoint(|context| {
            StructuralWalkObservation::checkpoint(context).map_err(Failure::Execution)?;
            if let Some(control) = control {
                control().map_err(Failure::Execution)?;
            }
            let address = Arc::as_ptr(body) as usize;
            let equal = if let Some((original, equal)) = self.completed.get(&address) {
                if !Arc::ptr_eq(original, body) {
                    return Err(Failure::Unavailable);
                }
                *equal
            } else {
                let equal = match &self.pin {
                    image::VerificationImage::Committed(pin) => {
                        body.remains_equal_at(pin, execution, context, control)
                    }
                    image::VerificationImage::Applied { pin, .. } => body.remains_equal_on_pin(
                        pin,
                        self.pin.origin(),
                        execution,
                        context,
                        control,
                    ),
                }?;
                self.memo_budget
                    .insert(
                        &mut self.completed,
                        address,
                        (Arc::clone(body), equal),
                        execution,
                        context.has_accounting(),
                    )
                    .map_err(Failure::Execution)?;
                equal
            };
            StructuralWalkObservation::checkpoint(context).map_err(Failure::Execution)?;
            if let Some(control) = control {
                control().map_err(Failure::Execution)?;
            }
            Ok(equal)
        });
        match result {
            Ok((value, _)) => value,
            Err(stop) => Err(Failure::Execution(stop.into())),
        }
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "Addresses serve live allocation lookup and custody; canonical order uses declared identity"
    )]
    pub fn check_aggregate(
        &mut self,
        body: &Arc<AggregateObservation>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        control: Option<&dyn Fn() -> Result<(), Cause>>,
    ) -> Result<bool, Failure> {
        let result = execution.run_native_with_checkpoint(|context| {
            AggregateObservation::checkpoint(context).map_err(Failure::Execution)?;
            if let Some(control) = control {
                control().map_err(Failure::Execution)?;
            }
            let address = Arc::as_ptr(body) as usize;
            let equal = if let Some((original, equal)) = self.aggregates.get(&address) {
                if !Arc::ptr_eq(original, body) {
                    return Err(Failure::Unavailable);
                }
                *equal
            } else {
                let equal = match &self.pin {
                    image::VerificationImage::Committed(pin) => {
                        body.remains_equal_at(pin, execution, context, control)
                    }
                    image::VerificationImage::Applied { pin, .. } => body.remains_equal_on_pin(
                        pin,
                        self.pin.origin(),
                        execution,
                        context,
                        control,
                    ),
                }?;

                self.memo_budget
                    .insert(
                        &mut self.aggregates,
                        address,
                        (Arc::clone(body), equal),
                        execution,
                        context.has_accounting(),
                    )
                    .map_err(Failure::Execution)?;
                equal
            };
            AggregateObservation::checkpoint(context).map_err(Failure::Execution)?;
            if let Some(control) = control {
                control().map_err(Failure::Execution)?;
            }
            Ok(equal)
        });
        match result {
            Ok((value, _)) => value,
            Err(stop) => Err(Failure::Execution(stop.into())),
        }
    }
}
