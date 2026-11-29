//! Admit bootstrap meaning and activation at the actual selected World root.
use super::super::{WorthQueryPrimaryGraphBootstrap, WorthQueryPrimaryGraphPublication};
use super::{
    codec, recovery_denial as denial, request, WorthQueryPrimaryGraphInstallationDenial as Denial,
};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    AspectFieldLocator, AspectValue, ContractValidatedAspectValueView, StructAspectValue,
};
use worth_query_declaration::facade::application_program::ApplicationProgramRevision;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledApplicationSchema, WorthQueryProgramSupportRoster,
};
use worth_relational::facade::{
    history::CommitId,
    identity::{EntityId, VersionId},
    runtime::{RelationalRuntime, VisibilityProjectionView},
};
use worth_runtime_world::facade::ProductBranchObservation;

mod transition;

struct DecodedCompletion {
    binding: codec::BootstrapInstallationBinding,
    terminal: CommitId,
    created: VersionId,
    counts: [usize; 5],
}

pub(in crate::domain_computation::primary_graph) fn readmit<Schema: ApplicationSchema>(
    bootstrap: &WorthQueryPrimaryGraphBootstrap<Schema>,
    phase: &super::super::super::WorthQueryBootstrapAdvancementPhase<'_>,
    installed: &WorthQueryInstalledApplicationSchema<Schema>,
    roster: &WorthQueryProgramSupportRoster<Schema>,
    selected: &ApplicationProgramRevision,
    root: &ProductBranchObservation,
    transition: Option<
        &worth_proof::AdmittedHomeProgramTransitionSuccessor<
            worth_foundational::facade::HomeProgramTransitionInstallationBinding,
        >,
    >,
    metadata_authority: Option<
        &worth_relational::facade::durability::HomeReadmissionMetadataAuthority,
    >,
) -> Result<WorthQueryPrimaryGraphPublication, Denial> {
    let execution = phase.execution_request();
    bootstrap
        .graph
        .integration_handle()
        .with_runtime(&execution, |native| {
            let expected = transition::expected_binding(native, installed, selected, transition)?;
            let basis = root.basis().relational_basis();
            let (terminal, counts, activation) = match metadata_authority {
                Some(authority) => {
                    let view = native
                        .read_truth()
                        .project_home_readmission_metadata(authority, &basis.observation())
                        .map_err(|cause| {
                            denial(format!("Home completion selected basis denied: {cause:?}"))
                        })?;
                    let rows = view
                        .bounded_entities_of_kind(
                            &execution,
                            bootstrap.graph.layout_ref().bootstrap_publication.kind,
                            usize::MAX,
                        )
                        .map_err(map_metadata_read_denial)?
                        .map_err(|_| denial("Home completion scan exceeded its bound"))?;
                    let DecodedCompletion {
                        binding,
                        terminal,
                        created,
                        counts,
                    } = decode_selected_rows(rows, bootstrap.graph.layout_ref(), &execution)?;
                    admit_binding(roster, selected, binding, expected)?;
                    admit_receipts(native, terminal, created)?;
                    let activation =
                        admit_activation_home_readmission(bootstrap, &view, &execution, roster)?;
                    (terminal, counts, activation)
                }
                None => {
                    let view = native
                        .read_truth()
                        .project_observation(&basis.observation())
                        .map_err(|cause| {
                            denial(format!("Home completion selected basis denied: {cause:?}"))
                        })?;
                    let rows = view
                        .bounded_entities_of_kind(
                            &execution,
                            bootstrap.graph.layout_ref().bootstrap_publication.kind,
                            usize::MAX,
                        )
                        .map_err(super::super::request_read_denial::read)?
                        .map_err(|_| denial("Home completion scan exceeded its bound"))?;
                    let DecodedCompletion {
                        binding,
                        terminal,
                        created,
                        counts,
                    } = decode_selected_rows(rows, bootstrap.graph.layout_ref(), &execution)?;
                    admit_binding(roster, selected, binding, expected)?;
                    admit_receipts(native, terminal, created)?;
                    let activation = admit_activation(bootstrap, &view, &execution, roster)?;
                    (terminal, counts, activation)
                }
            };
            let publication = publication(installed, terminal, counts);
            let cell = bootstrap
                .program_activation
                .as_ref()
                .ok_or_else(|| denial("Home activation cell is missing"))?;
            execution.consult().map_err(request)?;
            match cell.published() {
                None => cell
                    .publish(activation)
                    .map_err(|_| denial("Home activation was already published"))?,
                Some(published) if transition.is_some() && published == activation => (),
                Some(_) => return Err(denial(
                    "Home activation was already published outside this acknowledged transition",
                )),
            }
            Ok(publication)
        })
}

pub(in crate::domain_computation::primary_graph) enum RecoveredBootstrapPublication {
    Incomplete,
    Completed,
}

pub(in crate::domain_computation::primary_graph) fn inspect_native_completion<
    Schema: ApplicationSchema,
>(
    native: &RelationalRuntime,
    layout: &super::super::super::schema_layout::WorthQueryPrimaryGraphLayout,
    installed: &WorthQueryInstalledApplicationSchema<Schema>,
    selected: &ApplicationProgramRevision,
    transition: Option<
        &worth_proof::AdmittedHomeProgramTransitionSuccessor<
            worth_foundational::facade::HomeProgramTransitionInstallationBinding,
        >,
    >,
    execution: &ExecutionRequest<'_, '_>,
    metadata_authority: &worth_relational::facade::durability::HomeReadmissionMetadataAuthority,
) -> Result<RecoveredBootstrapPublication, Denial> {
    let expected = transition::expected_binding(native, installed, selected, transition)?;
    let (_, basis) = native
        .observe_branch(&native.main_branch_identity())
        .map_err(|cause| denial(format!("Home completion Native basis denied: {cause:?}")))?;
    let view = native
        .read_truth()
        .project_home_readmission_metadata(metadata_authority, &basis.observation())
        .map_err(|cause| denial(format!("Home completion Native view denied: {cause:?}")))?;
    let rows = view
        .bounded_entities_of_kind(execution, layout.bootstrap_publication.kind, usize::MAX)
        .map_err(map_metadata_read_denial)?
        .map_err(|_| denial("Home completion scan exceeded its bound"))?;
    match decode_optional_selected_rows(rows, layout, execution)? {
        None => Ok(RecoveredBootstrapPublication::Incomplete),
        Some(completion) => {
            if completion.binding != expected {
                return Err(denial(
                    "Home completion binding is foreign: installed package/schema mismatch",
                ));
            }
            admit_receipts(native, completion.terminal, completion.created)?;
            Ok(RecoveredBootstrapPublication::Completed)
        }
    }
}

fn decode_selected_rows(
    rows: worth_relational::facade::runtime::BoundedEntityKindTruthRead,
    graph_layout: &super::super::super::schema_layout::WorthQueryPrimaryGraphLayout,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<DecodedCompletion, Denial> {
    decode_optional_selected_rows(rows, graph_layout, execution)?
        .ok_or_else(|| denial("Home root must contain exactly one bootstrap completion record"))
}

fn decode_optional_selected_rows(
    rows: worth_relational::facade::runtime::BoundedEntityKindTruthRead,
    graph_layout: &super::super::super::schema_layout::WorthQueryPrimaryGraphLayout,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<Option<DecodedCompletion>, Denial> {
    let layout = &graph_layout.bootstrap_publication;
    if rows.records().is_empty() {
        return Ok(None);
    }
    let [row] = rows.records() else {
        return Err(denial(
            "Home root must contain exactly one bootstrap completion record",
        ));
    };
    let state = row
        .authoritative_aspect_state
        .as_ref()
        .ok_or_else(|| denial("Home completion state is missing"))?;
    let aspect = state
        .get(layout.fields[0].aspect().aspect_key())
        .ok_or_else(|| denial("Home completion aspect is missing"))?;
    let ContractValidatedAspectValueView::Struct(fields) = aspect.view() else {
        return Err(denial("Home completion aspect has foreign shape"));
    };
    if numeric_field(fields, &layout.fields[0])? != 2 {
        return Err(denial("Home bootstrap completion format is unsupported"));
    }
    let binding = required_field(fields, &layout.fields[1])?
        .raw_text()
        .ok_or_else(|| denial("Home completion binding has foreign shape"))?;
    let count = |index| {
        usize::try_from(numeric_field(fields, &layout.fields[index])?)
            .map_err(|_| denial("Home completion count exceeds this host"))
    };
    let counts = [count(3)?, count(4)?, count(5)?, count(6)?, count(7)?];
    let terminal = CommitId(numeric_field(fields, &layout.fields[2])?);
    let binding = codec::decode(binding, execution)?;
    Ok(Some(DecodedCompletion {
        binding,
        terminal,
        created: row.created_at_version,
        counts,
    }))
}

fn required_field<'a>(
    fields: &'a StructAspectValue,
    locator: &AspectFieldLocator,
) -> Result<&'a AspectValue, Denial> {
    fields
        .get(
            locator
                .field_path()
                .fields()
                .first()
                .expect("installed completion field"),
        )
        .ok_or_else(|| denial("Home completion required field is missing"))
}
fn numeric_field(fields: &StructAspectValue, locator: &AspectFieldLocator) -> Result<u64, Denial> {
    match required_field(fields, locator)? {
        AspectValue::UInt64(value) => Ok(*value),
        _ => Err(denial("Home completion numeric field has foreign shape")),
    }
}
fn admit_binding<Schema: ApplicationSchema>(
    roster: &WorthQueryProgramSupportRoster<Schema>,
    selected: &ApplicationProgramRevision,
    binding: codec::BootstrapInstallationBinding,
    expected: codec::BootstrapInstallationBinding,
) -> Result<(), Denial> {
    if binding != expected {
        return Err(denial(
            "Home completion binding is foreign: installed package/schema mismatch",
        ));
    }
    if !roster
        .entries()
        .iter()
        .any(|entry| entry.revision() == selected)
    {
        return Err(denial("Home completion selected program is not rostered"));
    }
    Ok(())
}
fn admit_receipts(
    native: &RelationalRuntime,
    terminal: CommitId,
    created: VersionId,
) -> Result<(), Denial> {
    let terminal_receipt = native
        .history()
        .immutable_commit_receipt(terminal)
        .ok_or_else(|| denial("Home terminal bootstrap receipt is missing"))?;
    let creation = native
        .history()
        .immutable_commit_receipt_for_version(created)
        .ok_or_else(|| denial("Home completion creation receipt is missing"))?;
    // The selected World's branch inherits the completion record through
    // Native visibility. The creation receipt still belongs to the original
    // Native main branch even when World adopts a successor branch.
    if creation.parents.as_slice() != [terminal]
        || creation.branch_id != *native.main_branch_identity().branch_id()
        || terminal_receipt.branch_id != creation.branch_id
    {
        return Err(denial(
            "Home completion does not succeed its actual terminal bootstrap on the original Native branch",
        ));
    }
    Ok(())
}
fn admit_activation<Schema: ApplicationSchema>(
    bootstrap: &WorthQueryPrimaryGraphBootstrap<Schema>,
    view: &VisibilityProjectionView,
    execution: &ExecutionRequest<'_, '_>,
    roster: &WorthQueryProgramSupportRoster<Schema>,
) -> Result<EntityId, Denial> {
    super::super::program_activation_recovery::read_activation(
        execution,
        view,
        bootstrap.graph.layout_ref().program_activation(),
        usize::MAX,
        "Home root does not activate its admitted program",
        |rendering| {
            roster.entries().iter().any(|entry| {
                *rendering
                    == super::super::super::program_occurrence::program_revision_rendering(
                        entry.revision(),
                    )
            })
        },
    )
    .map(|(identity, _)| identity)
}
fn admit_activation_home_readmission<Schema: ApplicationSchema>(
    bootstrap: &WorthQueryPrimaryGraphBootstrap<Schema>,
    view: &worth_relational::facade::runtime::HomeReadmissionMetadataView<'_>,
    execution: &ExecutionRequest<'_, '_>,
    roster: &WorthQueryProgramSupportRoster<Schema>,
) -> Result<EntityId, Denial> {
    super::super::program_activation_recovery::read_activation_home_readmission(
        execution,
        view,
        bootstrap.graph.layout_ref().program_activation(),
        usize::MAX,
        "Home root does not activate its admitted program",
        |rendering| {
            roster.entries().iter().any(|entry| {
                *rendering
                    == super::super::super::program_occurrence::program_revision_rendering(
                        entry.revision(),
                    )
            })
        },
    )
    .map(|(identity, _)| identity)
}

fn map_metadata_read_denial(
    cause: worth_relational::facade::runtime::HomeReadmissionMetadataReadDenial,
) -> Denial {
    use worth_relational::facade::runtime::HomeReadmissionMetadataReadDenial as ReadDenial;
    match cause {
        ReadDenial::Execution(cause) => super::super::request_read_denial::read(cause),
        ReadDenial::PhaseClosed => denial("Home readmission metadata phase already closed"),
        ReadDenial::KindNotAdmitted(kind) => denial(format!(
            "Home readmission metadata kind {} is not admitted",
            kind.0
        )),
    }
}
fn publication<Schema: ApplicationSchema>(
    installed: &WorthQueryInstalledApplicationSchema<Schema>,
    terminal: CommitId,
    counts: [usize; 5],
) -> WorthQueryPrimaryGraphPublication {
    let [principal_binding_count, identity_index_count, application_equality_index_count, policy_entity_count, policy_relation_count] =
        counts;
    <WorthQueryPrimaryGraphPublication as worth_query_execution_lineage::facade::ports::PrimaryGraphPublicationInternalPort>::from_parts(
        installed.binding_identity().clone(),
        principal_binding_count,
        identity_index_count,
        application_equality_index_count,
        policy_entity_count,
        policy_relation_count,
        terminal,
    )
}
