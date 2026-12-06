//! Program, policy installation (transitive reflexive, transitive strict,
//! non-vacuous `forward_all`, and `ne_actor`), and seeded cyclic hierarchy.
use std::time::Duration;

use worth_query_decl::facade::application_schema::fragment::Registration;
use worth_query_decl::facade::application_schema::{
    ApplicationAuthorizationFieldConditions, ApplicationAuthorizationPathBuilder as Path,
    ApplicationAuthorizationRule, ApplicationAuthorizationTransitiveDepth,
    ApplicationSchemaDeclarationBuilder, ApplicationSchemaDeclarationDenial,
};
use worth_query_decl::facade::authentication::*;
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_installation::ApplicationBuildIdentity,
    branches::BranchAuthorization, domain::WorthQueryInstalledApplicationSchema,
    eligibility::WorthQueryEligibilityQuestion, primary_graph::*, worth_query_application_program,
    WorthQueryApplicationHome, WorthQueryHomeConfig,
};
use worth_query_host::InstallableProgram;

use super::live_reachability::{ReadIndexedDocumentBinding, ReadIndexedDocumentQuery};
use super::schema::*;

worth_query_decl::facade::worth_query_authentication_method!(TransitiveMethod);
worth_query_decl::facade::worth_query_authentication_audience!(TransitiveAudience);
worth_query_decl::facade::worth_query_principal_issuer!(TransitiveIssuer);

pub struct TransitiveAccess;
impl Registration<TransitiveSchema> for TransitiveAccess {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<TransitiveSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<TransitiveSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        let depth3 = ApplicationAuthorizationTransitiveDepth::new(3).expect("depth 3 valid");
        let read_via_folder = Path::from_principal(User::reference())
            .forward(MemberOf::reference())
            .transitive_forward(Subfolder::reference(), depth3)
            .forward(FolderDoc::reference())
            .when(DocumentRow::COL.author_id.ne_actor(UserRow::COL.user_id))
            .allow(Document::reference());
        let read_strict_sub = Path::from_principal(User::reference())
            .forward(MemberOf::reference())
            .transitive_forward_strict(Subfolder::reference(), depth3)
            .forward(FolderDoc::reference())
            .allow(Document::reference());
        let read_cleared = Path::from_principal(User::reference())
            .forward(HoldsClearance::reference())
            .forward_all(DocRequires::reference())
            .allow(Document::reference());
        let full_depth = ApplicationAuthorizationTransitiveDepth::new(5).unwrap();
        let shallow_depth = ApplicationAuthorizationTransitiveDepth::new(1).unwrap();
        let allowed = Path::from_principal(User::reference())
            .forward(MemberOf::reference())
            .transitive_forward(Subfolder::reference(), full_depth)
            .forward(FolderDoc::reference())
            .allow(Document::reference());
        let direct = Path::from_principal(User::reference())
            .forward(HoldsClearance::reference())
            .forward(DocRequires::reference())
            .allow(Document::reference());
        let blocked = |depth| {
            Path::from_principal(User::reference())
                .forward(MemberOf::reference())
                .transitive_forward_strict(Subfolder::reference(), depth)
                .forward(FolderDoc::reference())
                .when(DocumentRow::COL.doc_id.eq("D2".to_owned()))
                .deny(Document::reference())
        };
        let deny_all = Path::from_principal(User::reference())
            .forward(HoldsClearance::reference())
            .forward_all(DocRequires::reference())
            .deny(Document::reference());
        let blocked_rule = ApplicationAuthorizationRule::new()
            .path(direct)
            .path(allowed.clone())
            .path(blocked(full_depth))
            .path(deny_all);
        let uncertain_rule = ApplicationAuthorizationRule::new()
            .path(allowed)
            .path(blocked(shallow_depth));
        let closure_depth = ApplicationAuthorizationTransitiveDepth::new(4).unwrap();
        let through_closure = || {
            Path::from_principal(User::reference())
                .forward(MemberOf::reference())
                .transitive_forward(Subfolder::reference(), closure_depth)
                .forward(FolderDoc::reference())
                .allow(Document::reference())
        };
        let admin_graph = Path::from_principal(User::reference())
            .forward(MemberOf::reference())
            .allow(Folder::reference());

        Ok(builder
            .policy(BlockedPolicy::reference())
            .policy(UncertainPolicy::reference())
            .ability_rule(
                ReadUnlessBlocked::reference(),
                BlockedPolicy::reference(),
                blocked_rule,
            )
            .ability_rule(
                ReadUnlessUncertain::reference(),
                UncertainPolicy::reference(),
                uncertain_rule,
            )
            .ability(ReadStrictSub::reference())
            .ability(ReadCleared::reference())
            .ability(AdminGraph::reference())
            .policy(FolderPolicy::reference())
            .policy(StrictSubPolicy::reference())
            .policy(ClearancePolicy::reference())
            .policy(AdminPolicy::reference())
            .ability_rule(
                ReadViaFolder::reference(),
                FolderPolicy::reference(),
                ApplicationAuthorizationRule::from(read_via_folder),
            )
            .ability_policy(
                ReadStrictSub::reference(),
                StrictSubPolicy::reference(),
                [read_strict_sub],
            )
            .ability_policy(
                ReadCleared::reference(),
                ClearancePolicy::reference(),
                [read_cleared],
            )
            .ability_policy(
                AdminGraph::reference(),
                AdminPolicy::reference(),
                [admin_graph],
            )
            .ability(ReadMaterialized::reference())
            .ability(ReadTwin::reference())
            .policy(MaterializedPolicy::reference())
            .policy(TwinPolicy::reference())
            .ability_policy(
                ReadMaterialized::reference(),
                MaterializedPolicy::reference(),
                [through_closure()],
            )
            .ability_policy(ReadTwin::reference(), TwinPolicy::reference(), [through_closure()])
            .materialized_ability(ReadMaterialized::reference(), "read_materialized", 4_096))
    }
}

worth_query_application_program! {
    pub program TransitiveProgram for TransitiveSchema {
        identity: "rebac.transitive.dx.program.v1",
        contribution: TransitiveContribution {
            identity: "rebac.transitive.dx.contribution.v1",
            members: [Records, UserBinding, TransitiveAccess],
        },
        feature: TransitiveFeature => TransitiveDefinition / TransitiveRuntime {
            identity: "rebac.transitive.dx.feature.v1",
            action edit_graph(EditGraphBinding, GraphEdited, EditGraphHandler) as EditAction {};
            query(ReadIndexedDocumentBinding) { definition: ReadIndexedDocumentQuery::definition(); };
        }
    }
}

impl InstallableProgram for TransitiveProgram {
    type Schema = TransitiveSchema;

    fn branch_authorization() -> Option<BranchAuthorization<TransitiveSchema>> {
        let admin = || {
            WorthQueryEligibilityQuestion::new(
                Desktop,
                AdminGraph::reference(),
                FolderRow::COL.folder_id,
                "F_ADMIN".to_owned(),
            )
        };
        Some(
            BranchAuthorization::reading(admin())
                .creating(admin())
                .merging(admin()),
        )
    }
}

pub type TransitiveHome = WorthQueryApplicationHome<TransitiveSchema, TransitiveProgram>;

fn key<E>(text: &str) -> WorthQueryApplicationEntityKey<TransitiveSchema, E> {
    WorthQueryApplicationEntityKey::new(text).expect("key")
}

fn identity(name: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(TransitiveIssuer, name).expect("identity")
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<TransitiveSchema>,
    installed: &WorthQueryInstalledApplicationSchema<TransitiveSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let binding = installed
        .principal_binding(UserBinding::reference())
        .expect("principal binding");
    for (name, id) in [("alice", 1_u64), ("bob", 2), ("outsider", 3), ("admin", 9)] {
        let pkey = WorthQueryApplicationPrincipalKey::new(name).unwrap();
        graph.bind_principal(
            &binding,
            pkey,
            id,
            identity(name),
            WorthQueryPrincipalMappingStatus::Enabled,
        )?;
    }
    for folder in ["F0", "F1", "F2", "F3", "F4", "F_ADMIN"] {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Folder::reference(), key(folder))
                .field(FolderRow::COL.folder_id, folder.to_owned()),
        )?;
    }
    for clearance in ["C1", "C2", "C3"] {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Clearance::reference(), key(clearance))
                .field(ClearanceRow::COL.clearance_id, clearance.to_owned()),
        )?;
    }
    // Hierarchy: F0 -> F1 -> F2 -> F3 -> F4, plus cycle F2 -> F1.
    for (from, to) in [
        ("F0", "F1"),
        ("F1", "F2"),
        ("F2", "F3"),
        ("F3", "F4"),
        ("F2", "F1"),
    ] {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            Subfolder::reference(),
            format!("sub-{from}-{to}"),
            key(from),
            key(to),
        ))?;
    }
    // Memberships: alice in F0, bob in F2 (inside cycle), admin in F_ADMIN.
    for (user, folder) in [("alice", "F0"), ("bob", "F2"), ("admin", "F_ADMIN")] {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            MemberOf::reference(),
            format!("mem-{user}-{folder}"),
            key(user),
            key(folder),
        ))?;
    }
    // Clearances: alice holds C1 & C2; bob holds C1 only.
    for (user, cl) in [("alice", "C1"), ("alice", "C2"), ("bob", "C1")] {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            HoldsClearance::reference(),
            format!("hold-{user}-{cl}"),
            key(user),
            key(cl),
        ))?;
    }
    // Documents: D0..D4 authored by admin (9), D_SELF authored by alice (1).
    for (doc, folder, author) in [
        ("D0", "F0", 9_u64),
        ("D1", "F1", 9),
        ("D2", "F2", 9),
        ("D3", "F3", 9),
        ("D4", "F4", 9),
        ("D_SELF", "F0", 1),
    ] {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Document::reference(), key(doc))
                .field(DocumentRow::COL.doc_id, doc.to_owned())
                .field(DocumentRow::COL.author_id, author)
                .field(DocumentRow::COL.note, 0_u64),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            FolderDoc::reference(),
            format!("fdoc-{folder}-{doc}"),
            key(folder),
            key(doc),
        ))?;
    }
    // Clearance requirements: D0 has NONE (vacuous -> fail closed), D1 needs {C1, C2}, D2 needs {C1, C3}.
    for (cl, doc) in [("C1", "D1"), ("C2", "D1"), ("C1", "D2"), ("C3", "D2")] {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            DocRequires::reference(),
            format!("req-{cl}-{doc}"),
            key(cl),
            key(doc),
        ))?;
    }
    Ok(())
}

pub fn open_memory(clock: &WorthQueryAdmissionClock) -> TransitiveHome {
    let build = ApplicationBuildIdentity::parse("61406140-6140-4140-8140-614061406140").unwrap();
    WorthQueryApplicationHome::open_memory(
        WorthQueryHomeConfig::new(build, (TransitiveRuntime::new(EditGraphHandler),))
            .with_clock(clock.clone())
            .with_initial_state(|_, graph, installed| seed(graph, installed)),
    )
    .unwrap_or_else(|denial| panic!("Transitive Home opens: {denial:?}"))
}

pub fn principal(
    home: &TransitiveHome,
    clock: &WorthQueryAdmissionClock,
    name: &str,
) -> WorthQueryAuthenticatedExternalPrincipal<TransitiveSchema> {
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    );
    WorthQueryLocalProcessPrincipal::new(
        identity(name),
        TransitiveAudience,
        TransitiveMethod,
        Duration::from_secs(600),
    )
    .unwrap()
    .admit(home.primary_graph().installed_schema(), clock.clone())
    .unwrap()
    .authenticate_local(&scope)
    .unwrap()
}
