//! Installs a cross-branch projection on an opened Home.
//!
//! Every installed branch head is mapped again (reconstructive, once per open),
//! the journaled reachability entries are checked against that rebuild, and
//! the projection becomes the World's head-move admission.
use super::home_environments::{home_branch_observation, home_product_branch};
use super::home_world_management::home_world_ports;
use super::WorthQueryPrimaryGraphApplicationRuntime;
use crate::facade::application_installation::GlobalQueryApplication;
use std::sync::Arc;
pub(crate) mod blobs;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::cross_branch_projection::{
    CrossBranchInvariantRefusal, CrossBranchProjectionRow, WorthCrossBranchProjectionSpec,
};
use worth_query_execution_query::facade::primary_graph::cross_branch::{
    map_head, rebuild_heads, verify_journal, CrossBranchCustody, CrossBranchGlobalPort,
    CrossBranchJournalCheck, PendingCrossBranchInstall, ProjectedFields, ProjectedHeadLoader,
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
    /// The key's global record is not the scope of the projection's ability.
    KeyScopeMismatch,
    WorldAlreadyAdmitting,
}

/// Rebuilds `projection` from every installed head and installs it,
/// reporting how far the journal had fallen behind that rebuild.
pub fn install_cross_branch_projection<S, P>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    global: Option<&Arc<GlobalQueryApplication<S>>>,
    projection: &Arc<WorthQueryCrossBranchProjection<P>>,
    journaled: Vec<Vec<u8>>,
    execution: &ExecutionRequest<'_, '_>,
    register: impl FnOnce(
        Arc<dyn worth_runtime_world::facade::RuntimeWorldHeadMoveProvider>,
        Box<dyn FnOnce() + 'static>,
    ) -> bool,
) -> Result<CrossBranchJournalCheck, WorthQueryCrossBranchInstallDenial>
where
    S: 'static,
    P: WorthCrossBranchProjectionSpec + Send + Sync + 'static,
{
    use WorthQueryCrossBranchInstallDenial as Denial;
    if projection
        .key_scope_names()
        .is_some_and(|(entity, _, _)| entity != P::ABILITY.scope())
    {
        return Err(Denial::KeyScopeMismatch);
    }
    let heads = installed_heads(application, execution)?;
    let handle = application
        .inner
        .retain_primary_graph_integration_handle()
        .ok_or(Denial::HeadRead)?;
    let (rebuilt, loader) = handle.with_query_runtime(execution, |runtime, layout| {
        let entity = <P::Row as CrossBranchProjectionRow>::ENTITY;
        let kind = layout
            .entity_kind(entity)
            .ok_or(Denial::ProjectedEntityNotInstalled)?;
        let fields: ProjectedFields = layout
            .entity_fields(entity)
            .map(|field| {
                (
                    (field.aspect.to_owned(), field.field.to_owned()),
                    field.locator.clone(),
                )
            })
            .collect();
        let mut observed = Vec::with_capacity(heads.len());
        for head in &heads {
            let basis = head.basis().relational_basis();
            let selection =
                map_head::<P>(runtime, execution, basis, kind, &fields).map_err(Denial::Rebuild)?;
            let branch = worth_runtime_world::facade::observed_branch(basis);
            let generation = basis.descriptor().reference().generation();
            observed.push((generation, (branch, *head.selected_commit(), selection)));
        }
        // Product references sharing one Relational branch (exact reuse) may
        // pin older heads. The branch's live selection is the head observed at
        // its latest reference generation, which every commit, undo and redo
        // advances, so an undone head never outranks the branch's live one.
        observed.sort_by_key(|(generation, _)| std::cmp::Reverse(*generation));
        let selections: Vec<_> = observed.into_iter().map(|(_, head)| head).collect();
        let loader = ProjectedHeadLoader::new(handle.weak_relational_runtime(), kind, fields);
        Ok((selections, loader))
    })?;
    let heads = rebuild_heads::<P>(rebuilt).map_err(Denial::Rebuild)?;
    let checked = verify_journal::<P>(&heads, journaled).map_err(Denial::Rebuild)?;
    let port: Arc<dyn CrossBranchGlobalPort> = match global {
        Some(global) => global.cross_branch_reads(),
        None => Arc::new(
            worth_query_execution_query::facade::primary_graph::cross_branch::NoGlobalRecords,
        ),
    };
    // Dropped unconfirmed on any refusal below, the install is withdrawn.
    let pending: PendingCrossBranchInstall<P> = projection
        .install(heads, port, loader)
        .map_err(Denial::Rebuild)?;
    let projection = Arc::clone(projection);
    let global = global.filter(|_| projection.key_scope_names().is_some()).cloned();
    if !register(projection.clone(), Box::new(move || {
        pending.confirm();
        if let Some(global) = global {
            global.register_cross_branch_custody(projection);
        }
    })) {
        return Err(Denial::WorldAlreadyAdmitting);
    }
    Ok(checked)
}

pub(super) fn installed_heads<S>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<
    Vec<worth_runtime_world::facade::ProductBranchObservation>,
    WorthQueryCrossBranchInstallDenial,
> {
    use WorthQueryCrossBranchInstallDenial as Denial;
    let ports = home_world_ports(application);
    let installed = ports
        .observation_port()
        .installed_product_branches(execution)
        .map_err(|_| Denial::BranchInventory)?;
    let mut heads = Vec::new();
    for branch in installed.branches() {
        // An archived reference keeps its head and so its contributions.
        let head = if branch.is_archived() {
            ports
                .branch_port()
                .observe_archived_branch(execution, branch.lifecycle_incarnation())
                .map_err(|_| Denial::BranchHead)?
        } else {
            home_branch_observation(
                application,
                home_product_branch(branch.lifecycle_incarnation()),
            )
            .map_err(|_| Denial::BranchHead)?
        };
        heads.push(head);
    }
    Ok(heads)
}
