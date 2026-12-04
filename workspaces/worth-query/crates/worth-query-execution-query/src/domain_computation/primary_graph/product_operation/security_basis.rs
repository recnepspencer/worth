use crate::basis::WorthQueryProductBranchAdmissionRefusalKind as AdmissionRefusal;
use crate::basis::{WorthQueryProductBranchAdmissionDenial, WorthQueryProductBranchLease};
use crate::domain_computation::primary_graph::selected_read_indexes::PreparedSelectedReadIndexes;
use crate::domain_computation::primary_graph::{
    application_query::{
        resource_lifecycle::WorthQueryApplicationBasisLease, WorthQueryApplicationQueryBasisCustody,
    },
    WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_world::facade::ProductBranchObservation;

mod matching_head;
pub use matching_head::SelectedPermissionSecurityStop;

pub trait WorthQueryProductObservationSource {
    fn product_observation(&self) -> &ProductBranchObservation;

    fn current_security_guard(&self) -> Option<&ProductBranchObservation> {
        None
    }
}

impl WorthQueryProductObservationSource for WorthQueryProductBranchLease {
    fn product_observation(&self) -> &ProductBranchObservation {
        self.observation()
    }
}

impl WorthQueryProductObservationSource for crate::basis::WorthQueryProductObservationLease {
    fn product_observation(&self) -> &ProductBranchObservation {
        self.observation()
    }

    fn current_security_guard(&self) -> Option<&ProductBranchObservation> {
        worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort::current_security_guard(self)
    }
}

/// Security truth is resolved freshly from the selected branch at each
/// admission stage. A different lifecycle occurrence is rejected before this
/// basis obtains current application truth, reusing an exact live Query-owned
/// snapshot when it already carries the same selected program interpretation.
pub struct WorthQueryProductSecurityBasis<'basis> {
    _observation: ProductBranchObservation,
    application_basis: SecurityApplicationBasis<'basis>,
    _selected_program:
        Option<super::super::program_occurrence::WorthQueryProgramSupportInterpretation>,
}

enum SecurityApplicationBasis<'basis> {
    Owned(WorthQueryApplicationBasisLease),
    Reused(&'basis worth_relational::facade::snapshots::SnapshotHandle),
}

/// Selected Product security custody before graph-index preparation. Query
/// permission may inspect this exact snapshot; a graph-read session cannot
/// accept it as an indexed security basis.
pub struct WorthQuerySelectedPermissionSecurityBasis<'basis> {
    basis: WorthQueryProductSecurityBasis<'basis>,
}

impl WorthQuerySelectedPermissionSecurityBasis<'_> {
    pub fn snapshot_handle(&self) -> &worth_relational::facade::snapshots::SnapshotHandle {
        self.basis.snapshot_handle()
    }
}

#[derive(Clone, Copy)]
enum SecurityIndexCurrency<'a> {
    GraphRead,
    PreparedSelectedGraphRead(&'a PreparedSelectedReadIndexes),
}

impl WorthQueryProductSecurityBasis<'_> {
    pub fn snapshot_handle(&self) -> &worth_relational::facade::snapshots::SnapshotHandle {
        match &self.application_basis {
            SecurityApplicationBasis::Owned(basis) => basis.snapshot_handle(),
            SecurityApplicationBasis::Reused(snapshot) => snapshot,
        }
    }
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    fn retain_security_basis<'basis>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        observation: &ProductBranchObservation,
        query_basis: Option<&'basis WorthQueryApplicationQueryBasisCustody>,
        index_currency: SecurityIndexCurrency<'_>,
    ) -> Result<
        (
            SecurityApplicationBasis<'basis>,
            Option<super::super::program_occurrence::WorthQueryProgramSupportInterpretation>,
        ),
        WorthQueryProductBranchAdmissionDenial,
    > {
        if let SecurityIndexCurrency::PreparedSelectedGraphRead(prepared) = index_currency
            && !prepared.matches_basis(observation.basis().relational_basis())
        {
            return Err(WorthQueryProductBranchAdmissionDenial::Refused(
                AdmissionRefusal::IncarnationChanged,
            ));
        }
        if matches!(index_currency, SecurityIndexCurrency::GraphRead) {
            let graph = self
                .runtime
                .primary_graph()
                .ok_or(WorthQueryProductBranchAdmissionDenial::Refused(
                    AdmissionRefusal::ObservationRejected,
                ))?
                .integration_handle();
            graph
                .with_runtime(execution, |runtime| {
                    graph.carry_primary_index_basis_for_basis(
                        execution,
                        runtime,
                        observation.basis().relational_basis(),
                    )
                })
                .map_err(|denial| {
                    use worth_query_execution_contracts::facade::WorthQueryPrimaryIndexCurrencyDenial as Currency;
                    match denial {
                        Currency::Execution(cause) => WorthQueryProductBranchAdmissionDenial::Stopped(
                            crate::facade::primary_graph::relational_execution_kind(cause, None)),
                        Currency::Basis(_) | Currency::IndexUnavailable(_) => WorthQueryProductBranchAdmissionDenial::Refused(
                            AdmissionRefusal::ObservationRejected),
                    }
                })?;
        }
        let relational = observation.basis().relational_basis();
        if let Some(query_basis) =
            query_basis.filter(|basis| basis.can_reuse_security_snapshot_at(execution, observation))
        {
            // The activation record identity is published once. On this
            // exact root its program value is immutable. The selected
            // lease already retains that interpretation, so only support
            // lifecycle currentness remains for a successful inspection.
            let current_program = match (
                self.installed_program_support(),
                query_basis.retained_program_revision(),
            ) {
                (Some(support), Some(revision)) => support.lifecycle().is_active(revision),
                (None, None) => true,
                (Some(_), None) | (None, Some(_)) => false,
            };
            if current_program && let Some(snapshot) = query_basis.reusable_permission_snapshot() {
                return Ok((SecurityApplicationBasis::Reused(snapshot), None));
            }
            let (_, interpretation) = self
                .retain_selected_program_interpretation(execution, relational)?
                .into_parts();
            if let Some(snapshot) = query_basis.reusable_security_snapshot(interpretation.as_ref())
            {
                return Ok((SecurityApplicationBasis::Reused(snapshot), interpretation));
            }
        }
        let mut application_basis =
            self.retain_product_application_basis(execution, observation)?;
        let _ = self.bind_selected_program_interpretation(
            execution,
            relational,
            &mut application_basis,
        )?;
        Ok((SecurityApplicationBasis::Owned(application_basis), None))
    }

    pub fn admit_product_security_basis(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        product: &impl WorthQueryProductObservationSource,
    ) -> Result<WorthQueryProductSecurityBasis<'static>, WorthQueryProductBranchAdmissionDenial>
    {
        self.admit_product_security_basis_with_query_basis(
            execution,
            product,
            None,
            SecurityIndexCurrency::GraphRead,
        )
    }

    pub fn admit_query_product_security_basis<'basis>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        product: &impl WorthQueryProductObservationSource,
        query_basis: &'basis WorthQueryApplicationQueryBasisCustody,
    ) -> Result<WorthQueryProductSecurityBasis<'basis>, WorthQueryProductBranchAdmissionDenial>
    {
        self.admit_product_security_basis_with_query_basis(
            execution,
            product,
            Some(query_basis),
            SecurityIndexCurrency::GraphRead,
        )
    }

    /// Reobserve Product security with the ordinary graph-read program and
    /// snapshot path after the exact selected native indexes were prepared.
    /// A newer native basis refuses this proof before using its old currency.
    pub fn admit_query_prepared_read_security_basis<'basis>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        product: &impl WorthQueryProductObservationSource,
        query_basis: &'basis WorthQueryApplicationQueryBasisCustody,
        prepared: &PreparedSelectedReadIndexes,
    ) -> Result<WorthQueryProductSecurityBasis<'basis>, WorthQueryProductBranchAdmissionDenial>
    {
        self.admit_product_security_basis_with_query_basis(
            execution,
            product,
            Some(query_basis),
            SecurityIndexCurrency::PreparedSelectedGraphRead(prepared),
        )
    }

    /// Fresh security selection consumes exact currency from the actual admitted access.
    /// If the branch moved since that preparation, matches_basis refuses before any read.
    pub fn admit_capability_read_security_basis(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        product: &impl WorthQueryProductObservationSource,
        prepared: &PreparedSelectedReadIndexes,
    ) -> Result<WorthQueryProductSecurityBasis<'static>, WorthQueryProductBranchAdmissionDenial>
    {
        self.admit_product_security_basis_with_query_basis(
            execution,
            product,
            None,
            SecurityIndexCurrency::PreparedSelectedGraphRead(prepared),
        )
    }

    fn admit_product_security_basis_with_query_basis<'basis>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        product: &impl WorthQueryProductObservationSource,
        query_basis: Option<&'basis WorthQueryApplicationQueryBasisCustody>,
        index_currency: SecurityIndexCurrency<'_>,
    ) -> Result<WorthQueryProductSecurityBasis<'basis>, WorthQueryProductBranchAdmissionDenial>
    {
        let selected = product.product_observation();
        let Some(guard) = product.current_security_guard() else {
            return self.admit_with_observation_room(|| {
                self.runtime
                    .product_runtime
                    .with_current_product_observation(
                        selected.branch_identity(),
                        selected,
                        |observation| {
                            if observation.lifecycle_incarnation()
                                != selected.lifecycle_incarnation()
                            {
                                return Err(WorthQueryProductBranchAdmissionDenial::Refused(
                                    AdmissionRefusal::IncarnationChanged,
                                ));
                            }
                            let (application_basis, selected_program) = self
                                .retain_security_basis(
                                    execution,
                                    &observation,
                                    query_basis,
                                    index_currency,
                                )?;
                            Ok(WorthQueryProductSecurityBasis {
                                _observation: observation,
                                application_basis,
                                _selected_program: selected_program,
                            })
                        },
                    )
            });
        };
        self.admit_with_observation_room(|| {
            self.runtime
                .product_runtime
                .with_current_product_observation(guard.branch_identity(), guard, |current| {
                    if current.lifecycle_incarnation() != guard.lifecycle_incarnation()
                        || current.selected_commit() != guard.selected_commit()
                        || current
                            .basis()
                            .relational_basis()
                            .materialization_is_complete()
                        || selected.lifecycle_incarnation() != guard.lifecycle_incarnation()
                        || !selected
                            .basis()
                            .relational_basis()
                            .materialization_is_complete()
                    {
                        return Err(WorthQueryProductBranchAdmissionDenial::Refused(
                            AdmissionRefusal::IncarnationChanged,
                        ));
                    }
                    let (application_basis, selected_program) = self.retain_security_basis(
                        execution,
                        selected,
                        query_basis,
                        index_currency,
                    )?;
                    Ok(WorthQueryProductSecurityBasis {
                        _observation: selected.clone(),
                        application_basis,
                        _selected_program: selected_program,
                    })
                })
        })
    }
}
