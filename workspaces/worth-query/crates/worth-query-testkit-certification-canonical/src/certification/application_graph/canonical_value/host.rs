//! Genuine installation, source seeding, authenticated reads and checkpoint recovery.
pub use super::{model::NestedValue, query::ReadValue, schema::*};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
pub use worth_query_host::facade::application_installation::ApplicationBuildIdentity;
pub use worth_query_host::facade::{
    application_contribution::*,
    application_entry::*,
    application_installation::*,
    declaration::{application_program::*, authentication::*},
    primary_graph::*,
};
pub use worth_query_testkit_document_retention::facade::document_retention_model::{
    host::host_limits, operator_identity::*,
};

pub struct Program;
pub struct Feature;
impl ApplicationFeature<CanonicalSchema> for Feature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "canonical-nested.feature.v1";
}
impl ApplicationProgramDefinition<CanonicalSchema> for Program {
    type Contributions = (CanonicalContribution,);
    type Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>;
    type Rules = ApplicationRuleLeaf;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("canonical-nested.program.v1");
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<CanonicalSchema, Feature>().finish()]
    }
}
impl WorthQueryApplicationContribution<CanonicalSchema> for CanonicalContribution {
    type Configuration = ();
    fn configure(
        (): (),
        _setup: &mut WorthQueryApplicationContributionSetup<'_, CanonicalSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        Ok(())
    }
}

pub type Host = WorthQueryProgramApplicationRuntime<CanonicalSchema, Program>;

pub fn install(value: NestedValue) -> Result<Host, WorthQueryApplicationPreparationDenial> {
    in_memory_program(
        ApplicationProgramAuthoring::<CanonicalSchema, Program>::begin()
            .validated_program()
            .unwrap(),
        CanonicalSchema::declaration().unwrap(),
        ((),),
        ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111").unwrap(),
        host_limits(worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system()),
        |_, graph, installed| {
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
                    select_field::<_, _, _, String, _, _>(StorageModel, Document, DocumentFacts, "DocumentIdentityField"),
                    "authored-nested".to_owned(),
                )
                .field(select_field::<_, _, _, <DocumentValueField as RecordSelection>::Value, _, _>(StorageModel, Document, DocumentFacts, "DocumentValueField"), value),
            )?;
            Ok(())
        },
    )
}

pub fn open_directory(
    directory: std::path::PathBuf,
    value: NestedValue,
) -> Result<
    worth_query_testkit_document_retention::facade::directory_home::DirectoryHomeGuard<
        CanonicalSchema,
        Program,
    >,
    worth_query_host::facade::WorthQueryApplicationHomeOpenRefused<CanonicalSchema, Program>,
> {
    let home =
        worth_query_testkit_document_retention::facade::directory_home::with_directory_bootstrap(
            |phase| {
                worth_query_host::facade::WorthQueryApplicationHomeRequest::new(
            worth_query_host::facade::WorthQueryApplicationHomeLocation::Directory(directory.clone()),
            ApplicationProgramAuthoring::<CanonicalSchema, Program>::begin()
                .validated_program()
                .unwrap(),
            WorthQueryApplicationProgramRoster::new(),
            CanonicalSchema::declaration().unwrap(),
            ((),),
            ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111").unwrap(),
            host_limits(worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system()),
            move |_, graph, installed| {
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
                        select_field::<_, _, _, String, _, _>(StorageModel, Document, DocumentFacts, "DocumentIdentityField"),
                        "authored-nested".to_owned(),
                    )
                    .field(select_field::<_, _, _, <DocumentValueField as RecordSelection>::Value, _, _>(StorageModel, Document, DocumentFacts, "DocumentValueField"), value),
                )?;
                Ok(())
            },
        )
        .open_in_advancement(phase)
            },
        )?;
    Ok(
        worth_query_testkit_document_retention::facade::directory_home::DirectoryHomeGuard::wrap(
            home, directory,
        ),
    )
}

pub fn read(host: &Host) -> NestedValue {
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    host.runtime()
        .request(&principal, &scope)
        .query(ReadValue {
            identity: "authored-nested".to_owned(),
        })
        .execute()
        .expect("ordinary authenticated query decodes the nested value")
        .rows()[0]
        .clone()
}
