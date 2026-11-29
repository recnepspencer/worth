//! A managed Parent loses read authority when its backing grant is revoked.
use worth_query_decl::facade::{WorthManagedIndex, WorthQuery, WorthQueryRow};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    application_entry::{WorthQueryApplicationRequestQueryDenial, WorthQueryGovernedReadAccess},
    shared_access::ScopeAccess,
    WorthQueryTypedManagedIndexRefreshDenial,
};

use super::{
    identity, program,
    schema::{project_access, BoardSchema, Desktop, Project, ProjectDirectory, ProjectId, NS},
    ALICE, PROJECT,
};

// The stock index Source is public and carries only the fixture's public project
// identifier. The project name remains behind its separate governed read.
#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = BoardSchema, root = Project, namespace = NS, member)]
pub struct ProjectKeyRow {
    #[worth_query(field = ProjectId)]
    pub id: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = BoardSchema, context = Desktop, namespace = NS, member,
    result = ProjectKeyRow, root = Project, scope = ProjectId, root_path(ProjectDirectory), limits = 1,
)]
pub struct ProjectIndexSource {
    #[worth_query(scope)]
    pub project: String,
}

#[derive(WorthManagedIndex)]
#[worth_index(
    schema = BoardSchema, record = Project, source = ProjectIndexSourceBinding, probe = String,
    kind = text_prefix(ProjectKeyRow::id()), namespace = "scope.access.dx.key-index", version = 1,
)]
pub struct ProjectKeyIndex;

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = BoardSchema, context = Desktop, namespace = NS, member,
    scope = ProjectId, managed_index = ProjectKeyIndex, lanes = OneShotAndLive, limits = 1,
    disclosure = project_access::disclosure(), disclose_by = project_access::scope_view(),
)]
pub struct FindSharedProject {
    #[worth_query(scope)]
    pub project: String,
    #[worth_query(probe)]
    pub prefix: String,
}

#[test]
fn governed_managed_watch_rechecks_its_grant_on_refresh() {
    let home = program::open_memory();
    let clock = WorthQueryAdmissionClock::system();
    let session = home.local_session(program::local(ALICE), &clock).unwrap();
    let intent = || FindSharedProject {
        project: PROJECT.into(),
        prefix: String::new(),
    };
    let capability = project_access::ScopeReadCapability::reference();
    let operation = project_access::ScopeReadOperation::reference();
    let access = || WorthQueryGovernedReadAccess::new(capability, operation, PROJECT.to_owned());

    let grant = home
        .grant_scope_access(
            PROJECT.to_owned(),
            identity(ALICE),
            ScopeAccess::ReadAndWatch,
        )
        .unwrap();
    session
        .ensure_index_ready_governed(intent(), capability, operation, PROJECT.to_owned())
        .unwrap();
    let mut watch = session
        .live()
        .watch_governed(intent(), access(), None, None)
        .unwrap();
    let [row] = watch.current().unwrap() else {
        panic!("the granted Parent starts with one indexed row");
    };
    assert_eq!(row.id, PROJECT);
    assert!(watch
        .refresh(&session)
        .expect("the grant is still active")
        .is_none());
    home.revoke_scope_access(grant.id()).unwrap();
    assert!(matches!(
        watch.refresh(&session),
        Err(WorthQueryTypedManagedIndexRefreshDenial::Query(
            WorthQueryApplicationRequestQueryDenial::CapabilityAdmission(_)
        ))
    ));
    assert!(watch.current().is_none());
    watch.close().unwrap();
}
