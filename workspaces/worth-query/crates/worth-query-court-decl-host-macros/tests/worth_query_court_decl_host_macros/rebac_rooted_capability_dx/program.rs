//! Program, seeded folders/documents/rooted grants, and local authentication.
use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::facade::application_program::*;
use worth_query_decl::facade::application_schema::fragment::Registration;
use worth_query_decl::facade::application_schema::{
    ApplicationSchemaDeclarationBuilder, ApplicationSchemaDeclarationDenial,
};
use worth_query_decl::facade::authentication::*;
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_contribution::*,
    application_installation::ApplicationBuildIdentity,
    domain::WorthQueryInstalledApplicationSchema, primary_graph::*, runtime::time::ControlledTime,
    worth_query_application_program, WorthQueryApplicationHome, WorthQueryHomeConfig,
};
use worth_query_host::InstallableProgram;

use super::contracts;
use super::inputs::*;
use super::schema::*;

worth_query_decl::facade::worth_query_authentication_method!(RootedMethod);
worth_query_decl::facade::worth_query_authentication_audience!(RootedAudience);
worth_query_decl::facade::worth_query_principal_issuer!(RootedIssuer);

pub struct RootedFeature;
impl ApplicationFeature<RootedSchema> for RootedFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "rebac.rooted.capability.dx.feature.v1";
}

pub struct RootedDefinition;
impl ApplicationFeatureDefinition<RootedSchema> for RootedDefinition {
    type Outputs = ApplicationNoOutputGraph;
    fn members(
        schema: ApplicationSchemaDeclarationBuilder<RootedSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<RootedSchema> {
        contracts::declare(schema)
    }
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![
            ApplicationFeatureSpec::root::<RootedSchema, RootedFeature>()
                .operation::<EditDocOp>()
                .operation::<DelegateDocOp>()
                .operation::<RevokeDocOp>()
                .operation::<EmergDocOp>()
                .operation::<ReqElevOp>()
                .operation::<ApproveElevOp>()
                .operation::<RevokeElevOp>()
                .operation::<CompleteReviewOp>()
                .finish(),
        ]
    }
}
impl Registration<RootedSchema> for RootedDefinition {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<RootedSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<RootedSchema>, ApplicationSchemaDeclarationDenial>
    {
        Ok(<Self as ApplicationFeatureDefinition<RootedSchema>>::declare_members(builder))
    }
}
impl WorthQueryFeatureDefinition<RootedSchema> for RootedDefinition {
    type Configuration = ();
    fn contracts(
        _: &mut WorthQueryApplicationContributionContracts<RootedSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        Ok(())
    }
    fn configure(
        _: (),
        _: &mut WorthQueryApplicationContributionSetup<'_, RootedSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        Ok(())
    }
}

worth_query_application_program! {
    pub program RootedProgram for RootedSchema {
        identity: "rebac.rooted.capability.dx.program.v1",
        rules: ApplicationRuleLeaf,
        contribution: RootedContribution {
            identity: "rebac.rooted.capability.dx.contribution.v1",
            members: [Records, UserBinding],
        },
        feature_definition: RootedDefinition,
    }
}

impl InstallableProgram for RootedProgram {
    type Schema = RootedSchema;
}

pub type RootedHome = WorthQueryApplicationHome<RootedSchema, RootedProgram>;

fn key<E>(text: &str) -> WorthQueryApplicationEntityKey<RootedSchema, E> {
    WorthQueryApplicationEntityKey::new(text).expect("key")
}

fn identity(name: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(RootedIssuer, name).expect("identity")
}

fn seed_grant(
    graph: &mut WorthQueryPrimaryGraphBootstrap<RootedSchema>,
    grant_id: &str,
    holder: &str,
    folder: &str,
    action: u64,
    remaining: u64,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Grant::reference(), key(grant_id))
            .field(GrantFacts::grant_id(), grant_id.to_owned())
            .field(GrantFacts::action(), action)
            .field(GrantFacts::purpose(), PURPOSE_WORK)
            .field(GrantFacts::status(), STATUS_ACTIVE)
            .field(GrantFacts::grant_workflow(), "wf-1".to_owned())
            .field(GrantFacts::valid_from(), 0_u64)
            .field(GrantFacts::valid_until(), 1_000_u64)
            .field(GrantFacts::remaining(), remaining),
    )?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        GrantHolder::reference(),
        format!("hold-{holder}-{grant_id}"),
        key(holder),
        key(grant_id),
    ))?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        GrantFolder::reference(),
        format!("gfolder-{grant_id}-{folder}"),
        key(grant_id),
        key(folder),
    ))
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<RootedSchema>,
    installed: &WorthQueryInstalledApplicationSchema<RootedSchema>,
    unrelated_siblings: u64,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let binding = installed
        .principal_binding(UserBinding::reference())
        .expect("principal binding");
    for (name, id) in [
        ("alice", 1_u64),
        ("bob", 2),
        ("approver", 3),
        ("conflicted", 4),
    ] {
        let pkey = WorthQueryApplicationPrincipalKey::new(name).unwrap();
        graph.bind_principal(
            &binding,
            pkey,
            id,
            identity(name),
            WorthQueryPrincipalMappingStatus::Enabled,
        )?;
    }
    for folder in ["F1", "F2", "F1-child", "F1-grandchild", "F2-child"] {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Folder::reference(), key(folder))
                .field(FolderFacts::folder_id(), folder.to_owned()),
        )?;
    }
    for (from, to) in [
        ("F1", "F1-child"),
        ("F1-child", "F1-grandchild"),
        ("F2", "F2-child"),
    ] {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            FolderChild::reference(),
            format!("child-{from}-{to}"),
            key(from),
            key(to),
        ))?;
    }
    for (doc, folder) in [
        ("D1", "F1"),
        ("D2", "F1"),
        ("D3", "F2"),
        ("D4", "F1-child"),
        ("D5", "F1-grandchild"),
        ("D6", "F2-child"),
    ] {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Document::reference(), key(doc))
                .field(DocumentFacts::doc_id(), doc.to_owned())
                .field(DocumentFacts::workflow_id(), "wf-1".to_owned())
                .field(DocumentFacts::note(), 0_u64),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            FolderDoc::reference(),
            format!("fdoc-{folder}-{doc}"),
            key(folder),
            key(doc),
        ))?;
    }
    for sibling in 0..unrelated_siblings {
        let folder = format!("sibling-{sibling}");
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Folder::reference(), key(&folder))
                .field(FolderFacts::folder_id(), folder.clone()),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            FolderChild::reference(),
            format!("child-{folder}"),
            key("F1"),
            key(&folder),
        ))?;
    }
    // Rooted grants on Folder F1 (covering D1 and D2, NOT D3 in F2).
    seed_grant(graph, "G_ROOT", "alice", "F1", ACTION_EDIT, 2)?;
    seed_grant(graph, "G_DEL", "alice", "F1", ACTION_DELEGATE, 0)?;
    seed_grant(graph, "G_REV", "alice", "F1", ACTION_REVOKE, 0)?;
    seed_grant(graph, "G_EMERG", "alice", "F1", ACTION_EMERG, 0)?;
    seed_grant(graph, "G_REQ_ELEV", "alice", "F1", ACTION_REQ_ELEV, 0)?;
    seed_grant(graph, "G_APP_ALICE", "alice", "F1", ACTION_APPROVE_ELEV, 0)?;
    seed_grant(graph, "G_APP_OK", "approver", "F1", ACTION_APPROVE_ELEV, 0)?;
    seed_grant(
        graph,
        "G_APP_BAD",
        "conflicted",
        "F1",
        ACTION_APPROVE_ELEV,
        0,
    )?;
    // Conflicted approver has a conflict on D1.
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        ConflictDoc::reference(),
        "conflict-d1".to_owned(),
        key("conflicted"),
        key("D1"),
    ))
}

pub fn open_memory(time: Arc<ControlledTime>) -> RootedHome {
    open_with_siblings(time, 0)
}

pub(super) fn open_with_siblings(time: Arc<ControlledTime>, siblings: u64) -> RootedHome {
    let build = ApplicationBuildIdentity::parse("61416141-6141-4141-8141-614161416141").unwrap();
    let clock: WorthQueryRuntimeClock = time.into();
    WorthQueryApplicationHome::open_memory(
        WorthQueryHomeConfig::new(build, ((),))
            .with_authorization_time_source(
                clock.with_admission_clock(WorthQueryAdmissionClock::system()),
            )
            .with_initial_state(move |_, graph, installed| seed(graph, installed, siblings)),
    )
    .unwrap_or_else(|denial| panic!("Rooted Home opens: {denial:?}"))
}

pub fn principal(
    home: &RootedHome,
    clock: &WorthQueryAdmissionClock,
    name: &str,
) -> WorthQueryAuthenticatedExternalPrincipal<RootedSchema> {
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    );
    WorthQueryLocalProcessPrincipal::new(
        identity(name),
        RootedAudience,
        RootedMethod,
        Duration::from_secs(600),
    )
    .unwrap()
    .admit(home.primary_graph().installed_schema(), clock.clone())
    .unwrap()
    .authenticate_local(&scope)
    .unwrap()
}
