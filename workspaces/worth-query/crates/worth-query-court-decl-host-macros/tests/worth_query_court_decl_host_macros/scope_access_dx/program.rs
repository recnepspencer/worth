//! The board program: the stock scope access joins the contribution as members
//! and two actions, a declarative rename body emits the live effect, and one
//! `worth_query_shared_access!` binds remote access.
use std::time::Duration;

use worth_query_decl::facade::{
    application_query::ApplicationQueryInfluenceContract,
    application_schema::ApplicationAbilityRef, authentication::*,
};
use worth_query_host::facade::{
    admission::authenticated_principal::*,
    application_installation::ApplicationBuildIdentity,
    branches::BranchAuthorization,
    domain::WorthQueryInstalledApplicationSchema,
    eligibility::WorthQueryEligibilityQuestion,
    primary_graph::{
        WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
        WorthQueryApplicationPrincipalKey, WorthQueryApplicationRelationSeed,
        WorthQueryPrimaryGraphBootstrap, WorthQueryPrimaryGraphInstallationDenial,
    },
    shared_access::SharedAccessDenial,
    worth_query_application_program, worth_query_shared_access, WorthQueryApplicationHome,
    WorthQueryHomeConfig,
};

use super::change_stream::{BoardProjectChangesBinding, BoardProjectChangesQuery};
use super::managed_watch::{
    FindSharedProjectBinding, FindSharedProjectQuery, ProjectIndexSourceBinding,
    ProjectIndexSourceQuery, ProjectKeyIndex,
};
use super::schema::{project_access, *};
use super::shared::*;

worth_query_decl::facade::worth_query_principal_issuer!(pub BoardIssuer);
worth_query_decl::facade::worth_query_authentication_audience!(pub BoardAudience);
worth_query_decl::facade::worth_query_authentication_method!(pub LocalProcess);

fixture_owner_authorization!(FixtureOwnerAuthorization for BoardSchema in Records, Owner where super::schema::OwnerRow::COL.owner_id => 1;
    project_access::GrantScopeAccessOperation, project_access::RevokeScopeAccessOperation, RenameProjectOp,
);

worth_query_application_program! {
    pub program BoardProgram for BoardSchema {
        identity: "scope.access.dx.program.v1",
        contribution: BoardContribution {
            identity: "scope.access.dx.contribution.v1",
            members: [Records, OwnerBinding, FixtureOwnerAuthorization, project_access::ScopeAccessMembers, ProjectRenamedEffect],
        },
        managed_indexes: [ProjectKeyIndex],
        feature: BoardFeature => BoardDefinition / BoardRuntime {
            identity: "scope.access.dx.feature.v1",
            query(ProjectIndexSourceBinding) { definition: ProjectIndexSourceQuery::definition(); };
            query(FindSharedProjectBinding) {
                definition: FindSharedProjectQuery::definition().use_field_by(
                    ProjectRow::COL.listing,
                    project_access::scope_view(),
                    ApplicationQueryInfluenceContract::permit_all(),
                );
            };
            query(SharedProjectReadBinding) { definition: SharedProjectReadQuery::definition(); };
            query(BoardProjectChangesBinding) { definition: BoardProjectChangesQuery::definition(); };
            action grant(
                project_access::GrantScopeAccessBinding,
                project_access::ScopeAccessGranted,
                project_access::ScopeGrantHandler
            ) as GrantAction {};
            action revoke(
                project_access::RevokeScopeAccessBinding,
                project_access::ScopeAccessRevoked,
                project_access::ScopeRevokeHandler
            ) as RevokeAction {};
            body_action(RenameProjectBinding, ProjectRenameDelivered) as RenameAction {
                operation: rename_project_operation();
            };
        }
    }
}

worth_query_shared_access! {
    program BoardProgram for BoardSchema {
        access: super::schema::project_access,
        payload: SharedParams,
        query: SharedProjectRead = |scope, _| SharedProjectRead { project: scope.clone() },
        row: SharedProject = |value| value,
        owner: |schema, request_scope| {
            local(OWNER)
                .admit(schema, WorthQueryAdmissionClock::system())
                .map_err(|_| SharedAccessDenial::HostUnavailable)?
                .authenticate_local(request_scope)
                .map_err(|_| SharedAccessDenial::HostUnavailable)
        },
    }
}

impl worth_query_host::InstallableProgram for BoardProgram {
    type Schema = BoardSchema;

    fn branch_authorization() -> Option<BranchAuthorization<BoardSchema>> {
        let governs = || {
            WorthQueryEligibilityQuestion::new(
            Desktop,
            ApplicationAbilityRef::<BoardSchema, FixtureOwnerAuthorization, Owner>::from_schema_identifiers(
                "RunFixtureOperations", "Owner",
            ),
            OwnerRow::COL.owner_id,
            1_u64,
        )
        };
        Some(
            BranchAuthorization::reading(governs())
                .creating(governs())
                .merging(governs()),
        )
    }
}

pub type BoardHome = WorthQueryApplicationHome<BoardSchema, BoardProgram>;
pub const OWNER: &str = "owner";
pub const ALICE: &str = "alice";
pub const PROJECT: &str = "project-1";

pub fn identity(subject: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(BoardIssuer, subject).unwrap()
}

pub(super) fn local(subject: &str) -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        identity(subject),
        BoardAudience,
        LocalProcess,
        Duration::from_secs(600),
    )
    .unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<BoardSchema>,
    installed: &WorthQueryInstalledApplicationSchema<BoardSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let binding = installed
        .principal_binding(OwnerBinding::reference())
        .unwrap();
    for (id, subject) in [(1_u64, OWNER), (2, ALICE)] {
        graph.bind_principal(
            &binding,
            WorthQueryApplicationPrincipalKey::new(subject).unwrap(),
            id,
            identity(subject),
            WorthQueryPrincipalMappingStatus::Enabled,
        )?;
    }
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            Project::reference(),
            WorthQueryApplicationEntityKey::new(PROJECT).unwrap(),
        )
        .field(ProjectRow::COL.project_id, PROJECT.to_owned())
        .field(ProjectRow::COL.name, "Launch".to_owned())
        .field(ProjectRow::COL.listing, "draft".to_owned()),
    )?;
    let project = || WorthQueryApplicationEntityKey::new(PROJECT).unwrap();
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        ProjectDirectory::reference(),
        "directory-entry",
        project(),
        project(),
    ))?;
    Ok(())
}

pub fn open(path: &std::path::Path) -> BoardHome {
    WorthQueryApplicationHome::open_directory(path, config())
        .unwrap_or_else(|denial| panic!("board Home opens: {denial}"))
}

pub fn open_memory() -> BoardHome {
    WorthQueryApplicationHome::open_memory(config()).unwrap_or_else(|denial| {
        if let worth_query_host::facade::WorthQueryDirectoryOpenDenial::Home(refused) = &denial {
            panic!(
                "memory board prepare: {:?}",
                refused.phase().preparation_denial()
            );
        }
        panic!("board Home opens: {denial:?}");
    })
}

pub(super) fn config() -> WorthQueryHomeConfig<'static, BoardSchema, BoardProgram> {
    let build = ApplicationBuildIdentity::parse("5c5c5c5c-5c5c-4c5c-8c5c-5c5c5c5c5c5c").unwrap();
    let runtime = BoardRuntime::new(
        project_access::ScopeGrantHandler,
        project_access::ScopeRevokeHandler,
    );
    WorthQueryHomeConfig::new(build, (runtime,))
        .with_initial_state(|_, graph, installed| seed(graph, installed))
}

pub fn owner(home: &BoardHome) -> WorthQueryAuthenticatedExternalPrincipal<BoardSchema> {
    let clock = WorthQueryAdmissionClock::system();
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    );
    local(OWNER)
        .admit(home.primary_graph().installed_schema(), clock)
        .expect("local owner admits")
        .authenticate_local(&scope)
        .expect("local owner authenticates")
}
