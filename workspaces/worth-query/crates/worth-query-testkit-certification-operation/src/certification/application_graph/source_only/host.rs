//! Installation through the existing native contribution and bootstrap owners.
pub use super::{
    fixture::SourceOnlyRetentionProgram,
    handler::{Contacts, RetentionHandler},
    schema::*,
};
pub use std::sync::Arc;
pub use worth_query_host::facade::application_installation::ApplicationBuildIdentity;
use worth_query_host::facade::declaration::application_schema::fragment::select_field;
pub use worth_query_host::facade::{
    application_contribution::*, application_installation::*, declaration::application_program::*,
    primary_graph::*,
};
pub struct Host<
    P: ApplicationProgramDefinition<SourceOnlyRetentionSchema> = SourceOnlyRetentionProgram,
> {
    pub runtime: WorthQueryProgramApplicationRuntime<SourceOnlyRetentionSchema, P>,
    pub contacts: Arc<Contacts>,
}
impl<P: ApplicationProgramDefinition<SourceOnlyRetentionSchema>> std::ops::Deref for Host<P> {
    type Target = WorthQueryProgramApplicationRuntime<SourceOnlyRetentionSchema, P>;
    fn deref(&self) -> &Self::Target {
        &self.runtime
    }
}
impl WorthQueryApplicationContribution<SourceOnlyRetentionSchema>
    for SourceOnlyRetentionContribution
{
    type Configuration = Arc<Contacts>;
    fn configure(
        contacts: Self::Configuration,
        setup: &mut WorthQueryApplicationContributionSetup<'_, SourceOnlyRetentionSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<SetRetentionBinding, _>(RetentionHandler(contacts))
    }
}
pub fn install() -> Host {
    install_program::<SourceOnlyRetentionProgram>()
}
pub fn install_program<P>() -> Host<P>
where
    P: ApplicationProgramDefinition<
        SourceOnlyRetentionSchema,
        Contributions = (SourceOnlyRetentionContribution,),
        Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>,
    >,
{
    install_program_with_contacts::<P>(Arc::new(Contacts::default()))
}
pub fn install_without_retention_observation() -> Host {
    install_program_with_contacts::<SourceOnlyRetentionProgram>(Arc::new(
        Contacts::without_retention_observation(),
    ))
}
fn install_program_with_contacts<P>(contacts: Arc<Contacts>) -> Host<P>
where
    P: ApplicationProgramDefinition<
        SourceOnlyRetentionSchema,
        Contributions = (SourceOnlyRetentionContribution,),
        Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>,
    >,
{
    let runtime = in_memory_rostered_program(
        ApplicationProgramAuthoring::<SourceOnlyRetentionSchema, P>::begin().validated_program().unwrap(),
        WorthQueryApplicationProgramRoster::new(),
        SourceOnlyRetentionSchema::declaration().unwrap(),
        (contacts.clone(),),
        ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111").unwrap(),
        worth_query_testkit_document_retention::facade::document_retention_model::host::host_limits(worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system()),
        |_, graph, installed| {
            let binding = installed.principal_binding(DocumentPrincipalBinding::reference()).unwrap();
            graph.bind_principal(&binding, WorthQueryApplicationPrincipalKey::new("source-only-operator").unwrap(), 1_u64, worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::operator_identity(), worth_query_host::facade::declaration::authentication::WorthQueryPrincipalMappingStatus::Enabled)?;
            graph.bind_entity(WorthQueryApplicationEntitySeed::new(Document::reference(), WorthQueryApplicationEntityKey::new("document-row-1").unwrap()).field(select_field::<_, _, _, String, _, _>(RetentionModel, Document, DocumentFacts, "DocumentIdentityField"), DOCUMENT_IDENTITY.to_owned()).field(select_field::<_, _, _, u64, _, _>(RetentionModel, Document, DocumentFacts, "DocumentRetentionField"), 7_u64))?;
            Ok(())
        },
    ).unwrap();
    Host { runtime, contacts }
}
