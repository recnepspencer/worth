//! Real authenticated principals and initial grants; later changes use native commands.
pub use super::{
    grants::*,
    handler::{Contacts, RetentionHandler},
    program::Program,
};
pub use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_host::facade::application_installation::ApplicationBuildIdentity;
pub use worth_query_host::facade::{
    admission::authenticated_principal::*, application_contribution::*,
    application_installation::*, declaration::application_program::*,
    declaration::authentication::*, primary_graph::*,
};

worth_query_decl::facade::worth_query_authentication_audience!(CapabilityRetentionHostAudience);
worth_query_decl::facade::worth_query_authentication_method!(CertificationMethod);
worth_query_decl::facade::worth_query_principal_issuer!(IssuerExampleIssuer);
pub struct Host<P = Program> {
    pub application: WorthQueryProgramApplicationRuntime<CapabilitySchema, P>,
    pub contacts: Arc<Contacts>,
    pub projection: WorthQueryApplicationInvariantProjectionAuthority<CapabilitySchema>,
}
impl WorthQueryApplicationContribution<CapabilitySchema> for CapabilityContribution {
    type Configuration = Arc<Contacts>;
    fn configure(
        contacts: Self::Configuration,
        setup: &mut WorthQueryApplicationContributionSetup<'_, CapabilitySchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        use super::resources::{
            definition::{
                DependencyResource, HiddenDependencyResource, HideAfterSupersessionResource,
                HideAfterTimeoutResource,
            },
            Clock, Producer, Resource,
        };
        setup.handler::<SetRetentionBinding, _>(RetentionHandler(contacts.clone()))?;
        setup.handler::<super::workflow::bindings::GuardedBinding, _>(RetentionHandler(
            contacts.clone(),
        ))?;
        setup.handler::<super::workflow::actor_binding::ActorBinding, _>(RetentionHandler(
            contacts.clone(),
        ))?;
        setup.handler::<super::resources::lifecycle::Binding, _>(
            super::resources::lifecycle::Handler,
        )?;
        setup.handler::<super::resources::grant_status::Binding, _>(
            super::resources::grant_status::Handler,
        )?;
        setup.resource::<Resource, _, Clock, _>(
            Producer(contacts.resource.clone()),
            contacts.resource_clock.clone(),
        )?;
        setup.resource::<HideAfterTimeoutResource, _, Clock, _>(
            Producer(contacts.resource.clone()),
            contacts.resource_clock.clone(),
        )?;
        setup.resource::<DependencyResource, _, Clock, _>(
            Producer(contacts.resource.clone()),
            contacts.resource_clock.clone(),
        )?;
        setup.resource::<HiddenDependencyResource, _, Clock, _>(
            Producer(contacts.resource.clone()),
            contacts.resource_clock.clone(),
        )?;
        setup.resource::<HideAfterSupersessionResource, _, Clock, _>(
            Producer(contacts.resource.clone()),
            contacts.resource_clock.clone(),
        )
    }
}
pub struct Adapter;
pub fn identity(actor: u64) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(
        IssuerExampleIssuer,
        format!("capability-actor-{actor}"),
    )
    .unwrap()
}
impl WorthQueryAuthenticationAdapter for Adapter {
    type Credential = u64;
    fn configuration_identity(&self) -> &str {
        "capability-retention-auth"
    }
    fn validate<'a>(
        &'a self,
        actor: u64,
        _scope: &'a WorthQueryRequestScope,
    ) -> WorthQueryAuthenticationFuture<'a> {
        Box::pin(async move {
            let now = worth_query_host::facade::runtime::time::system_time_sampler()
                .system_time()
                .unwrap();
            WorthQueryValidatedExternalPrincipal::new(
                identity(actor),
                WorthQueryAuthenticationAudience::of(CapabilityRetentionHostAudience),
                WorthQueryAuthenticationMethod::of(CertificationMethod),
                now,
                now + Duration::from_secs(3600),
                vec![],
            )
            .map_err(|_| {
                WorthQueryAuthenticationAdapterFailure::new(
                    WorthQueryAuthenticationAdapterFailureKind::ProtocolViolation,
                )
            })
        })
    }
}
pub fn authenticate<P>(
    host: &Host<P>,
    actor: u64,
    scope: &WorthQueryRequestScope,
) -> WorthQueryAuthenticatedExternalPrincipal<CapabilitySchema> {
    let adapter = admit_authentication_adapter(
        host.application.installed_schema(),
        WorthQueryAuthenticationAdapterAdmission::new(
            WorthQueryAuthenticationAudience::of(CapabilityRetentionHostAudience),
            WorthQueryAuthenticationMethod::of(CertificationMethod), worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system()),
        Adapter,
    )
    .unwrap();
    worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::block_on(
        adapter.authenticate(actor, scope),
    )
    .unwrap()
}
pub fn install() -> Host {
    install_program::<Program>(false)
}
pub fn install_program<
    P: ApplicationProgramDefinition<
        CapabilitySchema,
        Contributions = (CapabilityContribution,),
        Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>,
    >,
>(
    workflow: bool,
) -> Host<P> {
    let contacts = Arc::new(Contacts::default());
    let mut projection = None;
    let application = in_memory_rostered_program(
        ApplicationProgramAuthoring::<CapabilitySchema, P>::begin()
            .validated_program()
            .unwrap(),
        WorthQueryApplicationProgramRoster::new(),
        CapabilitySchema::declaration().unwrap(),
        (contacts.clone(),),
        ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111").unwrap(),
        worth_query_testkit_document_retention::facade::document_retention_model::host::host_limits(
            worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system(),
        ),
        |_, graph, installed| {
            projection = Some(graph.retain_invariant_projection_authority());
            let binding = installed
                .principal_binding(DocumentPrincipalBinding::reference())
                .unwrap();
            for actor in [1, 2] {
                graph.bind_principal(
                    &binding,
                    WorthQueryApplicationPrincipalKey::new(format!("actor-{actor}")).unwrap(),
                    actor,
                    identity(actor),
                    WorthQueryPrincipalMappingStatus::Enabled,
                )?;
            }
            graph.bind_entity(
                WorthQueryApplicationEntitySeed::new(
                    Document::reference(),
                    WorthQueryApplicationEntityKey::new("document-row-1").unwrap(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(CapabilityModel, Document, DocumentFacts, "DocumentIdentityField"),
                    DOCUMENT_IDENTITY.to_owned(),
                )
                .field(select_field::<_, _, _, u64, _, _>(CapabilityModel, Document, DocumentFacts, "DocumentRetentionField"), 7_u64),
            )?;
            seed_grant(graph, "source-child", 1, 1)?;
            seed_grant(graph, "resource-action", 1, 3)?;
            seed_grant(graph, "issuer-revoke", 2, 2)?;
            if workflow {
                seed_grant(graph, "workflow-advancer", 1, 2)?;
            }
            Ok(())
        },
    )
    .unwrap();
    Host {
        application,
        contacts,
        projection: projection.expect("installation mints projection authority"),
    }
}
pub fn seed_grant(
    graph: &mut WorthQueryPrimaryGraphBootstrap<CapabilitySchema>,
    name: &str,
    actor: u64,
    action: u64,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            Grant::reference(),
            WorthQueryApplicationEntityKey::new(name).unwrap(),
        )
        .field(
            select_field::<_, _, _, String, _, _>(
                CapabilityModel,
                Grant,
                GrantFacts,
                "GrantIdentity",
            ),
            name.to_owned(),
        )
        .field(
            select_field::<_, _, _, u64, _, _>(CapabilityModel, Grant, GrantFacts, "GrantAction"),
            action,
        )
        .field(
            select_field::<_, _, _, u64, _, _>(CapabilityModel, Grant, GrantFacts, "GrantPurpose"),
            action,
        )
        .field(
            select_field::<_, _, _, u64, _, _>(CapabilityModel, Grant, GrantFacts, "GrantStatus"),
            1_u64,
        )
        .field(
            select_field::<_, _, _, String, _, _>(
                CapabilityModel,
                Grant,
                GrantFacts,
                "GrantScopeKey",
            ),
            DOCUMENT_IDENTITY.to_owned(),
        )
        .field(
            select_field::<_, _, _, u64, _, _>(
                CapabilityModel,
                Grant,
                GrantFacts,
                "GrantNotBefore",
            ),
            0_u64,
        )
        .field(
            select_field::<_, _, _, u64, _, _>(CapabilityModel, Grant, GrantFacts, "GrantNotAfter"),
            u64::MAX,
        )
        .field(
            select_field::<_, _, _, u64, _, _>(CapabilityModel, Grant, GrantFacts, "GrantDepth"),
            0_u64,
        )
        .field(
            select_field::<_, _, _, u64, _, _>(
                CapabilityModel,
                Grant,
                GrantFacts,
                "ResourceDisclosureField",
            ),
            1_u64,
        ),
    )?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        GrantResource::reference(),
        format!("{name}-resource"),
        WorthQueryApplicationEntityKey::new(name).unwrap(),
        WorthQueryApplicationEntityKey::new("document-row-1").unwrap(),
    ))?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        GrantGrantee::reference(),
        format!("{name}-grantee"),
        WorthQueryApplicationEntityKey::new(format!("actor-{actor}")).unwrap(),
        WorthQueryApplicationEntityKey::new(name).unwrap(),
    ))?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        GrantGrantor::reference(),
        format!("{name}-grantor"),
        WorthQueryApplicationEntityKey::new("actor-2").unwrap(),
        WorthQueryApplicationEntityKey::new(name).unwrap(),
    ))?;
    Ok(())
}
