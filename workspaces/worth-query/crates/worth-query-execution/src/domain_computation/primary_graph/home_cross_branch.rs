//! Installs a cross-branch projection on an opened Home.
//!
//! Every installed branch head is mapped again (reconstructive, once per open),
//! the journaled reachability entries are checked against that rebuild, and
//! the projection becomes the World's head-move admission.
use super::home_environments::{home_branch_observation, home_product_branch};
use super::home_world_management::home_world_ports;
use super::WorthQueryPrimaryGraphApplicationRuntime;
use crate::facade::application_installation::GlobalQueryApplication;
use std::collections::HashMap;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    AspectFieldLocator, AspectValue, ContractValidatedAspectValueView,
};
use worth_query_declaration::facade::cross_branch_projection::{
    CrossBranchFieldDenial, CrossBranchFieldSource, CrossBranchGlobal, CrossBranchGlobalSource,
    CrossBranchInvariantRefusal, CrossBranchProjectionRow, CrossBranchRowFields, EntityId,
    WorthCrossBranchProjectionSpec,
};
use worth_query_execution_query::facade::primary_graph::cross_branch::{
    rebuild_heads, rebuild_selection, verify_journal, CrossBranchGlobalPort, GlobalJudge,
    WorthQueryCrossBranchProjection,
};

/// Why a projection was not installed. Nothing was installed.
#[derive(Debug)]
pub enum WorthQueryCrossBranchInstallDenial {
    BranchInventory,
    BranchHead,
    ProjectedEntityNotInstalled,
    HeadRead,
    Rebuild(CrossBranchInvariantRefusal),
    WorldAlreadyAdmitting,
}

/// Rebuilds `projection` from every installed head and installs it.
pub fn install_cross_branch_projection<S, P>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    global: Option<&Arc<GlobalQueryApplication<S>>>,
    projection: &Arc<WorthQueryCrossBranchProjection<P>>,
    journaled: Vec<Vec<u8>>,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<(), WorthQueryCrossBranchInstallDenial>
where
    P: WorthCrossBranchProjectionSpec + Send + Sync + 'static,
{
    use WorthQueryCrossBranchInstallDenial as Denial;
    let ports = home_world_ports(application);
    let installed = ports
        .observation_port()
        .installed_product_branches(execution)
        .map_err(|_| Denial::BranchInventory)?;
    let mut heads = Vec::new();
    for branch in installed.branches() {
        let head = home_branch_observation(
            application,
            home_product_branch(branch.lifecycle_incarnation()),
        )
        .map_err(|_| Denial::BranchHead)?;
        heads.push(head);
    }
    let handle = application
        .inner
        .retain_primary_graph_integration_handle()
        .ok_or(Denial::HeadRead)?;
    let rebuilt = handle.with_query_runtime(execution, |runtime, layout| {
        let entity = <P::Row as CrossBranchProjectionRow>::ENTITY;
        let kind = layout
            .entity_kind(entity)
            .ok_or(Denial::ProjectedEntityNotInstalled)?;
        let fields: HashMap<(String, String), AspectFieldLocator> = layout
            .entity_fields(entity)
            .map(|field| {
                (
                    (field.aspect.to_owned(), field.field.to_owned()),
                    field.locator.clone(),
                )
            })
            .collect();
        let mut selections = Vec::with_capacity(heads.len());
        for head in &heads {
            let basis = head.basis().relational_basis();
            let view = runtime
                .read_truth()
                .project_observation(&basis.observation())
                .map_err(|_| Denial::HeadRead)?;
            let records = view
                .bounded_entities_of_kind(execution, kind, usize::MAX)
                .map_err(|_| Denial::HeadRead)?
                .map_err(|_| Denial::HeadRead)?;
            let mut rows = Vec::new();
            for record in records.records() {
                if record.lifecycle != worth_relational::facade::storage::RecordLifecycleState::Live
                {
                    continue;
                }
                let source = RecordFields {
                    state: record.authoritative_aspect_state.as_ref(),
                    fields: &fields,
                };
                let row = P::Row::decode(&CrossBranchRowFields::new(&source))
                    .map_err(|_| Denial::HeadRead)?;
                let id = record.entity_id;
                let entity = EntityId::new(
                    worth_foundational::facade::PartitionId(id.partition_value()),
                    id.local_slot_value(),
                    id.generation_value(),
                );
                rows.push((entity, row));
            }
            let selection = rebuild_selection::<P>(rows).map_err(Denial::Rebuild)?;
            let branch = worth_runtime_world::facade::observed_branch(basis);
            selections.push((branch, head.selected_commit().clone(), selection));
        }
        Ok(selections)
    })?;
    let heads = rebuild_heads::<P>(rebuilt).map_err(Denial::Rebuild)?;
    verify_journal::<P>(&heads, journaled).map_err(Denial::Rebuild)?;
    let port: Arc<dyn CrossBranchGlobalPort> = match global {
        Some(global) => global.cross_branch_reads(),
        None => Arc::new(worth_query_execution_query::facade::primary_graph::cross_branch::NoGlobalRecords),
    };
    projection.install(heads, port).map_err(Denial::Rebuild)?;
    if !ports
        .branch_port()
        .install_head_move_provider(projection.clone())
    {
        return Err(Denial::WorldAlreadyAdmitting);
    }
    Ok(())
}

struct RecordFields<'a> {
    state: Option<&'a worth_foundational::facade::AuthoritativeRecordAspectState>,
    fields: &'a HashMap<(String, String), AspectFieldLocator>,
}

impl CrossBranchFieldSource for RecordFields<'_> {
    fn value(
        &self,
        aspect: &str,
        field: &str,
    ) -> Result<Option<AspectValue>, CrossBranchFieldDenial> {
        let locator = self
            .fields
            .get(&(aspect.to_owned(), field.to_owned()))
            .ok_or(CrossBranchFieldDenial::Unavailable(
                "undeclared projection field",
            ))?;
        let Some(value) = self
            .state
            .and_then(|state| state.get(locator.aspect().aspect_key()))
        else {
            return Ok(None);
        };
        Ok(match value.view() {
            ContractValidatedAspectValueView::Scalar(value) => Some(value.clone()),
            ContractValidatedAspectValueView::Struct(fields) => locator
                .field_path()
                .fields()
                .first()
                .and_then(|key| fields.get(key))
                .cloned(),
        })
    }
}
