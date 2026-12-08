//! The QMS program: the registry and access join the contribution as members,
//! and the seeded site holds one operator per verdict an approver can reach.
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::facade::application_program::ApplicationProgramAuthoring;
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_decl::facade::authentication::*;
use worth_query_host::facade::{
    admission::authenticated_principal::*,
    application_contribution::with_bootstrap_advancement,
    application_installation::{
        ApplicationBuildIdentity, WorthQueryApplicationLimits, WorthQueryApplicationProgramRoster,
    },
    branches::{BranchAuthorization, DisclosureScope},
    domain::WorthQueryInstalledApplicationSchema,
    eligibility::WorthQueryEligibilityQuestion,
    forks::ForkAuthorization,
    primary_graph::*,
    runtime::time::ControlledTime,
    worth_query_application_program, WorthQueryApplicationHome, WorthQueryApplicationHomeLocation,
    WorthQueryApplicationHomeRequest, WorthQueryHomeConfig, DEFAULT_HOST_EXECUTION_POLICY,
};
use worth_query_host::InstallableProgram;

use super::cost::BenchmarkOperations;
use super::live_principal::{
    WatchDocumentBinding, WatchDocumentKeyBinding, WatchDocumentKeyQuery, WatchDocumentQuery,
};
use super::operator_registration::*;
use super::roles::*;
use super::schema::*;

worth_query_decl::facade::worth_query_principal_issuer!(pub QmsIssuer);
worth_query_decl::facade::worth_query_authentication_audience!(pub QmsAudience);
worth_query_decl::facade::worth_query_authentication_method!(pub LocalProcess);

worth_query_application_program! {
    pub program QmsProgram for QmsSchema {
        identity: "rebac.qms.dx.program.v1",
        contribution: QmsContribution {
            identity: "rebac.qms.dx.contribution.v1",
            members: [Records, Qms, QmsAccess, BenchmarkOperations],
        },
        feature: QmsFeature => QmsDefinition / QmsRuntime {
            identity: "rebac.qms.dx.feature.v1",
            query(SiteDocumentsBinding) { definition: SiteDocumentsQuery::definition(); };
            query(WatchDocumentBinding) { definition: WatchDocumentQuery::definition(); };
            query(WatchDocumentKeyBinding) { definition: WatchDocumentKeyQuery::definition(); };
            body_action(ApproveDocumentBinding, DocumentApproved) as ApproveAction {
                operation: approve_document_operation();
            };
            action assign(AssignDocumentRoleBinding, DocumentRoleAssigned, AssignRoleHandler)
                as AssignAction {};
            action revoke(RevokeAssignmentBinding, AssignmentRevoked, RevokeAssignmentHandler)
                as RevokeAction {};
            action publish(PublishDocumentBinding, DocumentPublished, PublishDocumentHandler)
                as PublishAction {};
            action register(RegisterOperatorBinding, OperatorRegistered, RegisterOperatorHandler)
                as RegisterAction {};
        }
    }
}

pub type QmsHome = WorthQueryApplicationHome<QmsSchema, QmsProgram>;
pub type Principal = WorthQueryAuthenticatedExternalPrincipal<QmsSchema>;

pub const SITE: &str = "S1";
/// A second site with its own administrator and no shared accounts.
pub const OTHER_SITE: &str = "S2";
/// Published documents; `D1` carries the seeded document roles.
pub const DOCUMENTS: [&str; 5] = ["D1", "D2", "D3", "D4", "D5"];

/// Seeded operators: (subject, operator id, enabled, site).
pub(super) const OPERATORS: [(&str, u64, bool, &str); 11] = [
    ("admin", 1, true, SITE),
    ("alice", 2, true, SITE),
    ("bob", 3, true, SITE),
    ("carol", 4, true, SITE),
    ("dave", 5, false, SITE),
    ("erin", 6, true, SITE),
    ("admin2", 7, true, OTHER_SITE),
    ("hugo", 81, true, SITE),
    ("ines", 82, true, SITE),
    ("jade", 83, true, SITE),
    ("branch-manager", 84, true, SITE),
];

/// Seeded document roles: (key, holder, role, document).
const DOCUMENT_ROLES: [(&str, &str, &str, &str); 4] = [
    ("alice-approves-d1", "alice", "approver", "D1"),
    ("bob-authors-d1", "bob", "author", "D1"),
    ("bob-approves-d1", "bob", "approver", "D1"),
    ("dave-approves-d1", "dave", "approver", "D1"),
];

/// Seeded site roles: (key, holder, role, site).
const SITE_ROLES: [(&str, &str, &str, &str); 11] = [
    ("admin-site", "admin", "admin", SITE),
    ("admin-reads-site", "admin", "reader", SITE),
    ("carol-reads-site", "carol", "reader", SITE),
    ("admin2-site", "admin2", "admin", OTHER_SITE),
    ("hugo-audits-site", "hugo", "branch-auditor", SITE),
    ("hugo-merges-site", "hugo", "branch-merger", SITE),
    ("ines-merges-site", "ines", "branch-merger", SITE),
    ("jade-reads-site", "jade", "reader", SITE),
    ("jade-audits-site", "jade", "branch-auditor", SITE),
    ("frank-reads-site", "frank", "reader", SITE),
    ("branch-manager-site", "branch-manager", "admin", SITE),
];

pub fn identity(subject: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(QmsIssuer, subject).unwrap()
}

pub(super) fn key<Entity>(value: &str) -> WorthQueryApplicationEntityKey<QmsSchema, Entity> {
    WorthQueryApplicationEntityKey::new(value.to_owned()).unwrap()
}

pub(super) fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<QmsSchema>,
    _installed: &WorthQueryInstalledApplicationSchema<QmsSchema>,
    additional_documents: usize,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    for site in [SITE, OTHER_SITE] {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Site::reference(), key(site))
                .field(SiteRow::COL.site_id, site.to_owned()),
        )?;
    }
    for (subject, id, _, _) in OPERATORS.into_iter().chain([("frank", 10, false, SITE)]) {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Operator::reference(), key(subject))
                .field(OperatorRow::COL.operator_id, id),
        )?;
    }
    for document in DOCUMENTS
        .into_iter()
        .map(str::to_owned)
        .chain((0..additional_documents).map(|i| format!("key-{i:04}")))
    {
        let document = document.as_str();
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Document::reference(), key(document))
                .field(DocumentRow::COL.document_id, document.to_owned())
                .field(DocumentRow::COL.approved, false),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            Publishes::reference(),
            format!("publishes-{document}"),
            key(SITE),
            key(document),
        ))?;
    }
    for (assignment, holder, role, document) in DOCUMENT_ROLES {
        seed_assignment(graph, assignment, holder, role)?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            Covers::reference(),
            format!("covers-{assignment}"),
            key(assignment),
            key(document),
        ))?;
    }
    for (assignment, holder, role, site) in SITE_ROLES {
        seed_assignment(graph, assignment, holder, role)?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            Administers::reference(),
            format!("administers-{assignment}"),
            key(assignment),
            key(site),
        ))?;
    }
    Ok(())
}

/// One active assignment held by `holder`.
pub(super) fn seed_assignment(
    graph: &mut WorthQueryPrimaryGraphBootstrap<QmsSchema>,
    assignment: &str,
    holder: &str,
    role: &str,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Assignment::reference(), key(assignment))
            .field(AssignmentRow::COL.assignment_id, assignment.to_owned())
            .field(AssignmentRow::COL.role, role.to_owned())
            .field(AssignmentRow::COL.active, true),
    )?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        Holds::reference(),
        format!("holds-{assignment}"),
        key(holder),
        key(assignment),
    ))
}

pub(super) fn build() -> ApplicationBuildIdentity {
    ApplicationBuildIdentity::parse("9a3e9a3e-9a3e-4a3e-8a3e-9a3e9a3e9a3e").unwrap()
}

pub(super) fn runtime() -> QmsRuntime {
    QmsRuntime::new(
        AssignRoleHandler,
        RevokeAssignmentHandler,
        PublishDocumentHandler,
        RegisterOperatorHandler,
    )
}

/// Opens (or reopens) the Directory Home at `path`, seeding a fresh one.
pub fn open(path: &Path, clock: &WorthQueryAdmissionClock) -> QmsHome {
    WorthQueryApplicationHome::open_directory(path, config(clock))
        .unwrap_or_else(|denial| panic!("QMS Home opens: {denial:?}"))
}

/// Opens the Home at `path`, or in memory, installed for `site`: its branches
/// are governed by that site's roles in place of the program's own site.
pub fn open_for_site(path: Option<&Path>, clock: &WorthQueryAdmissionClock, site: &str) -> QmsHome {
    let config = config(clock).with_branch_authorization(branches_of(site));
    match path {
        None => WorthQueryApplicationHome::open_memory(config),
        Some(path) => WorthQueryApplicationHome::open_directory(path, config),
    }
    .unwrap_or_else(|denial| panic!("QMS Home opens: {denial:?}"))
}

/// Opens the Home at `path`, or in memory, from a complete Host request
/// installed for `site`, as an application that composes its own request does.
pub fn open_request_for_site(
    path: Option<&Path>,
    clock: &WorthQueryAdmissionClock,
    site: &str,
) -> QmsHome {
    let declaration = QmsSchema::declaration().unwrap();
    let program = ApplicationProgramAuthoring::<QmsSchema, QmsProgram>::begin()
        .with_schema(&declaration)
        .validated_program()
        .unwrap();
    let limits = WorthQueryApplicationLimits::bounded_serial(clock.clone())
        .with_execution_policy(DEFAULT_HOST_EXECUTION_POLICY)
        .install()
        .unwrap();
    let location = match path {
        None => WorthQueryApplicationHomeLocation::MemoryOnly,
        Some(path) => WorthQueryApplicationHomeLocation::Directory(path.to_owned()),
    };
    let request = WorthQueryApplicationHomeRequest::new(
        location,
        program,
        WorthQueryApplicationProgramRoster::new(),
        declaration,
        (runtime(),),
        build(),
        limits,
        |_, graph, installed| seed(graph, installed, 0),
    )
    .with_branch_authorization(branches_of(site))
    .with_global_initial_state(seed_global);
    with_bootstrap_advancement(DEFAULT_HOST_EXECUTION_POLICY, |phase| {
        request.open_in_advancement(&phase)
    })
    .expect("bootstrap advancement opens")
    .unwrap_or_else(|denial| panic!("QMS Home opens from its request: {denial}"))
}

/// Opens the Home at `path`, or in memory, on a trusted clock the court moves.
pub fn open_at(
    path: Option<&Path>,
    clock: &WorthQueryAdmissionClock,
    trusted: &Arc<ControlledTime>,
) -> QmsHome {
    let config = config(clock).with_authorization_time_source(
        WorthQueryRuntimeClock::from(Arc::clone(trusted)).with_admission_clock(clock.clone()),
    );
    match path {
        None => WorthQueryApplicationHome::open_memory(config),
        Some(path) => WorthQueryApplicationHome::open_directory(path, config),
    }
    .unwrap_or_else(|denial| panic!("QMS Home opens: {denial:?}"))
}

pub fn open_with_reachable_documents(
    clock: &WorthQueryAdmissionClock,
    total_documents: usize,
) -> QmsHome {
    WorthQueryApplicationHome::open_memory(
        WorthQueryHomeConfig::new(build(), (runtime(),))
            .with_clock(clock.clone())
            .with_global_initial_state(seed_global)
            .with_initial_state(move |_, graph, installed| {
                seed(graph, installed, total_documents - DOCUMENTS.len())
            }),
    )
    .expect("seed the reachable documents")
}

fn config(
    clock: &WorthQueryAdmissionClock,
) -> WorthQueryHomeConfig<'static, QmsSchema, QmsProgram> {
    WorthQueryHomeConfig::new(build(), (runtime(),))
        .with_clock(clock.clone())
        .with_global_initial_state(seed_global)
        .with_initial_state(|_, graph, installed| seed(graph, installed, 0))
}

/// The site's administrators fork it, may impersonate inside their forks, and
/// govern its branches. Nobody may send a fork's effects. A site reader is shown
/// the documents of a scoped diff it reaches, and reaches each document its site
/// publishes.
impl InstallableProgram for QmsProgram {
    type Schema = QmsSchema;

    fn fork_authorization() -> Option<ForkAuthorization<QmsSchema>> {
        let manages = || on(SITE, ManageOperators::reference());
        Some(ForkAuthorization::forking(manages()).impersonating(manages()))
    }

    fn branch_authorization() -> Option<BranchAuthorization<QmsSchema>> {
        Some(branches_of(SITE))
    }
}

/// The abilities that govern the branches of a Home installed for `site`.
pub fn branches_of(site: &str) -> BranchAuthorization<QmsSchema> {
    let manages = || on(site, ManageOperators::reference());
    BranchAuthorization::reading(on(site, AuditBranches::reference()))
        .creating(manages())
        .deleting(manages())
        .tagging(manages())
        .merging(on(site, MergeBranches::reference()))
        .administering(manages())
        .disclosing(documents(), on(site, ReadDocuments::reference()))
        .reaching(DocumentRow::COL.document_id, |document| {
            WorthQueryEligibilityQuestion::new(
                Qms,
                ReviewDocuments::reference(),
                DocumentRow::COL.document_id,
                document,
            )
        })
}

/// Which documents exist, and whether each is approved.
pub fn documents() -> DisclosureScope<QmsSchema> {
    DisclosureScope::new()
        .entity(Document::reference())
        .column(DocumentRow::COL.document_id)
        .column(DocumentRow::COL.approved)
}

fn on<Ability>(
    site: &str,
    ability: worth_query_decl::facade::application_schema::ApplicationAbilityRef<
        QmsSchema,
        Ability,
        Site,
    >,
) -> WorthQueryEligibilityQuestion<
    QmsSchema,
    Qms,
    Ability,
    <SiteRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<
        { worth_query_decl::facade::application_schema::fragment::column_member("site_id") },
    >>::Selector,
> {
    WorthQueryEligibilityQuestion::new(Qms, ability, SiteRow::COL.site_id, site.to_owned())
}

/// Authenticates `subject` as a local process; the graph decides whether it
/// maps to an enabled operator when it asks or acts.
pub fn principal(home: &QmsHome, clock: &WorthQueryAdmissionClock, subject: &str) -> Principal {
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    );
    WorthQueryLocalProcessPrincipal::new(
        identity(subject),
        QmsAudience,
        LocalProcess,
        Duration::from_secs(600),
    )
    .unwrap()
    .admit(home.primary_graph().installed_schema(), clock.clone())
    .expect("local principal admits")
    .authenticate_local(&scope)
    .expect("local principal authenticates")
}
