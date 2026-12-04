//! R3 settlement: a done consumer of a reopened derivation keeps its
//! consumption when the derivation's replacement publishes exactly what it
//! read (Query half: route, role, entity and demand key; Native half: roles,
//! entities, generations, custody and payload). Otherwise it is reopened.
use super::*;
use crate::domain_computation::primary_graph::application_contribution::producer::synchronous_outputs::AppliedOutputParent;
use crate::domain_computation::primary_graph::provider::ParentRead;

impl<S: ApplicationSchema> CoupledApplicationAssembly<'_, '_, '_, S> {
    /// Settle `consumer`'s consumption of `previous` to `replacement`, the
    /// same route's later round. Returns whether it settled.
    pub(in crate::domain_computation::primary_graph::application_contribution) fn settle_consumer(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
        consumer: &AppliedOutputParent,
        previous: &AppliedOutputParent,
        replacement: &AppliedOutputParent,
    ) -> Result<bool, CoupledSourceReadStop> {
        let (Some(consumer_input), Some(previous_input), Some(replacement_input)) =
            (consumer.input(), previous.input(), replacement.input())
        else {
            return Ok(false);
        };
        let (Some(consumer_read), Some(replacement_read)) = (consumer.read(), replacement.read())
        else {
            return Ok(false);
        };
        let provider = &self.application.runtime.primary_provider;
        let settles = |settle: bool| {
            let writers = self.writers.borrow();
            let session = |read: ParentRead| {
                writers
                    .iter()
                    .find(|writer| writer.produces == read)
                    .and_then(|writer| match writer.stage.as_ref() {
                        Some(CoupledWriterStage::Inspected(writer)) => Some(writer.session()),
                        _ => None,
                    })
            };
            match (session(consumer_read), session(replacement_read)) {
                (Some(consumer), Some(replacement)) => {
                    provider.settle_consumed_output(consumer, replacement, settle)
                }
                _ => false,
            }
        };
        if !settles(false)
            || !candidate.settle_output_input(
                execution,
                consumer_input,
                previous.pin(),
                previous_input,
                replacement_input,
            )?
        {
            return Ok(false);
        }
        Ok(settles(true))
    }

    /// Complete or abort every coupled producer writer assembled under a
    /// settlement root once the merge commit's fate is known.
    ///
    /// When `published` is `Some` (or `unpublished` is `Some`, or the branch
    /// still holds pending publication custody), each prepared producer writer
    /// completes through the shared World publication and records its live
    /// contact observation. Otherwise every prepared writer is aborted cleanly
    /// so zero provider attempts or lineage custody leak.
    pub fn settle_settlement_writers(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        published: Option<
            &crate::domain_computation::primary_graph::WorthQueryCommittedProductPublication,
        >,
        unpublished: Option<&crate::domain_computation::WorthQueryProductUnpublishedApplication>,
    ) -> Result<(), crate::domain_computation::primary_graph::WorthQueryApplicationUncommitted>
    {
        use crate::domain_computation::primary_graph::{
            application_attempt::WorthQueryApplicationCleanupRequired,
            WorthQueryApplicationUncommitted as Uncommitted,
        };
        let mut failure: Option<Uncommitted> = None;
        for writer in self.writers.borrow_mut().drain(..) {
            let Some(CoupledWriterStage::Prepared(prepared)) = writer.stage else {
                if let Some(CoupledWriterStage::Inspected(inspected)) = writer.stage {
                    self.retain_abort_outcome(inspected.abort(
                        execution,
                        self.phase,
                        self.application,
                    ));
                }
                continue;
            };
            let completion = prepared.completion();
            let provider = &self.application.runtime.primary_provider;
            let effected = published.is_some()
                || unpublished.is_some()
                || prepared.has_original_completion()
                || provider
                    .inspect_pending_application_idempotency(
                        self.before.observation().lifecycle_incarnation(),
                    )
                    .is_some();
            let outcome = if effected {
                writer.producer.coupled_executor().complete_coupled_writer(
                    execution,
                    self.phase,
                    self.application,
                    prepared,
                    self.coordination,
                    unpublished,
                )
            } else {
                self.retain_abort_outcome(prepared.abort(execution, self.phase, self.application));
                continue;
            };
            let uncommitted = match outcome.landed() {
                Ok(landed) => {
                    if let crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationLandedCommit::Live { receipt } = &landed {
                        execution::contact_observation::record_live_completion(
                            self.application,
                            execution,
                            &writer.producer.declaration.identity,
                            completion.source().root(),
                            receipt,
                            self.before,
                            published,
                        );
                    }
                    completion.complete(landed);
                    continue;
                }
                Err(Uncommitted::ProductUnpublished(_)) => continue,
                Err(failure) => failure,
            };
            failure = Some(match (failure.take(), uncommitted) {
                (Some(prior), Uncommitted::CleanupRequired(cleanup)) => {
                    let (_, cleanup) = cleanup.into_parts();
                    Uncommitted::CleanupRequired(WorthQueryApplicationCleanupRequired::from_parts(
                        prior.into(),
                        cleanup,
                    ))
                }
                (Some(prior), _) => prior,
                (None, failure) => failure,
            });
        }
        for abort_failure in self.abort_failures.borrow_mut().drain(..) {
            failure = Some(match (failure.take(), abort_failure) {
                (Some(prior), Uncommitted::CleanupRequired(cleanup)) => {
                    let (_, cleanup) = cleanup.into_parts();
                    Uncommitted::CleanupRequired(WorthQueryApplicationCleanupRequired::from_parts(
                        prior.into(),
                        cleanup,
                    ))
                }
                (Some(prior), _) => prior,
                (None, failure) => failure,
            });
        }
        match failure {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }
}

impl<S: ApplicationSchema> CoupledApplicationAssembly<'_, '_, '_, S> {
    pub(in crate::domain_computation::primary_graph::application_contribution) fn settlement_admits_route(
        &self,
        route: impl FnOnce() -> Result<SettlementRoute, synchronous_outputs::SynchronousOutputFailure>,
    ) -> Result<bool, synchronous_outputs::SynchronousOutputFailure> {
        if self.settlement_demands.is_none() {
            return Ok(true);
        }
        let route = route()?;
        Ok(self.settlement_roster.borrow().contains(&route))
    }

    pub(in crate::domain_computation::primary_graph::application_contribution) fn settlement_consumes_fresh(
        &self,
        fresh: bool,
    ) {
        self.settlement_consumed_fresh.set(fresh);
    }

    pub(super) fn prepare_settlement_outputs(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        before: &worth_relational::facade::runtime::RelationalPinnedRead,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<bool, CoupledSourceReadStop> {
        let Some(plan) = self.settlement_demands else {
            return Ok(false);
        };
        let (roots, routes) = plan(execution, candidate)?;
        self.settlement_roster.replace(routes);
        let roots = roots.iter().collect::<Vec<_>>();
        synchronous_outputs::CapturedSynchronousOutputs::assemble(
            &roots, self, execution, before, candidate,
        )?;
        Ok(true)
    }
}
