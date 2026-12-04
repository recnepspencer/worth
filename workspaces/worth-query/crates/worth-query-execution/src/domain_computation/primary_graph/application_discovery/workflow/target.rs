//! Exact-data locator shared by original-intent discovery and indexed enumeration.
use super::admission::admit;
use super::original_intent::OriginalWorkflowCandidate;
use super::view::WorthQueryWorkflowReadBasis;
use crate::domain_computation::primary_graph::application_attempt::observe_adjacency;
use crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationAdjacencyDirection;
use crate::domain_computation::primary_graph::application_discovery::workflow::view::WorthQueryWorkflowReadBasisRuntimeExt as _;
use crate::domain_computation::primary_graph::ReadObservationRuntimeExt;
use crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_program::ApplicationWorkflowReadBinding;
use worth_query_declaration::facade::application_program::ApplicationWorkflowSpec;
use worth_query_execution_attempt::facade::ports::WorkflowReadBasisInternalPort as _;
use worth_query_execution_attempt::facade::read_denial::WorthQueryWorkflowReadDenial as Denial;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_query::facade::ports::AdmittedCapabilityAccessInspectionPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::ApplicationSchema;
use worth_query_installation::facade::WorthQueryInstalledWorkflowReadBinding;
use worth_relational::facade::identity::EntityId;
/// Opaque non-serializable locator, never a disclosure permit or a command authority.
/// ```
/// use worth_query_execution::facade::application_discovery::WorthQueryWorkflowReadTarget;
/// fn inspect(target:&WorthQueryWorkflowReadTarget) {let _=target.basis().selected_commit();}
/// ```
/// ```compile_fail,E0616
/// use worth_query_execution::facade::application_discovery::WorthQueryWorkflowReadTarget;
/// fn no_raw_parts(target:&WorthQueryWorkflowReadTarget) {let _=target.instance;}
/// ```
/// ```compile_fail,E0599
/// use worth_query_execution::facade::application_discovery::WorthQueryWorkflowReadTarget;
/// fn no_authority(target: WorthQueryWorkflowReadTarget) { target.advance(); }
/// ```
#[derive(Clone)]
pub struct WorthQueryWorkflowReadTarget {
    pub(super) basis: WorthQueryWorkflowReadBasis,
    pub(super) instance: EntityId,
    pub(super) lineage: EntityId,
    pub(super) subject: EntityId,
    pub(super) dependencies: std::sync::Arc<worth_execution::ExecutionArray<EntityId>>,
}
impl WorthQueryWorkflowReadTarget {
    pub(super) fn observed<S: ApplicationSchema>(
        data: &WorthQuerySelectedProductOperation<'_, S>,
        instance: EntityId,
        lineage: EntityId,
        subject: EntityId,
        dependencies: worth_execution::ExecutionArray<EntityId>,
    ) -> Self {
        Self {
            basis: WorthQueryWorkflowReadBasis::retained(data),
            instance,
            lineage,
            subject,
            dependencies: std::sync::Arc::new(dependencies),
        }
    }
    pub fn basis(&self) -> &WorthQueryWorkflowReadBasis {
        &self.basis
    }
    pub(super) fn admit<'d, 'r, S, W, B>(
        &self,
        current: &WorthQuerySelectedProductOperation<'_, S>,
        data: &'d WorthQuerySelectedProductOperation<'r, S>,
        phase: &WorthQueryAdvancementPhase<'_>,
        binding: &WorthQueryInstalledWorkflowReadBinding<'_, S, W, B>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        input: B::Input,
        request: &WorthQueryRequestScope,
    ) -> Result<
        (
            OriginalWorkflowCandidate<'d, 'r, S>,
            crate::domain_computation::authorization::WorthQueryAdmittedApplicationCapabilityAccess<
                S,
                B::Capability,
                B::Operation,
                B::Input,
            >,
        ),
        Denial,
    >
    where
        S: ApplicationSchema,
        W: ApplicationWorkflowSpec<Schema = S>,
        B: ApplicationWorkflowReadBinding<S>,
    {
        // Fresh security precedes even locator affinity and existence-dependent reads.
        let access = admit(current, phase, binding, principal, input, request)?;
        if !self.basis.observation().belongs_to_selected_occurrence(
            current.application().inner(),
            data.product().observation(),
        ) || !std::ptr::eq(current.application(), data.application())
            || current.product().branch_identity() != data.product().branch_identity()
            || self.basis.selected_commit() != data.product().selected_commit()
            || self.basis.branch_identity() != data.product().branch_identity()
            || access.resource_entity_id() != self.subject
        {
            return Err(Denial::PolicyMismatch);
        }
        let execution = execution_request_for(
            phase,
            current.application().inner.runtime.product_runtime_ref(),
        )
        .map_err(Denial::Phase)?;
        let graph = current
            .application()
            .inner
            .runtime
            .primary_graph()
            .ok_or(Denial::BasisUnavailable)?;
        graph
            .integration_handle()
            .with_runtime(&execution, |runtime| {
                let layout = graph.layout().workflow();
                let snapshot = data.inner().request_basis().application_basis().snapshot_handle();
                let mut facts = Vec::new();
                crate::domain_computation::primary_graph::application_attempt::workflow_instance_observation::observe_subject(
                    &execution, runtime, snapshot, layout, self.instance, self.subject, &mut facts,
                ).map_err(Denial::Execution)?;
                let relations = observe_adjacency(
                    runtime,
                    &execution,
                    snapshot,
                    layout.instance_lineage_relation,
                    self.instance,
                    WorthQueryApplicationAdjacencyDirection::Outgoing,
                    2,
                )
                .map_err(Denial::Execution)?
                .ok_or(Denial::BasisUnavailable)?;
                if !matches!(relations.as_slice(),[one] if one.to==self.lineage) {
                    return Err(Denial::Corrupt);
                }
                let pin = runtime
                    .read_truth()
                    .pin_read_capability(snapshot, &[], &execution)
                    .map_err(Denial::PinnedRead)?;
                if !super::read::inspect_text(
                    runtime,
                    &execution,
                    &pin,
                    self.lineage,
                    layout.lineage.entity_kind,
                    &layout.lineage.spec,
                    |text| text == Some(W::IDENTITY.as_str()),
                )? {
                    return Err(Denial::PolicyMismatch);
                }
                Ok(())
            })?;
        Ok((
            OriginalWorkflowCandidate {
                data,
                instance: self.instance,
                lineage: self.lineage,
                subject: self.subject,
            },
            access,
        ))
    }
}
