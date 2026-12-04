use std::{marker::PhantomData, sync::Arc};
use worth_query_installation::facade::ApplicationSchemaBindingIdentity;

use super::super::{
    schema_layout::WorthQueryPrimaryGraphLayout, WorthQueryInstalledEntityResolutionContext,
    WorthQueryPrimaryGraphIntegrationHandle,
};
use crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity;
use worth_query_installation::facade::ApplicationSchema;

use super::super::{
    WorthQueryApplicationOperationInvariantProjectionReader, WorthQueryInvariantEntityIdentity,
    WorthQueryOperationProjectionDenial,
};
use super::outcome::{
    metadata, WorthQueryOrdinaryReadBatch, WorthQueryOrdinaryReadProjection,
    WorthQueryOrdinaryReadVersion,
};
use crate::ports::TypedAdmittedOperationPort;

/// Installation-minted authority for application projections.
///
/// The application composition root may retain this while it owns the
/// move-only primary-graph bootstrap. Ordinary consumers cannot construct it
/// from runtime identities or application admissions.
pub struct WorthQueryApplicationProjectionAuthority<Schema> {
    pub(in crate::domain_computation::primary_graph) installed_operations:
        Arc<worth_query_installation::facade::InstalledOperationCatalog>,
    pub(in crate::domain_computation::primary_graph) graph: WorthQueryPrimaryGraphIntegrationHandle,
    pub(in crate::domain_computation::primary_graph) layout: Arc<WorthQueryPrimaryGraphLayout>,
    pub(in crate::domain_computation::primary_graph) runtime_authority:
        WorthQueryRuntimeAuthorityIdentity,
    pub(in crate::domain_computation::primary_graph) binding_identity:
        ApplicationSchemaBindingIdentity,
    pub(in crate::domain_computation::primary_graph) entity_resolution:
        WorthQueryInstalledEntityResolutionContext,
    pub(in crate::domain_computation::primary_graph) authority_identity: u64,
    pub(in crate::domain_computation::primary_graph) value_bindings:
        worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
    pub(in crate::domain_computation::primary_graph) program_activation:
        Option<super::super::program_occurrence::WorthQueryProgramActivationCell>,
    pub(in crate::domain_computation::primary_graph) _schema: PhantomData<fn() -> Schema>,
}

/// An operation projection that can read the admitted snapshot without issuing targets.
///
/// ```compile_fail,E0599
/// use worth_query_execution_lineage::facade::primary_graph::{
///     ordinary_read::projection::InspectProjectionReader, WorthQueryInvariantEntityIdentity,
/// };
/// use worth_query_declaration::facade::application_schema::ApplicationSchema;
/// fn cannot_issue_target<S: ApplicationSchema, O, E>(
///     reader: &InspectProjectionReader<'_, '_, S, O>,
///     entity: &WorthQueryInvariantEntityIdentity<S, E>,
/// ) {
///     let _ = reader.mutation_target(entity);
/// }
/// ```
///
/// ```compile_fail,E0599
/// use worth_query_execution_lineage::facade::primary_graph::{
///     fragment_view::ObservedEntity, ordinary_read::projection::InspectProjectionReader,
/// };
/// use worth_query_declaration::facade::application_schema::{ApplicationSchema, fragment::{Entity, Fragment}};
/// fn cannot_issue_fragment_target<S: ApplicationSchema, O, F: Fragment, E: Entity>(
///     reader: &mut InspectProjectionReader<'_, '_, S, O>,
///     fragment: F,
///     observed: &ObservedEntity<E>,
/// ) {
///     let view = reader.fragment(fragment).unwrap();
///     let _ = view.target(observed);
/// }
/// ```
pub type InspectProjectionReader<'reader, 'runtime, Schema, Operation> =
    WorthQueryApplicationOperationInvariantProjectionReader<
        'reader,
        'runtime,
        Schema,
        Operation,
        false,
    >;

impl<Schema> WorthQueryApplicationProjectionAuthority<Schema>
where
    Schema: ApplicationSchema,
{
    /// Revision-neutral readings installed by the graph's configured contributions.
    pub fn readings(&self) -> Option<&super::WorthQueryReadingTable> {
        self.graph.readings()
    }

    pub fn read_admitted_operation<A, Output>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        admission: &A,
        projection: impl FnOnce(
            &mut InspectProjectionReader<'_, '_, Schema, A::Operation>,
            &WorthQueryInvariantEntityIdentity<Schema, A::Scope>,
        ) -> WorthQueryOrdinaryReadBatch<Output>,
    ) -> Result<WorthQueryOrdinaryReadProjection<Output>, WorthQueryOperationProjectionDenial>
    where
        A: TypedAdmittedOperationPort<Schema>,
    {
        let completed = self.project_admitted_operation_in_mode(
            phase,
            admission,
            |reader, root| {
                let version =
                    WorthQueryOrdinaryReadVersion::from_provider_version(reader.version().0);
                (projection(reader, root), version)
            },
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )?;
        let ((batch, version), snapshot, work) = completed.into_parts();
        drop(snapshot);
        let (output, result_count, truncated) = batch.into_parts();
        Ok(WorthQueryOrdinaryReadProjection::new(
            output,
            metadata(
                version,
                work,
                result_count,
                truncated,
                self.graph.installation_contract_digest(),
            ),
        ))
    }
}
