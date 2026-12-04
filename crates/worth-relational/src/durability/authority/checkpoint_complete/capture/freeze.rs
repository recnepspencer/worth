//! Freeze the Complete producer roots under one configuration and publication epoch.
use super::super::current_metadata::FrozenCurrentCheckpointMetadata;
use super::{Denial, FrozenCompleteMetadata, FrozenOriginalInputs};
use crate::runtime::RelationalRuntime;
use worth_execution::ExecutionRequest;
use worth_relational_contracts::internal_port::symbols::data::string_interner::StringInternerOwnerPort as _;

pub(in super::super) fn capture(
    runtime: &RelationalRuntime,
    request: &ExecutionRequest<'_, '_>,
) -> Result<FrozenCompleteMetadata, Denial> {
    let binding = runtime.configuration_binding();
    let configuration = binding.operation();
    let routes = runtime.history.canonical_checkpoint_gate();
    let (mut snapshot, (retained, _retained_memory)) = routes
        .with_checkpoint_selection(|selection| {
            let original = FrozenOriginalInputs::capture(
                &runtime.history,
                || {
                    runtime
                        .history
                        .capture_original_branch_schema_inputs(request)
                },
                runtime.durability.checkpoint_selection(),
                runtime.durability.cold_source(),
                &runtime.services.symbols,
                selection.selected_receipt(),
                selection.covered_transitions(),
                request,
            )?;
            let FrozenCurrentCheckpointMetadata {
                branches,
                components,
                identity,
                main_cell,
            } = FrozenCurrentCheckpointMetadata::capture(
                &runtime.history,
                &runtime.record_identity,
                request,
                &configuration.config.execution.runtime_name,
                &configuration.config.history.main_branch,
            )?;
            let retained = runtime
                .history
                .capture_checkpoint_root_commits(components.selected_commits(), request)
                .map_err(|cause| Denial::Request(cause.into()))?;
            let lineage_naming = runtime.lineage.freeze_naming();
            let indexes = runtime.indexes.checkpoint_inputs_for_request(request)?;
            let symbol_frontier = runtime
                .services
                .symbols
                .with_read(|symbols| symbols.identity_frontier());
            Ok::<_, Denial>((
                FrozenCompleteMetadata {
                    original,
                    branches,
                    components,
                    identity,
                    lineage_naming,
                    indexes,
                    symbol_frontier,
                    main_cell,
                },
                retained,
            ))
        })
        .map_err(super::super::super::checkpointing::checkpoint_admission_error)??;
    drop(configuration);
    // No protected provider callback, journal read or reconstruction was
    // performed while either of the original logical epochs was held.
    snapshot
        .lineage_naming
        .reclaim_unselected_groups(&retained)
        .map_err(|cause| {
            use worth_relational_contracts::internal_port::durability::data::recovery_errors::{
                DurabilityError, RecoveryFailureClass,
            };
            Denial::Durability(DurabilityError::new(
                RecoveryFailureClass::ColdStorageUnavailable,
                format!("group replacement capture: {cause:?}"),
            ))
        })?;
    Ok(snapshot)
}
