//! Runtime selection and retention hooks over `WorthQueryApplicationReadObservation`.

use crate::domain_computation::primary_graph::ReadObservationRuntimeExt;
use std::sync::Arc;
use worth_query_execution_lineage::facade::ports::ReadObservationInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    ProductBranchInternalPort as _, ProductBranchLeaseInternalPort as _,
};

use worth_query_installation::facade::ApplicationSchema;

use crate::basis::{
    WorthQueryProductBranch, WorthQueryProductBranchAdmissionDenial,
    WorthQueryProductBranchAdmissionRefusalKind as AdmissionRefusal,
};
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationReadObservation, WorthQueryPrimaryGraphApplicationRuntime,
    WorthQuerySelectedProductOperation,
};

impl<'runtime, Schema> WorthQuerySelectedProductOperation<'runtime, Schema>
where
    Schema: ApplicationSchema,
{
    pub fn retain_application_read(self) -> Arc<WorthQueryApplicationReadObservation> {
        let producer = self.original_settled_producer().cloned();
        let (runtime, product, application_basis) = self.into_parts();
        drop(application_basis);
        match producer {
            Some(producer) => WorthQueryApplicationReadObservation::from_settled_product(
                runtime,
                producer,
                product.into_read_lease(),
            ),
            None => WorthQueryApplicationReadObservation::from_product(
                runtime,
                product.into_read_lease(),
            ),
        }
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    /// Reuse the pin's World custody if it still names the serving reference.
    /// A moved head is admitted afresh. The returned selection supplies only
    /// the current security basis; the read still chooses its pinned basis.
    pub(in crate::domain_computation::primary_graph) fn select_reading_head(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        branch: WorthQueryProductBranch,
        pinned: Option<&WorthQueryApplicationReadObservation>,
    ) -> Result<
        WorthQuerySelectedProductOperation<'_, Schema>,
        WorthQueryProductBranchAdmissionDenial,
    > {
        let Some(pinned) = pinned else {
            return self.on_branch(branch).select(phase);
        };
        if pinned.branch_incarnation() != branch.occurrence() {
            return Err(WorthQueryProductBranchAdmissionDenial::Refused(
                AdmissionRefusal::IncarnationChanged,
            ));
        }
        if !self.owns_retained_read(pinned) {
            return Err(WorthQueryProductBranchAdmissionDenial::Refused(
                AdmissionRefusal::ForeignOwner,
            ));
        }
        let execution = execution_request_for(phase, &self.product_runtime).map_err(|_| {
            WorthQueryProductBranchAdmissionDenial::Refused(AdmissionRefusal::ForeignPhase)
        })?;
        let product = self
            .outputs
            .output_demands
            .admit_with_observation_room(|| {
                self.product_runtime.with_current_product_observation(
                    pinned.branch_identity(),
                    pinned.product_observation(),
                    |current| {
                        if current.lifecycle_incarnation() != branch.occurrence() {
                            return Err(WorthQueryProductBranchAdmissionDenial::Refused(
                                AdmissionRefusal::IncarnationChanged,
                            ));
                        }
                        self.product_runtime.lease_from_observation(current)
                    },
                )
            })?;
        let mut selected = self.on_product(&execution, product)?;
        selected.mark_current_selection();
        Ok(selected)
    }

    fn owns_retained_read(&self, observation: &WorthQueryApplicationReadObservation) -> bool {
        observation.runtime_authority() == self.authority_identity().as_u64()
            && observation.schema_binding() == &self.installed_schema.binding_identity()
    }

    pub(in crate::domain_computation::primary_graph) fn matches_retained_read(
        &self,
        selected: &WorthQuerySelectedProductOperation<'_, Schema>,
        observation: &WorthQueryApplicationReadObservation,
    ) -> bool {
        self.owns_retained_read(observation)
            && observation.product_observation() == selected.product().observation()
    }

    pub fn select_application_read_observation(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        observation: &WorthQueryApplicationReadObservation,
    ) -> Result<
        WorthQuerySelectedProductOperation<'_, Schema>,
        WorthQueryProductBranchAdmissionDenial,
    > {
        let execution = match execution_request_for(phase, &self.product_runtime) {
            Ok(execution) => execution,
            Err(_) => {
                return Err(WorthQueryProductBranchAdmissionDenial::Refused(
                    AdmissionRefusal::ForeignPhase,
                ))
            }
        };
        self.select_application_read_observation_with_request(&execution, observation)
    }

    pub fn select_application_read_observation_with_request(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        observation: &WorthQueryApplicationReadObservation,
    ) -> Result<
        WorthQuerySelectedProductOperation<'_, Schema>,
        WorthQueryProductBranchAdmissionDenial,
    > {
        if !self.owns_retained_read(observation) {
            return Err(WorthQueryProductBranchAdmissionDenial::Refused(
                AdmissionRefusal::ForeignOwner,
            ));
        }
        let product = self
            .product_runtime
            .lease_from_observation(observation.product_observation().clone())?;
        self.on_product(execution, product)
            .map(|selected| selected.with_original_settled_producer(observation.producer_arc()))
    }
}
