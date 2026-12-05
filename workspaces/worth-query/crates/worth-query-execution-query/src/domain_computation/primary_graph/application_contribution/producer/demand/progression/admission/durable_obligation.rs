//! Retain the source recipe once; publish it only for mandatory custody.
use super::*;
use crate::domain_computation::primary_graph::application_output_demand::registry::{
    source_readmission::{DurableDemandRecording, RetainedOutputReadmissionSource},
    WorthQueryOutputDemandInterest,
};
use std::sync::Arc;
use worth_foundational::facade::DurableCompositeCommitIdentity;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_execution_lineage::facade::ports::ObservedSourceInternalPort as _;
use worth_query_execution_lineage::facade::ports::ReadObservationInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    pub fn prepare_demand_recording<Q: 'static>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        interest: &WorthQueryOutputDemandInterest,
        source: &Arc<RetainedOutputReadmissionSource<Q>>,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        let Some(commit) = source.selected_product_commit() else {
            return Ok(());
        };
        let Some(owner) = commit.owner_identity().durable() else {
            return Ok(());
        };
        let readmission = interest.durable_readmission().ok_or_else(unavailable)?;
        if readmission.recording.get().is_none() {
            let branch = source
                .selected_product_occurrence()
                .ok_or_else(unavailable)?;
            let selected = self
                .on_branch(crate::basis::WorthQueryProductBranch::from_occurrence(
                    branch,
                ))
                .select_with_request(execution)
                .map_err(|cause| {
                    WorthQueryOutputDemandDenial::product_selection(
                        cause,
                        "required demand program",
                    )
                })?;
            let inspection = selected
                .inspect_selected_program()
                .map_err(|_| unavailable())?;
            let support = self.installed_program_support().ok_or_else(unavailable)?;
            let program_revision = support
                .native_program(inspection.revision())
                .ok_or_else(unavailable)?
                .revision();
            let revision = CanonicalDigestId::new(*program_revision.as_bytes());
            let history = support.obligation_history();
            let family = interest.key().family_identity().to_owned();
            let producer = interest.key().producer_identity().to_owned();
            let branch = selected
                .product()
                .observation()
                .branch_identity()
                .name()
                .as_str()
                .to_owned();
            let lifecycle = selected
                .product()
                .observation()
                .lifecycle_incarnation()
                .ordinal();
            let basis = DurableCompositeCommitIdentity::from_recorded(owner, commit.ordinal());
            let _ = readmission.recording.set(DurableDemandRecording {
                history,
                revision,
                family,
                producer,
                branch,
                lifecycle,
                basis: std::sync::Mutex::new(basis),
                query: *source.query_identity().as_bytes(),
                root: source.source_root(),
                parameters: Arc::clone(source.retained_parameters()),
                scope: Arc::clone(source.retained_scope_selector()),
            });
        }

        readmission.rejoin_durable()?;
        interest.readmit_domain_failure()?;
        let (sources, prerequisites) = interest.durable_links();
        if sources.is_empty() && prerequisites.is_empty() {
            return Ok(());
        }
        let sources = sources
            .iter()
            .map(|commit| {
                commit
                    .owner_identity()
                    .durable()
                    .map(|owner| {
                        DurableCompositeCommitIdentity::from_recorded(owner, commit.ordinal())
                    })
                    .ok_or_else(unavailable)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut _pin_guards = Vec::new();
        let mut basis_override = None;
        if let Some(recording) = readmission.recording.get() {
            let recorded_basis = recording.basis();
            _pin_guards.reserve(1 + sources.len());
            let basis_guard = match self
                .outputs
                .recovered_outputs
                .try_retain_obligation_basis_in_flight(
                    recorded_basis,
                    Arc::clone(&recording.history),
                ) {
                Some(guard) => guard,
                None => {
                    let resolved = readmission
                        .retained_program_basis()
                        .and_then(|basis| {
                            let selected = basis.selected_commit();
                            (selected.owner_identity().durable() == Some(recorded_basis.owner())
                                && selected.ordinal() == recorded_basis.ordinal())
                            .then(|| basis.product_observation().clone())
                        })
                        .map(Ok)
                        .unwrap_or_else(|| {
                            self.readmit_output_observation(
                                execution,
                                recorded_basis,
                                &recording.branch,
                            )
                        });
                    match resolved {
                        Ok(observation) => self
                            .outputs
                            .recovered_outputs
                            .pin_obligation_basis_in_flight(
                                recorded_basis,
                                observation,
                                Arc::clone(&recording.history),
                            ),
                        Err(denial)
                            if denial.kind()
                                == WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable
                                && !readmission.durable_pending() =>
                        {
                            let observation = self.observe_live_output_branch_head(
                                execution,
                                &recording.branch,
                                recording.lifecycle,
                                recorded_basis.owner(),
                            )?;
                            let live_basis = DurableCompositeCommitIdentity::from_recorded(
                                recorded_basis.owner(),
                                observation.selected_commit().ordinal(),
                            );
                            basis_override = Some(live_basis);
                            self.outputs
                                .recovered_outputs
                                .try_retain_obligation_basis_in_flight(
                                    live_basis,
                                    Arc::clone(&recording.history),
                                )
                                .unwrap_or_else(|| {
                                    self.outputs
                                        .recovered_outputs
                                        .pin_obligation_basis_in_flight(
                                            live_basis,
                                            observation,
                                            Arc::clone(&recording.history),
                                        )
                                })
                        }
                        Err(denial) => return Err(denial),
                    }
                }
            };
            _pin_guards.push(basis_guard);
            for commit in &sources {
                let guard = match self
                    .outputs
                    .recovered_outputs
                    .try_retain_obligation_basis_in_flight(*commit, Arc::clone(&recording.history))
                {
                    Some(guard) => guard,
                    None => {
                        let observation = readmission
                            .retained_program_basis()
                            .and_then(|basis| {
                                let selected = basis.selected_commit();
                                (selected.owner_identity().durable() == Some(commit.owner())
                                    && selected.ordinal() == commit.ordinal())
                                .then(|| basis.product_observation().clone())
                            })
                            .map(Ok)
                            .unwrap_or_else(|| {
                                self.readmit_output_observation(
                                    execution,
                                    *commit,
                                    &recording.branch,
                                )
                            })?;
                        self.outputs
                            .recovered_outputs
                            .pin_obligation_basis_in_flight(
                                *commit,
                                observation,
                                Arc::clone(&recording.history),
                            )
                    }
                };
                _pin_guards.push(guard);
            }
        }
        readmission.retain_durable(
            execution,
            basis_override,
            sources,
            prerequisites,
            Vec::new(),
        )?;
        Ok(())
    }
}
fn unavailable() -> WorthQueryOutputDemandDenial {
    denial(
        WorthQueryOutputDemandDenialKind::ForeignDemand,
        "required demand has no installed query custody",
    )
}
