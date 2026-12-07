//! Public Decl+Host courts & 64-seed DST for `WorthQueryOrderedIndexAdapter`.
mod authorization;
mod concurrent_disclosure;
mod courts;
mod courts_edges;
mod courts_rollback;
mod dst;
mod focus_interval;
mod fold_court;
mod footprint_court;
mod harness;
mod merge_court;
mod operations;
mod queries;
mod ranked_disclosure_court;
mod ranked_titles;
mod ranked_visibility;
mod row_disclosure;
mod schema;
mod title_prefix;
mod tree_shape;

use focus_interval::FocusIntervalDomain;
use harness::*;
use operations::*;
use queries::*;
use schema::*;
use std::num::NonZeroUsize;
use title_prefix::TitlePrefixDomain;
use worth_foundational::facade::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};
use worth_query_decl::facade::application_query::ApplicationManagedIndexDefinition;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::Registration;
use worth_query_decl::facade::{application_program::*, application_schema::*, authentication::*};
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::ordered_index::WorthQueryOrderedIndexAdapter;
use worth_query_host::facade::runtime::{
    RuntimeWorldBranchBudgetInstallation, RuntimeWorldBudgetInstallation,
    RuntimeWorldCustodyBudgetInstallation, RuntimeWorldHistoryBudgetInstallation,
    RuntimeWorldObservationBudgetInstallation, RuntimeWorldPublicationBudgetInstallation,
    RuntimeWorldRecoveryBudgetInstallation, RuntimeWorldRetentionBudgetInstallation,
    WorthQueryApplicationQueryResourceProfile, WorthQueryInvalidationResources,
    WorthQueryProductWorldResources,
};
use worth_query_host::facade::{
    application_contribution::*, application_installation::*, primary_graph::*,
    WorthQueryApplicationHome,
};
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::operator_identity;

pub struct DaymarkFeature;
impl ApplicationFeature<DaymarkSchema> for DaymarkFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "ordered-index-adapter.feature.v1";
}

pub struct Contracts;
impl Registration<DaymarkSchema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<DaymarkSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<DaymarkSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(
            row_disclosure::register(ranked_visibility::register(schema))
                .principal_binding(PrincipalBinding::reference())
                .application_query(source_query())
                .application_query_binding::<SourceBinding>()
                .application_query(find_title_prefix_query())
                .application_query_binding::<FindTitlePrefixBinding>()
                .application_query(find_focus_overlap_query())
                .application_query_binding::<FindFocusOverlapBinding>()
                .application_query(footprint_court::untracked_parent())
                .application_query_binding::<footprint_court::UntrackedTitleBinding>()
                .application_query(ranked_titles::source_query())
                .application_query_binding::<ranked_titles::RankedSourceBinding>()
                .application_query(ranked_titles::query())
                .application_query_binding::<ranked_titles::RankedTitlesBinding>()
                .managed_index(ApplicationManagedIndexDefinition::<
                    DaymarkSchema,
                    ranked_titles::RankedTitles,
                >::new())
                .invariant(fold_court::definition())
                .managed_index(ApplicationManagedIndexDefinition::<
                    DaymarkSchema,
                    TitlePrefixIndex,
                >::new())
                .managed_index(ApplicationManagedIndexDefinition::<
                    DaymarkSchema,
                    FocusIntervalIndex,
                >::new())
                .declared_operation::<CreateTaskOp>(
                    CreateTaskOp::reference()
                        .definition()
                        .no_external_effect()
                        .no_aftermath()
                        .finish(),
                )
                .application_mutation_binding::<CreateTaskBinding>()
                .operation(rename_task_definition())
                .application_mutation_binding::<RenameTaskBinding>()
                .declared_operation::<RescheduleTaskOp>(
                    RescheduleTaskOp::reference()
                        .definition()
                        .no_external_effect()
                        .no_aftermath()
                        .finish(),
                )
                .application_mutation_binding::<RescheduleTaskBinding>()
                .declared_operation::<DeleteTaskOp>(
                    DeleteTaskOp::reference()
                        .definition()
                        .no_external_effect()
                        .no_aftermath()
                        .finish(),
                )
                .application_mutation_binding::<DeleteTaskBinding>(),
        )
    }
}

pub struct Contribution;
#[derive(Default)]
pub struct Configuration {
    title_observer: Option<courts_rollback::TitlePassObserver>,
    fold_records: Option<std::sync::Arc<fold_court::FoldRecords>>,
    require_title_footprint: bool,
    ranked_emissions: Option<std::sync::Arc<std::sync::atomic::AtomicUsize>>,
    ranked_checkpoint_damage: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    ranked_trigrams: bool,
}

impl ApplicationSchemaContribution<DaymarkSchema> for Contribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("ordered-index-adapter.contribution.v1");
    type Members = (Daymark, Contracts, authorization::EditorAuthorization);
}
impl WorthQueryApplicationContribution<DaymarkSchema> for Contribution {
    type Configuration = Configuration;
    fn configure(
        configuration: Configuration,
        setup: &mut WorthQueryApplicationContributionSetup<'_, DaymarkSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        if let Some(observer) = configuration.title_observer {
            setup
                .managed_index_provider::<TitlePrefixIndex, _>(WorthQueryOrderedIndexAdapter::new(
                    courts_rollback::ObservedTitlePrefixDomain::new(observer),
                ))
                .with_predicate_routing()
                .install()?;
        } else {
            let provider = setup
                .managed_index_provider::<TitlePrefixIndex, _>(WorthQueryOrderedIndexAdapter::new(
                    TitlePrefixDomain,
                ))
                .with_predicate_routing();
            if configuration.require_title_footprint {
                provider.require_verified_footprint().install()?;
            } else {
                provider.install()?;
            }
        }
        setup
            .managed_index_provider::<FocusIntervalIndex, _>(WorthQueryOrderedIndexAdapter::new(
                FocusIntervalDomain,
            ))
            .with_predicate_routing()
            .with_fold()
            .require_verified_footprint()
            .install()?;
        setup
            .managed_index_provider::<ranked_titles::RankedTitles, _>(
                ranked_disclosure_court::persisted_ranking::provider::CheckpointTitles::new(
                    configuration.ranked_emissions,
                    configuration.ranked_checkpoint_damage,
                    configuration.ranked_trigrams,
                ),
            )
            .install()?;
        fold_court::install_rule(setup, configuration.fold_records)?;
        setup.handler::<CreateTaskBinding, _>(CreateTaskHandler)?;
        setup.operation_body::<RenameTaskBinding>()?;
        setup.handler::<RescheduleTaskBinding, _>(RescheduleTaskHandler)?;
        setup.handler::<ranked_visibility::VisibilityBinding, _>(
            ranked_visibility::VisibilityHandler,
        )?;
        setup.handler::<DeleteTaskBinding, _>(DeleteTaskHandler)
    }
}

pub struct Program;
impl ApplicationProgramDefinition<DaymarkSchema> for Program {
    type Contributions = (Contribution,);
    type Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>;
    type Rules = fold_court::Rules;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("ordered-index-adapter.program.v1");
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![
            ApplicationFeatureSpec::root::<DaymarkSchema, DaymarkFeature>()
                .native_action::<CreateTaskBinding>()
                .finish_action()
                .native_action::<RenameTaskBinding>()
                .finish_action()
                .native_action::<RescheduleTaskBinding>()
                .finish_action()
                .native_action::<DeleteTaskBinding>()
                .finish_action()
                .native_action::<ranked_visibility::VisibilityBinding>()
                .finish_action()
                .finish(),
        ]
    }
}

pub(super) type Host = WorthQueryProgramApplicationRuntime<DaymarkSchema, Program>;
pub(super) type Home = WorthQueryApplicationHome<DaymarkSchema, Program>;

pub(super) fn limits(
    memory_bytes: Option<u64>,
    work_ceiling: Option<u64>,
) -> WorthQueryApplicationLimits {
    let clock = WorthQueryAdmissionClock::system();
    let policy = ExecutionRequestPolicy::new(
        ExecutionPosture::Serial,
        DeterminismContract::CanonicalBitwise,
        ExecutionBudget::new(NonZeroUsize::MIN, memory_bytes, work_ceiling),
    );
    let world = WorthQueryProductWorldResources::install(
        RuntimeWorldBudgetInstallation {
            branches: RuntimeWorldBranchBudgetInstallation {
                live_product_branches: 32,
            },
            history: RuntimeWorldHistoryBudgetInstallation {
                retained_composite_commits: 128,
                history_metadata_bytes: 64 * 1024 * 1024,
            },
            observations: RuntimeWorldObservationBudgetInstallation {
                active_observations: 128,
            },
            publication: RuntimeWorldPublicationBudgetInstallation {
                active_publication_attempts: 32,
            },
            recovery: RuntimeWorldRecoveryBudgetInstallation {
                retained_product_unpublished_records: 32,
                retained_partial_metadata_bytes: 4 * 1024 * 1024,
            },
            retention: RuntimeWorldRetentionBudgetInstallation {
                unique_exact_component_pins: 256,
                in_flight_pin_acquisition_reservations: 64,
            },
            custody: RuntimeWorldCustodyBudgetInstallation {
                owner_created_component_custody_records: 64,
            },
        },
        clock,
        WorthQueryInvalidationResources::new(),
        policy,
    )
    .unwrap();
    WorthQueryApplicationLimits::new(
        world,
        WorthQueryApplicationQueryResourceProfile::new(NonZeroUsize::new(8).unwrap()),
        SignalConditionalEvaluationBudget::development(),
    )
}

pub(super) fn seed_workspace(
    graph: &mut WorthQueryPrimaryGraphBootstrap<DaymarkSchema>,
    installed: &worth_query_host::facade::domain::WorthQueryInstalledApplicationSchema<
        DaymarkSchema,
    >,
    initial_tasks: &[(u64, &str, i64, i64)],
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    bind_operator(graph, installed)?;
    seed_workspace_tasks(graph, "main", initial_tasks)
}

pub(super) fn bind_operator(
    graph: &mut WorthQueryPrimaryGraphBootstrap<DaymarkSchema>,
    installed: &worth_query_host::facade::domain::WorthQueryInstalledApplicationSchema<
        DaymarkSchema,
    >,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_principal(
        &installed
            .principal_binding(PrincipalBinding::reference())
            .unwrap(),
        WorthQueryApplicationPrincipalKey::new("operator").unwrap(),
        1_u64,
        operator_identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )
}

/// One operator-edited workspace holding `initial_tasks`; task keys are global.
pub(super) fn seed_workspace_tasks(
    graph: &mut WorthQueryPrimaryGraphBootstrap<DaymarkSchema>,
    workspace: &str,
    initial_tasks: &[(u64, &str, i64, i64)],
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            Workspace::reference(),
            WorthQueryApplicationEntityKey::new(workspace).unwrap(),
        )
        .field(
            select_field::<_, _, _, String, _, _>(
                Daymark,
                Workspace,
                WorkspaceFacts,
                "WorkspaceKey",
            ),
            workspace.to_owned(),
        ),
    )?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        authorization::WorkspaceEditor::reference(),
        format!("operator-edits-{workspace}"),
        WorthQueryApplicationEntityKey::new("operator").unwrap(),
        WorthQueryApplicationEntityKey::new(workspace).unwrap(),
    ))?;
    for &(key, title, start_min, end_min) in initial_tasks {
        let id = format!("task-{key}");
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                TaskItem::reference(),
                WorthQueryApplicationEntityKey::new(id.clone()).unwrap(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(Daymark, TaskItem, TaskFacts, "TaskKey"),
                key,
            )
            .field(
                select_field::<_, _, _, String, _, _>(Daymark, TaskItem, TaskFacts, "TaskTitle"),
                title.to_owned(),
            )
            .field(
                select_field::<_, _, _, i64, _, _>(Daymark, TaskItem, TaskFacts, "StartMin"),
                start_min,
            )
            .field(
                select_field::<_, _, _, i64, _, _>(Daymark, TaskItem, TaskFacts, "EndMin"),
                end_min,
            ),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            ContainsTask::reference(),
            format!("contains-{key}"),
            WorthQueryApplicationEntityKey::new(workspace).unwrap(),
            WorthQueryApplicationEntityKey::new(id).unwrap(),
        ))?;
    }
    Ok(())
}

pub(super) fn install(
    initial_tasks: &[(u64, &str, i64, i64)],
    memory_bytes: Option<u64>,
    work_ceiling: Option<u64>,
) -> Host {
    install_configured(
        initial_tasks,
        limits(memory_bytes, work_ceiling),
        Configuration::default(),
    )
    .unwrap()
}

fn install_configured(
    initial_tasks: &[(u64, &str, i64, i64)],
    app_limits: WorthQueryApplicationLimits,
    configuration: Configuration,
) -> Result<Host, WorthQueryApplicationPreparationDenial> {
    let declaration = DaymarkSchema::declaration().unwrap();
    let tasks: Vec<(u64, String, i64, i64)> = initial_tasks
        .iter()
        .map(|&(k, t, s, e)| (k, t.to_owned(), s, e))
        .collect();
    in_memory_program(
        ApplicationProgramAuthoring::<DaymarkSchema, Program>::begin()
            .with_schema(&declaration)
            .validated_program()
            .unwrap(),
        declaration,
        (configuration,),
        ApplicationBuildIdentity::parse("7b7b7b7b-7b7b-7b7b-7b7b-7b7b7b7b7b7b").unwrap(),
        app_limits,
        move |_, graph, installed| {
            let borrowed: Vec<(u64, &str, i64, i64)> = tasks
                .iter()
                .map(|(k, t, s, e)| (*k, t.as_str(), *s, *e))
                .collect();
            seed_workspace(graph, installed, &borrowed)
        },
    )
}
