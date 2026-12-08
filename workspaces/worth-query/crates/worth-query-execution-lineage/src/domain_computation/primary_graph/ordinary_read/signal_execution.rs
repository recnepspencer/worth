//! The installed projection admits both its source and its Signal topology
//! before evaluating or consulting a scoped derived page.
use super::super::application_contribution::computation::unplaced::run_unplaced_computation;
use super::observed::ObservedReadingSite;
use super::reading_execution::{foreign_phase, AdmittedReading};
use super::signal_reading::WorthQuerySignalReadingEvaluator;
use super::{
    WorthQueryApplicationProjectionAuthority, WorthQueryReading, WorthQueryReadingDenial,
    WorthQuerySignalReadingAnswer, WorthQuerySignalReadingPage, WorthQuerySignalReadingRequest,
};
use super::{WorthQuerySignalReadingArtifacts, WorthQuerySignalReadingReuse};
use crate::ports::TypedAdmittedOperationPort;
use std::cell::Cell;
use std::sync::Arc;
use worth_execution::{ExecutionRequest, WorkLedgerEvent};
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_contracts::facade::{
    WorthQueryManagedComputationDenial, WorthQueryManagedComputationResourceDenial,
};
use worth_query_execution_runtime::facade::ports::{
    ProductBranchLeaseInternalPort as _, ProductPublicationBindingInternalPort as _,
};
use worth_query_execution_runtime::facade::request_execution::phase_custody::request_for_source;
use worth_signal::facade::durability::{
    DisclosureScopeKey, SchemaVersionDigest, SignalOverlayPage, SIGNAL_OVERLAY_PAGE_MAXIMUM_BYTES,
};

impl<Schema: ApplicationSchema> WorthQueryApplicationProjectionAuthority<Schema> {
    pub fn read_admitted_signal<R, A>(
        &self,
        request: AdmittedReading<'_, A, R::Parameters>,
        overlay: WorthQuerySignalReadingRequest<'_>,
    ) -> Result<WorthQuerySignalReadingAnswer<R::Value>, WorthQueryReadingDenial<R::Stopped>>
    where
        R: WorthQueryReading<Schema>,
        R::Parameters: serde::Serialize,
        A: TypedAdmittedOperationPort<Schema, Operation = R::Operation, Scope = R::Scope>,
    {
        use WorthQueryReadingDenial as Denial;
        let readings = self.readings().ok_or(Denial::NotInstalled)?;
        let installed = readings
            .installed::<Schema, R>()
            .ok_or(Denial::NotInstalled)?;
        let layout = installed.signal.ok_or(Denial::SignalTopology)?;
        let evaluator = installed
            .reading
            .signal_evaluator()
            .ok_or(Denial::SignalTopology)?;
        let AdmittedReading {
            phase,
            runtime,
            admission,
            retained,
            parameters,
            ..
        } = request;
        admission
            .validate_projection_authority(
                self.runtime_authority,
                &self.binding_identity,
                &self.installed_operations,
            )
            .map_err(Denial::Projection)?;
        let execution = request_for_source(phase, self.graph.relational_runtime_instance_id())
            .map_err(|_| Denial::Projection(foreign_phase(admission.operation())))?;
        let product = retained
            .or_else(|| admission.mutation_product())
            .ok_or(Denial::SignalTopology)?;
        runtime
            .admit_signal_reading_topology(product.observation(), layout)
            .map_err(|cause| Denial::SignalBasis(Box::new(cause)))?;
        let principal = super::reading_key::entity(admission.principal_entity_id());
        let root = super::reading_key::entity(admission.scope_entity_id());
        let mut digest = worth_foundational::Sha256Digest::default();
        digest.update(b"worth-query:signal-reading-scope:v1");
        digest.update(&principal);
        digest.update(&root);
        digest.update(self.graph.installation_contract_digest().bytes());
        digest.update(&R::VERSION.to_be_bytes());
        digest.update(&(R::IDENTITY.len() as u64).to_be_bytes());
        digest.update(R::IDENTITY.as_bytes());
        let parameters_bytes = worth_query_declaration::facade::application_operation::application_canonical_value_bytes(parameters)
            .map_err(Denial::Parameters)?;
        digest.update(&parameters_bytes);

        let program = product.publication_binding().admitted_program_source().ok();
        let revision = program.as_ref().map_or_else(
            || self.graph.installation_contract_digest(),
            |program| CanonicalDigestId::new(program.program_revision()),
        );
        let schema = CanonicalDigestId::new(
            product
                .relational_basis()
                .root_read()
                .schema_authority()
                .authority_digest(),
        );
        let page = WorthQuerySignalReadingPage {
            branch: product.observation().clone(),
            program,
            scope: DisclosureScopeKey(CanonicalDigestId::new(digest.finish())),
            schema: SchemaVersionDigest::from_program(schema, revision),
            slot: layout.nodes().last().expect("reading root").index(),
        };
        let observed_channel = R::OBSERVED_CHANNEL;
        let observed_sample = observed_channel
            .as_ref()
            .map(|channel| {
                channel.sample(
                    &ObservedReadingSite {
                        readings,
                        runtime,
                        execution: &execution,
                        product,
                        admission: &admission,
                    },
                    retained.is_none(),
                )
            })
            .transpose()
            .map_err(Denial::Observed)?;
        let observed = self
            .observe_admitted(
                &execution,
                &admission,
                product,
                None,
                observed_sample,
                |reader, root| installed.reading.observe(reader, root, parameters),
            )
            .map_err(Denial::Projection)?;
        drop(admission);
        let observed = observed.observation.map_err(Denial::Observation)?;

        let memory = execution
            .reserve_retained_memory(SIGNAL_OVERLAY_PAGE_MAXIMUM_BYTES as u64)
            .map_err(|_| Denial::SignalOutput)?;
        let evaluate = |stored: Option<&SignalOverlayPage<'_>>| {
            run_unplaced_computation(phase, runtime, |checkpoint| {
                checkpoint.advance(layout.nodes().len())?;
                let used = Cell::new(0_usize);
                layout.evaluate_overlay(
                    page.scope,
                    page.schema,
                    overlay.reuse.overlay(),
                    |node| {
                        let bytes = evaluator.source(&observed, node);
                        check_size(bytes.capacity())?;
                        Ok(bytes)
                    },
                    |key| {
                        let Some(value) = stored.and_then(|page| page.lookup(key)) else {
                            return Ok(None);
                        };
                        charge(&used, value.len())?;
                        Ok(Some(Arc::from(value)))
                    },
                    |node, inputs| {
                        let bytes = evaluator.compute_node(node, inputs, checkpoint)?;
                        charge(&used, bytes.capacity())?;
                        Ok(bytes)
                    },
                )
            })
            .map_err(Denial::Computation)
        };
        let mut cached = None;
        if observed_channel.is_none() {
            overlay.cache.inspect(&page, &execution, &mut |stored| {
                cached = Some(evaluate(Some(&stored)));
            });
        }
        let had_page = cached.is_some();
        let evaluated = match cached {
            Some(result) => result?,
            None => evaluate(None)?,
        };
        let (evaluated, value) = match evaluator.decode_root(evaluated.root()) {
            Some(value) => (evaluated, value),
            None => {
                let evaluated = evaluate(None)?;
                let value = evaluator
                    .decode_root(evaluated.root())
                    .ok_or(Denial::SignalOutput)?;
                (evaluated, value)
            }
        };
        if observed_channel.is_none()
            && evaluated.recomputed() > 0
            && (!had_page || overlay.reuse.overlay().is_some())
        {
            let mut entries: Vec<_> = evaluated.local_entries().collect();
            entries.sort_unstable_by_key(|(key, _)| *key);
            overlay.cache.persist(&page, &execution, &entries);
        }
        record_work(
            &execution,
            matches!(overlay.reuse, WorthQuerySignalReadingReuse::Target(_)),
            R::IDENTITY,
            &evaluated,
        );
        Ok(WorthQuerySignalReadingAnswer {
            value: Arc::new(value),
            artifacts: Arc::new(WorthQuerySignalReadingArtifacts {
                overlay: evaluated,
                _memory: memory,
            }),
        })
    }
}

fn charge<T>(
    used: &Cell<usize>,
    length: usize,
) -> Result<(), WorthQueryManagedComputationDenial<T>> {
    let next = used.get().saturating_add(length);
    check_size(next)?;
    used.set(next);
    Ok(())
}

fn check_size<T>(size: usize) -> Result<(), WorthQueryManagedComputationDenial<T>> {
    if size > SIGNAL_OVERLAY_PAGE_MAXIMUM_BYTES {
        return Err(WorthQueryManagedComputationDenial::Resource(
            WorthQueryManagedComputationResourceDenial::ResultCapacityExceeded,
        ));
    }
    Ok(())
}

fn record_work(
    execution: &ExecutionRequest<'_, '_>,
    comparing: bool,
    identity: &str,
    evaluated: &worth_signal::facade::durability::SignalReadingOverlay,
) {
    if comparing {
        execution.record_work_many(
            WorkLedgerEvent::SignalBranchNodeRecomputed,
            identity,
            evaluated.recomputed() as u64,
        );
        execution.record_work_many(
            WorkLedgerEvent::SignalBranchNodeShared,
            identity,
            evaluated.shared() as u64,
        );
    } else {
        execution.record_work_many(
            WorkLedgerEvent::SignalNodeEvaluated,
            identity,
            evaluated.recomputed() as u64,
        );
    }
}
