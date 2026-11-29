use super::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;
pub struct Program;
pub struct Feature;
impl ApplicationFeature<Schema> for Feature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "content-door.feature.v1";
}
impl ApplicationProgramDefinition<Schema> for Program {
    type Contributions = (Contribution,);
    type Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>;
    type Rules = ApplicationRuleList<
        ApplicationRuleAt<
            ApplicationLocalRuleRef<Schema, Feature, source::CheckSamples>,
            ApplicationCommitBoundary,
        >,
        ApplicationRuleList<
            ApplicationRuleAt<
                ApplicationLocalRuleRef<Schema, Feature, readers::invariant::CheckContent>,
                ApplicationCommitBoundary,
            >,
            ApplicationRuleList<
                ApplicationRuleAt<
                    ApplicationLocalRuleRef<
                        Schema,
                        Feature,
                        source::optional_aspect::CheckOptionalContent,
                    >,
                    ApplicationCommitBoundary,
                >,
                ApplicationRuleLeaf,
            >,
        >,
    >;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("content-door.program.v1");
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<Schema, Feature>()
            .native_action::<source::optional_aspect::operation::Binding>()
            .finish_action()
            .native_action::<source::expectation::Binding>()
            .finish_action()
            .native_action::<created_content::Binding>()
            .finish_action()
            .native_action::<revision::Binding>()
            .finish_action()
            .derived_artifact::<readers::computation::Artifact>()
            .managed_computation::<readers::computation::Computation>()
            .native_action::<operation::Binding>()
            .finish_action()
            .finish()]
    }
}
impl WorthQueryApplicationContribution<Schema> for Contribution {
    type Configuration = (
        Option<WorthQueryCancellationSource>,
        std::sync::Arc<source::Calls>,
    );
    fn configure(
        (cancellation, calls): Self::Configuration,
        setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup
            .managed_index_provider::<source::optional_aspect::Index, _>(
                source::optional_aspect::Provider(calls.clone()),
            )
            .install()?;
        setup.invariant(
            source::optional_aspect::CheckOptionalContent::reference(),
            ApplicationInvariantExecutionPoint::CommitBoundary,
            source::optional_aspect::resolve,
        )?;
        setup.handler::<source::optional_aspect::operation::Binding, _>(
            source::optional_aspect::operation::Handler,
        )?;
        setup
            .managed_index_provider::<source::Index, _>(source::Provider(calls.clone()))
            .with_refinement()
            .install()?;
        setup.invariant(
            source::CheckSamples::reference(),
            ApplicationInvariantExecutionPoint::CommitBoundary,
            {
                let calls = calls.clone();
                move |resolver| source::resolve(resolver, calls)
            },
        )?;
        setup.invariant(
            readers::invariant::CheckContent::reference(),
            ApplicationInvariantExecutionPoint::CommitBoundary,
            {
                let calls = calls.clone();
                move |resolver| readers::invariant::resolve(resolver, calls)
            },
        )?;
        setup.handler::<source::expectation::Binding, _>(source::expectation::Handler)?;
        setup.handler::<created_content::Binding, _>(created_content::Handler)?;
        setup.handler::<revision::Binding, _>(revision::Handler)?;
        let computation = setup
            .partitioned_computation::<Feature, readers::computation::Computation, _>(
                readers::computation::Owner,
            )?;
        setup.handler::<operation::Binding, _>(operation::Handler {
            cancellation,
            computation,
        })
    }
}
pub type Host = WorthQueryProgramApplicationRuntime<Schema, Program>;
pub fn install() -> Host {
    install_with_control(None)
}
pub fn install_with_control(cancellation: Option<WorthQueryCancellationSource>) -> Host {
    install_with_calls(cancellation, Default::default())
}
pub fn install_with_calls(
    cancellation: Option<WorthQueryCancellationSource>,
    calls: std::sync::Arc<source::Calls>,
) -> Host {
    install_with_projection(cancellation, calls).0
}
pub fn install_with_projection(
    cancellation: Option<WorthQueryCancellationSource>,
    calls: std::sync::Arc<source::Calls>,
) -> (
    Host,
    WorthQueryApplicationInvariantProjectionAuthority<Schema>,
) {
    let mut projection = None;
    let host = in_memory_program(
        ApplicationProgramAuthoring::<Schema, Program>::begin()
            .validated_program()
            .unwrap(),
        Schema::declaration().unwrap(),
        ((cancellation, calls),),
        ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111").unwrap(),
        host_limits(WorthQueryAdmissionClock::system()),
        |_, graph, installed| {
            projection = Some(graph.retain_invariant_projection_authority());
            seed(graph, installed)
        },
    )
    .unwrap();
    (host, projection.unwrap())
}
pub fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    installed: &worth_query_host::facade::domain::WorthQueryInstalledApplicationSchema<Schema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_principal(
        &installed.principal_binding(Actor::reference()).unwrap(),
        WorthQueryApplicationPrincipalKey::new("operator").unwrap(),
        1,
        operator_identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            Record::reference(),
            WorthQueryApplicationEntityKey::new("record").unwrap(),
        )
        .field(
            select_field::<_, _, _, String, _, _>(ContentModel, Record, super::Identity, "Key"),
            "record".to_owned(),
        ),
    )?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        MayEditRecord::reference(),
        "operator-edits-record",
        WorthQueryApplicationEntityKey::new("operator").unwrap(),
        WorthQueryApplicationEntityKey::new("record").unwrap(),
    ))?;
    Ok(())
}

pub fn try_edit(
    host: &Host,
    mode: u64,
    samples: Vec<i64>,
    reference: Vec<u8>,
    key: &str,
) -> Result<
    WorthQueryApplicationMutationOutcome<operation::Denial, operation::Edited>,
    WorthQueryApplicationRequestMutationDenial,
> {
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    host.runtime()
        .request(&principal, &scope)
        .advanced()
        .mutate(operation::Edit {
            mode,
            samples,
            reference,
        })
        .without_source()
        .idempotency(&key.to_owned())
        .execute_in_program(
            host,
            worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
        )
}
pub fn edit(
    host: &Host,
    mode: u64,
    samples: Vec<i64>,
    reference: Vec<u8>,
    key: &str,
) -> WorthQueryApplicationMutationOutcome<operation::Denial, operation::Edited> {
    try_edit(host, mode, samples, reference, key).unwrap()
}
pub fn observe(host: &Host, key: &str) -> Option<(ContentRefId, Vec<u8>)> {
    let outcome = edit(host, 99, vec![], vec![], key);
    let WorthQueryApplicationMutationOutcome::Committed { result, .. } = outcome else {
        panic!("content observation must complete: {outcome:?}");
    };
    result.before
}

pub fn pin(
    host: &Host,
) -> worth_query_host::facade::application_entry::WorthQueryApplicationReadObservation {
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    host.runtime()
        .request(&principal, &scope)
        .retain_current_read()
        .unwrap()
}

pub type DirHost =
    worth_query_testkit_document_retention::facade::directory_home::DirectoryHomeGuard<
        Schema,
        Program,
    >;

pub fn open_directory(
    directory: std::path::PathBuf,
    calls: std::sync::Arc<source::Calls>,
) -> DirHost {
    let lease = worth_query_testkit_document_retention::facade::directory_home::directory_lease();
    let home = with_bootstrap_advancement_from_request(
        worth_execution::ExecutionRequest::leased(&lease),
        |phase| {
            worth_query_host::facade::WorthQueryApplicationHomeRequest::new(
                worth_query_host::facade::WorthQueryApplicationHomeLocation::Directory(
                    directory.clone(),
                ),
                ApplicationProgramAuthoring::<Schema, Program>::begin()
                    .validated_program()
                    .unwrap(),
                WorthQueryApplicationProgramRoster::new(),
                Schema::declaration().unwrap(),
                ((None, calls),),
                ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111").unwrap(),
                host_limits(WorthQueryAdmissionClock::system()),
                |_, graph, installed| seed(graph, installed),
            )
            .open_in_advancement(&phase)
        },
    )
    .expect("directory open bootstrap request")
    .unwrap_or_else(|refused| panic!("content_door directory open refused: {refused:?}"));
    DirHost::wrap(home, directory)
}
