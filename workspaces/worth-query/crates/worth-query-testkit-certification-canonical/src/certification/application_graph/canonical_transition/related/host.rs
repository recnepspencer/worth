//! Genuine installation, source seeding, authenticated reads and checkpoint recovery.
use worth_query_host::facade::declaration::application_schema::fragment::RecordSelection;
use worth_query_host::facade::declaration::application_schema::fragment::select_field;
pub use super::{model::NestedValue, producer, query::ReadValue, schema::*};
pub use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::*;
pub use worth_query_host::facade::application_installation::ApplicationBuildIdentity;
pub use worth_query_host::facade::declaration::application_schema::ApplicationInvariantMarkerIdentity;
pub use worth_query_host::facade::{
    application_contribution::*,
    application_entry::*,
    application_installation::*,
    declaration::{application_program::*, authentication::*},
    primary_graph::*,
};

pub use super::program::Program;
impl WorthQueryApplicationContribution<CanonicalSchema> for CanonicalContribution {
    type Configuration = ();
    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<CanonicalSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        contracts.producer::<super::companion::producer::Producer>()?;
        contracts.producer::<super::companion::producer::preserve::Producer>()?;
        contracts.conditional::<super::companion::readiness::CompanionReadiness>()?;
        contracts.conditional::<super::companion::readiness::preserve::PreserveReadiness>()?;
        contracts.producer::<producer::Producer>()?;
        contracts.producer::<producer::preserve::Producer>()?;
        contracts.conditional::<super::readiness::DerivedReadiness>()?;
        contracts.conditional::<super::readiness::preserve::PreserveReadiness>()?;
        Ok(())
    }
    fn configure(
        (): (),
        setup: &mut WorthQueryApplicationContributionSetup<'_, CanonicalSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<super::companion::producer::ProduceBinding, _>(
            super::companion::producer::Handler,
        )?;
        setup.handler::<super::companion::producer::preserve::Binding, _>(
            super::companion::producer::preserve::Handler,
        )?;
        setup.producer::<super::companion::producer::Producer>(
            super::companion::producer::Provider,
        )?;
        setup.producer::<super::companion::producer::preserve::Producer>(
            super::companion::producer::preserve::Provider,
        )?;
        setup.conditional::<super::companion::readiness::CompanionReadiness>(())?;
        setup.conditional::<super::companion::readiness::preserve::PreserveReadiness>(())?;
        setup.invariant(super::companion::rule::CompanionRule::reference(), worth_query_host::facade::declaration::application_schema::ApplicationInvariantExecutionPoint::CommitBoundary, super::companion::rule::resolve)?;
        setup.handler::<producer::ProduceBinding, _>(producer::Handler)?;
        setup.handler::<producer::preserve::Binding, _>(producer::preserve::Handler)?;
        setup.handler::<super::edit::EditBinding, _>(super::edit::Handler)?;
        setup.handler::<super::publish::PublishBinding, _>(super::publish::Handler)?;
        setup.handler::<super::retire::Binding, _>(super::retire::Handler)?;
        setup.producer::<producer::Producer>(producer::Provider)?;
        setup.producer::<producer::preserve::Producer>(producer::preserve::Provider)?;
        setup.conditional::<super::readiness::DerivedReadiness>(())?;
        setup.conditional::<super::readiness::preserve::PreserveReadiness>(())
    }
}

pub type Host = WorthQueryProgramApplicationRuntime<CanonicalSchema, Program>;

#[allow(
    dead_code,
    reason = "this shared schema-typed installer seeds V1; target journeys restore V2"
)]
pub fn install(value: NestedValue) -> Result<Host, WorthQueryApplicationPreparationDenial> {
    install_owned(value, |_| {})
}

#[allow(
    dead_code,
    reason = "V1 retains native projection authority; V2 compiles this same host fixture"
)]
pub fn install_with_projection(
    value: NestedValue,
) -> Result<
    (
        Host,
        WorthQueryApplicationInvariantProjectionAuthority<CanonicalSchema>,
    ),
    WorthQueryApplicationPreparationDenial,
> {
    let mut projection = None;
    let host = install_owned(value, |graph| {
        projection = Some(graph.retain_invariant_projection_authority());
    })?;
    Ok((
        host,
        projection.expect("the actual bootstrap issued its retained projection authority"),
    ))
}

pub fn install_owned(
    value: NestedValue,
    retain: impl FnOnce(&WorthQueryPrimaryGraphBootstrap<CanonicalSchema>),
) -> Result<Host, WorthQueryApplicationPreparationDenial> {
    in_memory_rostered_program(
        ApplicationProgramAuthoring::<CanonicalSchema, Program>::begin()
            .validated_program()
            .unwrap(),
        WorthQueryApplicationProgramRoster::new().support(super::companion::host::program::<
            super::companion::program::TargetProgram,
        >()),
        CanonicalSchema::declaration().unwrap(),
        ((),),
        ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111").unwrap(),
        limits(),
        |_, graph, installed| {
            retain(graph);
            let binding = installed
                .principal_binding(DocumentPrincipalBinding::reference())
                .unwrap();
            graph.bind_principal(
                &binding,
                WorthQueryApplicationPrincipalKey::new("canonical-value-operator").unwrap(),
                1_u64,
                operator_identity(),
                WorthQueryPrincipalMappingStatus::Enabled,
            )?;
            graph.bind_entity(
                WorthQueryApplicationEntitySeed::new(
                    Document::reference(),
                    WorthQueryApplicationEntityKey::new("nested-row").unwrap(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        StorageModel,
                        Document,
                        DocumentFacts,
                        "DocumentIdentityField",
                    ),
                    "authored-nested".to_owned(),
                )
                .field(
                    select_field::<_, _, _, <DocumentValueField as RecordSelection>::Value, _, _>(
                        StorageModel,
                        Document,
                        DocumentFacts,
                        "DocumentValueField",
                    ),
                    value,
                ),
            )?;
            Ok(())
        },
    )
}

#[allow(
    dead_code,
    reason = "this shared schema-typed owner opens or reopens a Directory Home"
)]
pub fn open_directory(
    directory: std::path::PathBuf,
    value: NestedValue,
) -> worth_query_testkit_document_retention::facade::directory_home::DirectoryHomeGuard<
    CanonicalSchema,
    Program,
> {
    let home =
        worth_query_testkit_document_retention::facade::directory_home::with_directory_bootstrap(
            |phase| {
                worth_query_host::facade::WorthQueryApplicationHomeRequest::new(
                    worth_query_host::facade::WorthQueryApplicationHomeLocation::Directory(
                        directory.clone(),
                    ),
                    program(),
                    WorthQueryApplicationProgramRoster::new()
                        .support(super::companion::host::program::<
                            super::companion::program::TargetProgram,
                        >()),
                    CanonicalSchema::declaration().unwrap(),
                    ((),),
                    ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111")
                        .unwrap(),
                    limits(),
                    move |_, graph, installed| {
                        let binding = installed
                            .principal_binding(DocumentPrincipalBinding::reference())
                            .unwrap();
                        graph.bind_principal(
                            &binding,
                            WorthQueryApplicationPrincipalKey::new("canonical-value-operator")
                                .unwrap(),
                            1_u64,
                            operator_identity(),
                            WorthQueryPrincipalMappingStatus::Enabled,
                        )?;
                        graph.bind_entity(
                            WorthQueryApplicationEntitySeed::new(
                                Document::reference(),
                                WorthQueryApplicationEntityKey::new("nested-row").unwrap(),
                            )
                            .field(
                                select_field::<_, _, _, String, _, _>(
                                    StorageModel,
                                    Document,
                                    DocumentFacts,
                                    "DocumentIdentityField",
                                ),
                                "authored-nested".to_owned(),
                            )
                            .field(
                                select_field::<
                                    _,
                                    _,
                                    _,
                                    <DocumentValueField as RecordSelection>::Value,
                                    _,
                                    _,
                                >(
                                    StorageModel, Document, DocumentFacts, "DocumentValueField"
                                ),
                                value,
                            ),
                        )?;
                        Ok(())
                    },
                )
                .open_in_advancement(phase)
            },
        )
        .expect("related canonical Directory Home opens");
    worth_query_testkit_document_retention::facade::directory_home::DirectoryHomeGuard::wrap(
        home, directory,
    )
}

pub fn read(host: &Host) -> NestedValue {
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    host.runtime()
        .request(&principal, &scope)
        .on_branch(host.runtime().current_world())
        .query(ReadValue {
            identity: "authored-nested".to_owned(),
        })
        .execute()
        .expect("ordinary authenticated query decodes the nested value")
        .rows()[0]
        .clone()
}

pub fn edit_source(
    host: &Host,
    value: NestedValue,
    idempotency: u64,
) -> WorthQueryApplicationCommitReceipt {
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    let request = host.runtime().request(&principal, &scope);
    let _observation = WorthQueryExecutionObservation::install_on_this_thread();
    let before = host.runtime().producer_contacts_on_this_thread_for_test();
    let outcome = request
        .advanced()
        .mutate(super::edit::Input {
            identity: "authored-nested".to_owned(),
            value,
        })
        .without_source()
        .idempotency(&idempotency)
        .execute_performed::<Program, super::program::Root>(
            host,
            worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
        )
        .expect("the native program-owned source edit executes");
    let performed = match outcome {
        WorthQueryApplicationPerformedMutationOutcome::Performed(performed) => performed,
        WorthQueryApplicationPerformedMutationOutcome::NotPerformed(outcome) => {
            panic!("the source edit must retain its required-output custody; actual Native outcome: {outcome:?}")
        }
        WorthQueryApplicationPerformedMutationOutcome::RequiredOutputDenied(failure) => {
            panic!(
                "the source edit must retain its required-output custody; refusal: {:?}",
                failure.denial()
            )
        }
        _ => panic!(
            "the source edit must retain its required-output custody; preparation is incomplete"
        ),
    };
    let controls = WorthQueryOutputDemandControls::host_policy();
    let mut started = performed
        .start_required_outputs(host, &request, controls)
        .unwrap_or_else(|failure| {
            panic!(
                "the source edit must start its fixed required output: {:?}",
                failure.denial()
            )
        });
    let WorthQueryApplicationProgramOutputProgress::Settled(settled) = started
        .required_output_mut()
        .settle(host, &request)
        .unwrap()
    else {
        panic!("the source edit's real required-output producer must settle");
    };
    assert_eq!(
        host.runtime().producer_contacts_on_this_thread_for_test() - before,
        1,
        "the source edit and its delivery execute one real producer in total"
    );
    settled
        .root_receipt()
        .expect("the real regeneration has a producer receipt")
        .clone()
}

pub fn limits() -> WorthQueryApplicationLimits {
    super::limits::limits(8_000_000)
}
pub fn program() -> ValidatedApplicationProgram<CanonicalSchema, Program> {
    ApplicationProgramAuthoring::<CanonicalSchema, Program>::begin()
        .validated_program()
        .unwrap()
}

pub fn read_derived(host: &Host) -> super::output::DerivedValue {
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    host.runtime()
        .request(&principal, &scope)
        .on_branch(host.runtime().current_world())
        .query(super::derived_query::ReadValue {
            identity: "derived-report".to_owned(),
        })
        .execute()
        .unwrap()
        .rows()[0]
        .clone()
}

/// Descriptive native record coordinates and generation; grants no authority.
pub fn source_id(host: &Host) -> worth_runtime_bridge::facade::RelationalBridgeRecordIdentityParts {
    let request = request_scope();
    let runtime = host.runtime();
    runtime
        .with_application_advancement(&request, |phase| {
            runtime
                .on_branch(runtime.current_world())
                .select(&phase)
                .unwrap()
                .resolve_entity(
                    &phase,
                    select_field::<_, _, _, String, _, _>(
                        StorageModel,
                        Document,
                        DocumentFacts,
                        "DocumentIdentityField",
                    ),
                    "authored-nested".to_owned(),
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap()
                .relational_record_identity_parts()
        })
        .expect("source identity resolves under the actual native request")
}

/// Settle the actual installed graph producer, retaining its native observation.
pub fn produce(
    host: &Host,
) -> WorthQueryApplicationOutputDemandSettlement<super::query::ValueQuery> {
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    let request = host
        .runtime()
        .request(&principal, &scope)
        .on_branch(host.runtime().current_world());
    let mut demand = request
        .demand(producer::Demand)
        .start_in_program::<_, super::program::Root>(host)
        .unwrap();
    let WorthQueryApplicationOutputDemandProgress::Settled(settled) =
        demand.settle(&request).unwrap()
    else {
        panic!("the installed three-role producer must settle")
    };
    assert_eq!(settled.producer_contacts_in_this_demand(), 1);
    settled
}
pub fn output_ids(
    settled: &WorthQueryApplicationOutputDemandSettlement<super::query::ValueQuery>,
) -> [worth_relational::facade::identity::EntityId; 3] {
    use super::output::*;
    let roles = settled.outputs_of::<DerivedOutputs>().unwrap();
    [
        roles.entity::<CreatedOutput>().unwrap().entity_id(),
        roles.entity::<CreatedLeft>().unwrap().entity_id(),
        roles.entity::<CreatedRight>().unwrap().entity_id(),
    ]
}
