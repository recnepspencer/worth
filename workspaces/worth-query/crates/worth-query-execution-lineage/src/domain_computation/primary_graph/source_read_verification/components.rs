//! Whole scoped component validity shares this extent's actual selected pin.
use super::*;
use crate::domain_computation::primary_graph::component_selection::ComponentSelection;
impl SourceReadVerification<'_> {
    pub fn check_component(
        &mut self,
        body: &ComponentSelection,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        control: Option<&dyn Fn() -> Result<(), Cause>>,
    ) -> Result<bool, Failure> {
        let poll = || {
            execution.consult().map_err(Cause::from)?;
            if let Some(control) = control {
                control()?;
            }
            Ok::<(), Cause>(())
        };
        let matches = match &self.pin {
            image::VerificationImage::Committed(pin) => {
                body.layout().matches_native_definition(pin, &poll)
            }
            image::VerificationImage::Applied { pin, .. } => {
                body.layout().matches_native_definition(pin, &poll)
            }
        }
        .map_err(Failure::Execution)?;
        if !matches {
            return Ok(false);
        }
        match body.aggregate_bodies() {
            crate::domain_computation::primary_graph::component_selection::ComponentAggregateBodies::Physical(aggregates)=>{
                for aggregate in aggregates {if !self.check_aggregate(aggregate,execution,control)? {return Ok(false);}}
            },
            crate::domain_computation::primary_graph::component_selection::ComponentAggregateBodies::Derived(aggregates)=>{
                for aggregate in aggregates {
                    if !self.check_derived_aggregate(aggregate, execution, control)? {
                        return Ok(false);
                    }
                }
            }
        }
        for source in body.facts() {
            if let Some(walks) = &source.walks {
                for walk in walks.values() {
                    if !self.check_walk(walk, execution, control)? {
                        return Ok(false);
                    }
                }
            }
        }
        let mut equal = true;
        body.visit_physical(|fact| {
            poll().map_err(Failure::Execution)?;
            if !equal {
                return Ok(());
            }
            equal = fact.comparison_in_image(
                self.runtime,
                execution,
                self.pin.before(),
                self.pin.applied(),
            )?;
            Ok(())
        })?;
        poll().map_err(Failure::Execution)?;
        Ok(equal)
    }
}

impl SourceReadVerification<'_> {
    #[expect(
        clippy::disallowed_methods,
        reason = "Addresses serve live allocation lookup and custody; canonical order uses declared identity"
    )]
    fn check_derived_aggregate(
        &mut self,
        body: &Arc<AggregateObservation<worth_relational::facade::schema::NativeMemberKey>>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        control: Option<&dyn Fn() -> Result<(), Cause>>,
    ) -> Result<bool, Failure> {
        execution
            .run_native_with_checkpoint(|context| {
                AggregateObservation::checkpoint(context).map_err(Failure::Execution)?;
                if let Some(control) = control {
                    control().map_err(Failure::Execution)?;
                }
                let address = Arc::as_ptr(body) as usize;
                let equal = if let Some((original, equal)) = self.derived_aggregates.get(&address) {
                    if !Arc::ptr_eq(original, body) {
                        return Err(Failure::Unavailable);
                    }
                    *equal
                } else {
                    let equal = match &self.pin {
                        image::VerificationImage::Committed(pin) => {
                            body.remains_equal_at(pin, execution, context, control)
                        }
                        image::VerificationImage::Applied { pin, .. } => {
                            body.remains_equal_at(pin, execution, context, control)
                        }
                    }?;
                    self.memo_budget
                        .insert(
                            &mut self.derived_aggregates,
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
            })
            .map_err(|stop| Failure::Execution(stop.into()))?
            .0
    }
}
