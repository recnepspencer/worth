//! Read proposed sources and retain actual writers before final group validation.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::coupled_outputs::DeclaredCoupledOutputDemand;
use crate::domain_computation::primary_graph::{
    ReadObservationRuntimeExt as _, WorthQueryApplicationReadObservation,
};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
mod pending;
mod producer;
use pending::PendingOutputDemand;
impl<'a, 'run, 'phase, S: ApplicationSchema> CoupledApplicationAssembly<'a, 'run, 'phase, S> {
    pub(super) fn prepare(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
        round: AuthoredCandidateRound,
    ) -> Result<(), CoupledSourceReadStop> {
        if let Some(cause) = self.demands.take_failure() {
            return Err(CoupledSourceReadStop::capture(cause));
        }
        let graph = &self.application.primary_provider.graph_ref();
        let before_pin = graph.with_runtime(execution, |runtime| {
            let snapshot = crate::domain_computation::primary_graph::exact_basis_access::open_exact_basis_snapshot(
                runtime, self.before.relational_basis(),
            ).map_err(|cause| WorthQueryOutputDemandDenial::new(WorthQueryOutputDemandDenialKind::ForeignSource, format!("coupled before basis: {cause:?}")))?;
            let indexes = graph.layout_ref().equality_index_ids().collect::<Vec<_>>();
            let pin = runtime.read_truth().pin_read_capability(&snapshot, &indexes, execution);
            crate::relational_snapshot_release::release_query_snapshot(runtime, &snapshot);
            pin.map_err(|cause| WorthQueryOutputDemandDenial::new(WorthQueryOutputDemandDenialKind::ForeignSource, format!("coupled before pin: {cause:?}")))
        })?;
        self.require_authored_basis()?;
        if self.prepare_settlement_outputs(execution, &before_pin, candidate)? {
            return Ok(());
        }
        if self.all_stage_captures().is_empty() {
            for demand in &self.demands.values {
                self.prepare_one(execution, &before_pin, demand, candidate)?;
            }
            let roots = self
                .demands
                .synchronous
                .iter()
                .map(synchronous_root)
                .collect::<Result<Vec<_>, _>>()?;
            return synchronous_outputs::CapturedSynchronousOutputs::assemble(
                &roots,
                self,
                execution,
                &before_pin,
                candidate,
            );
        }
        self.align_authored_prefix(execution, candidate)?;
        let discovery = self.all_stage_captures()[0].discovery.is_some();
        if discovery {
            candidate.validate_authored_prefix_for_discovery(execution)?;
        }
        let authored_touches = discovery
            .then(|| candidate.applied_descriptive_touches(execution))
            .transpose()?;
        let reading_basis = discovery.then(|| {
            WorthQueryApplicationReadObservation::from_product(
                self.application,
                self.before.read_lease(),
            )
        });
        let positioned = self
            .all_stage_captures()
            .first()
            .is_some_and(|stage| stage.ordered);
        let captured = self
            .stage_captures()
            .iter()
            .filter(|_| !positioned)
            .filter_map(|stage| stage.required.as_ref())
            .map(|capture| capture(execution))
            .collect::<Vec<_>>();
        let roots = self
            .demands
            .synchronous
            .iter()
            .map(synchronous_root)
            .chain(captured.iter().map(Ok))
            .collect::<Result<Vec<_>, _>>()?;
        let mut wave = synchronous_outputs::SynchronousOutputWave::new();
        // The prefix's own roots are owed at the first applied position.
        self.owe_at(0);
        let mut order = synchronous_outputs::CapturedSynchronousOutputs::seed(
            &roots,
            self,
            execution,
            &before_pin,
            candidate,
            &mut wave,
        )?;
        let mut stage_demands = Vec::new();
        let mut pending = self
            .demands
            .values
            .iter()
            .map(PendingOutputDemand::Prefix)
            .collect::<Vec<_>>();
        let mut fixed = self.stage_captures().iter();
        loop {
            let physical = stage_demands.len();
            let discovered;
            let capture = if let Some(capture) = fixed.next() {
                capture
            } else if let Some(reading_basis) = &reading_basis {
                self.prepare_pending(execution, &before_pin, candidate, &mut pending, None)?;
                if let Some(order) = &order {
                    let context = synchronous_outputs::SynchronousOutputAssembly {
                        owner: self,
                        execution,
                        before: &before_pin,
                        order,
                    };
                    wave.drive(&context, candidate, None)
                        .map_err(|cause| cause.0)?;
                }
                discovered = self.discover_authored_stage(
                    execution,
                    &before_pin,
                    reading_basis,
                    candidate,
                    physical + 1,
                    authored_touches.as_ref().filter(|_| physical == 0),
                )?;
                let Some(capture) = &discovered else { break };
                capture
            } else {
                break;
            };
            if let Some(order) = &order {
                let context = synchronous_outputs::SynchronousOutputAssembly {
                    owner: self,
                    execution,
                    before: &before_pin,
                    order,
                };
                wave.qualify(&context, candidate).map_err(|cause| cause.0)?;
            }
            self.prepare_pending(
                execution,
                &before_pin,
                candidate,
                &mut pending,
                Some(&capture.producer_barrier),
            )?;
            if let Some(order) = &order {
                let context = synchronous_outputs::SynchronousOutputAssembly {
                    owner: self,
                    execution,
                    before: &before_pin,
                    order,
                };
                wave.drive(&context, candidate, Some(&capture.producer_barrier))
                    .map_err(|cause| cause.0)?;
            }
            let mut demands =
                self.prepare_stage(execution, &before_pin, candidate, physical, capture, round)?;
            if let Some(cause) = demands.take_failure() {
                return Err(CoupledSourceReadStop::capture(cause));
            }
            // Work this stage's effect owes settles after it, never before.
            let owed = self
                .authored
                .borrow()
                .last()
                .expect("prepared stage")
                .position;
            self.owe_at(owed);
            if positioned && let Some(required) = &capture.required {
                // Only this actual append makes its required root available.
                demands.synchronous.push(
                    worth_query_execution_attempt::facade::ports::OpaqueSynchronousOutputs::new(
                        required(execution),
                    ),
                );
            }
            pending.extend(
                demands
                    .values
                    .drain(..)
                    .map(|demand| PendingOutputDemand::Stage(demand, owed)),
            );
            let roots = demands
                .synchronous
                .iter()
                .map(synchronous_root)
                .collect::<Result<Vec<_>, _>>()?;
            if let Some(next_order) = synchronous_outputs::CapturedSynchronousOutputs::seed(
                &roots,
                self,
                execution,
                &before_pin,
                candidate,
                &mut wave,
            )? {
                order = Some(next_order);
            }
            stage_demands.push(demands);
        }
        self.prepare_pending(execution, &before_pin, candidate, &mut pending, None)?;
        if let Some(order) = &order {
            let context = synchronous_outputs::SynchronousOutputAssembly {
                owner: self,
                execution,
                before: &before_pin,
                order,
            };
            wave.drive(&context, candidate, None)
                .map_err(|cause| cause.0)?;
        }
        Ok(())
    }
}

fn synchronous_root(
    captured: &worth_query_execution_attempt::facade::ports::OpaqueSynchronousOutputs,
) -> Result<&synchronous_outputs::CapturedSynchronousOutputs, WorthQueryOutputDemandDenial> {
    captured.downcast_ref().ok_or_else(|| {
        WorthQueryOutputDemandDenial::new(
            WorthQueryOutputDemandDenialKind::ForeignSettlement,
            "synchronous output capture belongs to another assembly",
        )
    })
}
