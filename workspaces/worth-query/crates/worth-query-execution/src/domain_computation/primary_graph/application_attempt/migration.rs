use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_execution_attempt::facade::ports::EffectProgramMethodsInternalPort as _;
use crate::domain_computation::primary_graph::application_attempt::effect_program::installed_reentry::EffectProgramInstalledEntryExt as _;
use worth_runtime_world::facade::ProductBranchObservation;

use super::effect_program::WorthQueryApplicationRealizedEffect;
use super::provider_binding::prepare_program_migration_batch;
use super::WorthQueryApplicationEffectProgram;
use crate::domain_computation::primary_graph::{
    WorthQueryPrimaryGraphApplicationRuntime, WorthQueryProgramMigrationPreparationDenial,
};

pub fn prepare_program_migration_effects<Schema, Operation, Input, Scope>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    program: WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
) -> Result<
    (
        ProductBranchObservation,
        worth_relational::facade::transactions::WorkerIntentBatch,
        usize,
    ),
    WorthQueryProgramMigrationPreparationDenial,
>
where
    Schema: worth_query_declaration::facade::application_schema::ApplicationSchema,
{
    program
        .refuse_stale_home_authority(
            application
                .inner
                .runtime
                .product_runtime_ref()
                .owner_ref()
                .owner_identity(),
        )
        .map_err(|cause| {
            WorthQueryProgramMigrationPreparationDenial::Candidate(
                worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial::request_authority_lost(cause),
            )
        })?;
    if !program.belongs_to_application(
        application.inner.runtime.authority_identity(),
        &application.inner.installed_schema.binding_identity(),
    ) {
        return Err(WorthQueryProgramMigrationPreparationDenial::ForeignCandidate);
    }
    program
        .validate_installed_entry(
            &application.inner.runtime,
            &application.inner.installed_schema.binding_identity(),
        )
        .and_then(|()| program.validate_current_authority())
        .map_err(|denial| {
            WorthQueryProgramMigrationPreparationDenial::Candidate(
                worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial::request_authority_lost(denial),
            )
        })?;
    use worth_query_execution_attempt::facade::ports::{
        CompleteReadSetInternalPort as _, EffectProgramInternalPort as _, EffectProgramParts,
    };
    // Adoption lowers effects without ordinary signing publication. A signed
    // body must never lose its deferred slot/proof by entering that lane.
    if program.read_set().signed_creation().is_some() {
        return Err(
            WorthQueryProgramMigrationPreparationDenial::UnsupportedPosture(
                "program migration cannot publish signed creations",
            ),
        );
    }
    if program.read_set().workflow_succession_binding().is_some()
        || program
            .read_set()
            .admission()
            .allowed_graph_contract()
            .body()
            .is_some_and(|body| body.succession().is_some())
    {
        return Err(
            WorthQueryProgramMigrationPreparationDenial::UnsupportedPosture(
                "program migration cannot publish workflow succession",
            ),
        );
    }
    if program.read_set().workflow_birth_binding().is_some()
        || program
            .read_set()
            .admission()
            .allowed_graph_contract()
            .body()
            .and_then(|body| body.creation())
            .and_then(|creation| creation.enrollment())
            .is_some()
    {
        return Err(
            WorthQueryProgramMigrationPreparationDenial::UnsupportedPosture(
                "program migration cannot publish workflow births",
            ),
        );
    }
    if !program
        .read_set()
        .lease()
        .layout
        .signing_lifecycle
        .is_empty()
        && !program.effects().is_empty()
    {
        return Err(
            WorthQueryProgramMigrationPreparationDenial::UnsupportedPosture(
                "program migration cannot bypass signing lifecycle consequences",
            ),
        );
    }
    let EffectProgramParts {
        inbound_completion,
        synchronous_outputs,
        authored_stages,
        producer_round_limits: _,
        read_set,
        effects,
        conditional_definition,
        effect_posture,
        output_correspondence,
        persistent_names,
        retain_output_demand_observation,
        retain_client_observation,
        producer_required_invariants,
        output_currentness_facts,
        content_attachments,
    } = program.into_parts();
    let read_set = read_set.into_parts();

    if inbound_completion.is_some()
        || !authored_stages.is_empty()
        || !synchronous_outputs.is_empty()
    {
        return Err(
            WorthQueryProgramMigrationPreparationDenial::UnsupportedPosture(
                "program migration cannot transfer a pending synchronous graph",
            ),
        );
    }
    if !content_attachments.is_empty() {
        return Err(
            WorthQueryProgramMigrationPreparationDenial::UnsupportedPosture(
                "program migration cannot transfer staged content custody",
            ),
        );
    }
    if !persistent_names.is_empty() {
        return Err(
            WorthQueryProgramMigrationPreparationDenial::UnsupportedPosture(
                "program migration cannot declare persistent-name outputs",
            ),
        );
    }
    let contracts = read_set.admission.allowed_graph_contract();
    if contracts.external_effect().is_declared() {
        return Err(
            WorthQueryProgramMigrationPreparationDenial::UnsupportedPosture(
                "program migration cannot perform an external effect",
            ),
        );
    }
    if contracts.aftermath().is_some() {
        return Err(
            WorthQueryProgramMigrationPreparationDenial::UnsupportedPosture(
                "program migration cannot own an aftermath contract",
            ),
        );
    }
    if conditional_definition.is_some() {
        return Err(
            WorthQueryProgramMigrationPreparationDenial::UnsupportedPosture(
                "program migration cannot advance a conditional definition",
            ),
        );
    }
    if effect_posture.includes_platform() {
        return Err(
            WorthQueryProgramMigrationPreparationDenial::UnsupportedPosture(
                "program migration cannot author platform effects",
            ),
        );
    }
    if effects
        .iter()
        .any(|effect| matches!(effect, WorthQueryApplicationRealizedEffect::Emit(_)))
    {
        return Err(
            WorthQueryProgramMigrationPreparationDenial::UnsupportedPosture(
                "program migration cannot emit application output",
            ),
        );
    }
    if !output_correspondence.is_empty()
        || retain_output_demand_observation
        || retain_client_observation
        || !producer_required_invariants.is_empty()
        || output_currentness_facts.is_some()
    {
        return Err(
            WorthQueryProgramMigrationPreparationDenial::UnsupportedPosture(
                "program migration cannot participate in output production",
            ),
        );
    }

    if !read_set.effect_routes.matches_body(&read_set.facts) {
        return Err(WorthQueryProgramMigrationPreparationDenial::ForeignCandidate);
    }
    let source_product = read_set.lease.product().observation().clone();
    let mutation_partition = application
        .inner
        .issue_application_mutation_partition()
        .ok_or(WorthQueryProgramMigrationPreparationDenial::MutationPartitionUnavailable)?;
    let effect_count = effects.len();
    let batch = prepare_program_migration_batch(
        mutation_partition,
        read_set.effect_routes,
        &|entity, aspect| read_set.lease.layout.aspect_binding(entity, aspect),
        effects,
    )?;
    Ok((source_product, batch, effect_count))
}
