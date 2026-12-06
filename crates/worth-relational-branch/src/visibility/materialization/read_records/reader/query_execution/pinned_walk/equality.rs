//! Rewalk another admitted pin and compare exact ordered facts.
use super::{
    complete, PinnedStructuralWalk, PinnedStructuralWalkDenialKind as Denial,
    PinnedStructuralWalkScope, WalkRoots,
};
use crate::execution::RelationalExecutionDenialCause as Cause;
use crate::visibility::materialization::read_records::{
    projection::pinned::PinnedProjectionSource,
    read_request::{self, RelationalReadDenial},
};
use worth_execution::{ExecutionRequest, MapKernelContext};

impl PinnedStructuralWalk {
    /// Verify the original canonical scope on another exact pin. A missing
    /// root or kind is a change. Request and storage failures remain refusals.
    pub fn remains_equal_on_pin<'pin>(
        &self,
        other: impl Into<PinnedProjectionSource<'pin>>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<bool, RelationalReadDenial> {
        self.compare_on_pin(other.into(), request, None)
    }

    /// Add the caller's refusal checkpoint to traversing and comparing.
    pub fn remains_equal_on_pin_with_control<'pin>(
        &self,
        other: impl Into<PinnedProjectionSource<'pin>>,
        request: &ExecutionRequest<'_, '_>,
        control: &dyn Fn() -> Result<(), Cause>,
    ) -> Result<bool, RelationalReadDenial> {
        self.compare_on_pin(other.into(), request, Some(control))
    }

    fn compare_on_pin(
        &self,
        other: PinnedProjectionSource<'_>,
        request: &ExecutionRequest<'_, '_>,
        control: Option<&dyn Fn() -> Result<(), Cause>>,
    ) -> Result<bool, RelationalReadDenial> {
        let (answer, _) = request
            .run_native_with_checkpoint(|context| {
                let mut poll = || comparison_checkpoint(context, control);
                poll()?;
                if self.runtime_identity != other.runtime_identity {
                    return Ok(false);
                }
                let scope = PinnedStructuralWalkScope {
                    roots: WalkRoots::Canonical(&self.visits[..self.root_count]),
                    entity_kind: self.entity_kind,
                    relation_kind: self.relation_kind,
                    direction: self.direction,
                    maximum_work: None,
                    budget: None,
                    control,
                    endpoint_filter: None,
                    #[cfg(test)]
                    observer: None,
                };
                let current = match complete::complete(request, scope, other) {
                    Ok(current) => current,
                    Err(stop) => {
                        return match stop.kind {
                            Denial::Read(cause) => Err(cause.into()),
                            Denial::EndpointUnavailable
                            | Denial::WrongEntityKind
                            | Denial::KindUnavailable => Ok(false),
                            Denial::WorkLimitExceeded | Denial::DistanceOverflow => {
                                Err(RelationalReadDenial::StructuralWalkLimit)
                            }
                        }
                    }
                };
                self.same_facts_with_poll(&current, poll)
                    .map_err(Into::into)
            })
            .map_err(read_request::cause)?;
        answer
    }

    /// Compare complete ordered facts, polling before each comparison.
    pub fn same_facts_with_poll<E>(
        &self,
        other: &Self,
        mut poll: impl FnMut() -> Result<(), E>,
    ) -> Result<bool, E> {
        if self.visits.len() != other.visits.len() || self.relations.len() != other.relations.len()
        {
            poll()?;
            return Ok(false);
        }
        for (left, right) in self.visits.iter().zip(&other.visits) {
            poll()?;
            if left != right {
                return Ok(false);
            }
        }
        for (left, right) in self.relations.iter().zip(&other.relations) {
            poll()?;
            if left != right {
                return Ok(false);
            }
        }
        poll()?;
        Ok(true)
    }
}

fn comparison_checkpoint(
    context: &mut MapKernelContext<'_, '_>,
    control: Option<&dyn Fn() -> Result<(), Cause>>,
) -> Result<(), Cause> {
    if context.has_accounting() {
        context.checkpoint(1)
    } else {
        context.poll()
    }
    .map_err(crate::execution::denial::kernel_stop)?;
    if let Some(control) = control {
        control()?;
    }
    Ok(())
}
