//! Paired worlds differ only in a hidden branch's authored source values.
use super::{
    branch_signal_parity::BranchDag,
    program::{self, BodyHome, AREA, BODY_IDS, OUTSIDER, OWNERS},
    readings::Probe,
    schema::*,
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use worth_foundational::facade::WorthValue;
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::Registration, *},
    authentication::*,
    WorthQueryAction,
};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    branches::{BranchAuthorization, BranchName, BranchSignalRoot},
    eligibility::WorthQueryEligibilityQuestion,
    primary_graph::ObservationPolicy,
    WorthQueryHomeCloseOptions, WorthQueryUserFacingRefusal,
};

const REVOKE: ApplicationIdentityNamespace =
    worth_query_decl::facade::worth_query_identity_namespace!("session-reading.disable-watcher.v1");

#[derive(Clone, Debug, PartialEq, Eq, WorthValue, serde::Deserialize, WorthQueryAction)]
#[worth_query(
    schema = BodySchema, context = Desk, namespace = REVOKE,
    scope = MappingRow::COL.external_identity, scope_const = watcher_identity(),
    input = DisableWatcherInput, operation = DisableWatcherOperation,
    binding = DisableWatcherBinding, delivery = WatcherDisabled, body, program, reads(Mapping),
)]
pub(super) struct DisableWatcher {}

fn watcher_identity() -> WorthQueryExternalPrincipalIdentity {
    program::identity(OWNERS[1])
}

pub(super) fn disable_watcher(
) -> ApplicationOperationDefinition<BodySchema, DisableWatcherOperation, DisableWatcher> {
    DisableWatcherOperation::reference()
        .typed_body()
        .assign(
            MappingRow::COL.mapping_status,
            WorthQueryPrincipalMappingStatus::Disabled,
        )
        .finish_pure_definition()
        .unwrap()
}

/// Both owners can read the branch catalog while only the first owns branch writes.
pub struct CatalogRead;

impl CatalogRead {
    fn ability() -> ApplicationAbilityRef<BodySchema, Self, Owner> {
        ApplicationAbilityRef::from_schema_identifiers(
            "ReadBodyBranchCatalog",
            Owner::reference().name(),
        )
    }

    pub(super) fn authorization() -> BranchAuthorization<BodySchema> {
        BranchAuthorization::reading(WorthQueryEligibilityQuestion::new(
            Desk,
            Self::ability(),
            OwnerRow::COL.id,
            OWNERS[0],
        ))
    }
}

impl Registration<BodySchema> for CatalogRead {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<BodySchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<BodySchema>, ApplicationSchemaDeclarationDenial>
    {
        let owner = Owner::reference();
        let policy = ApplicationPolicyRef::<BodySchema, Self>::from_schema_identifier(
            "ReadBodyBranchCatalogPolicy",
        );
        let direct = ApplicationAuthorizationPathBuilder::from_principal(owner)
            .where_equal(
                OwnerRow::COL.id,
                ApplicationEncodedScalarValue::try_new(OWNERS[0]).unwrap(),
            )
            .unwrap()
            .allow(owner);
        let delegated = ApplicationAuthorizationPathBuilder::from_principal(owner)
            .forward(CatalogGrant::reference())
            .allow(owner);
        Ok(schema
            .ability(Self::ability())
            .policy(policy)
            .ability_policy(Self::ability(), policy, [direct, delegated]))
    }
}

#[test]
fn hidden_branch_values_do_not_change_denials_or_revoked_watch_delivery() {
    let directory = crate::test_directory::TestDirectory::new("branch-signal-disclosure");
    let clock = WorthQueryAdmissionClock::system();
    let mut memory = None;
    for (medium, tamper) in [("memory", false), ("directory", false), ("tampered", true)] {
        let mut pair = Vec::new();
        for (world, secret) in [40, 82].into_iter().enumerate() {
            let path =
                (medium != "memory").then(|| directory.path().join(format!("{medium}-{world}")));
            let observations = paired_world(path.as_deref(), &clock, secret, tamper);
            pair.push(observations);
        }
        assert_eq!(
            pair[0], pair[1],
            "{medium}: a hidden value affected a response"
        );
        if let Some(expected) = &memory {
            assert_eq!(&pair[0], expected);
        } else {
            memory = Some(pair.remove(0));
        }
    }
}

fn paired_world(
    path: Option<&Path>,
    clock: &WorthQueryAdmissionClock,
    secret: u64,
    tamper: bool,
) -> Vec<String> {
    let probe = Probe::default();
    let name = BranchName::new("hidden").unwrap();
    let mut home = program::open_on(path, clock, &probe, false).unwrap();
    let root = BranchSignalRoot::<BodySchema, BranchDag>::new(BODY_IDS[0]);
    let expected = AREA / 2 + secret / 2;
    {
        let admin = home
            .local_session(program::local(OWNERS[0]), clock)
            .unwrap();
        let branches = admin.branches();
        let main = admin.branch();
        let basis = branches.observe(main).unwrap().revision();
        let branch = branches.create_branch(main, &name, basis).unwrap().branch();
        let editor = admin.clone().on_branch(branch);
        editor
            .run(Edit {
                body: BODY_IDS[0],
                verb: Verb::Resize(secret),
            })
            .unwrap();
        let comparison = branches
            .compare_derived_to_target(&branch, &main, &root)
            .unwrap();
        assert_eq!(*comparison.branch_value(), expected);
        assert_eq!(*comparison.target_value(), AREA);
    }
    if let Some(directory) = path {
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap();
        let files = page_files(&directory.join("families/signal-overlays"));
        assert_eq!(files.len(), 2, "the owner wrote both scoped pages");
        if tamper {
            for file in files {
                let mut bytes = std::fs::read(&file).unwrap();
                *bytes.last_mut().unwrap() ^= 1;
                std::fs::write(file, bytes).unwrap();
            }
        }
        home = program::open_on(Some(directory), clock, &probe, false).unwrap();
    }
    let owner_computes = if path.is_some() && !tamper { 1 } else { 200 };
    let observed = observe(&home, clock, &name, &probe, (expected, owner_computes));
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap();
    observed
}

fn observe(
    home: &BodyHome,
    clock: &WorthQueryAdmissionClock,
    name: &BranchName,
    probe: &Probe,
    (expected, owner_computes): (u64, usize),
) -> Vec<String> {
    let root = &BranchSignalRoot::<BodySchema, BranchDag>::new(BODY_IDS[0]);
    let admin = home
        .local_session(program::local(OWNERS[0]), clock)
        .unwrap();
    let outsider = home.local_session(program::local(OUTSIDER), clock).unwrap();
    let watcher = home
        .local_session(program::local(OWNERS[1]), clock)
        .unwrap();
    let main = admin.branch();
    let branch = admin.branches().branch(name).unwrap().unwrap().branch();
    let before = probe.computes();
    let mut answers = vec![
        denial(outsider.branches().live_graph(&branch)),
        denial(
            outsider
                .branches()
                .compare_derived_to_target(&branch, &main, root),
        ),
    ];
    assert_eq!(
        probe.computes(),
        before,
        "denied requests cannot open the evaluator"
    );

    let graph = watcher.branches().live_graph(&branch).unwrap();
    let mut watch = graph
        .observe(ObservationPolicy::meaningful_change())
        .subscribe_reading::<BranchDag>(root)
        .unwrap();
    assert_eq!(*watch.current().unwrap(), expected);
    assert_eq!(
        probe.computes() - before,
        200,
        "a different scope computes from truth"
    );
    let before = probe.computes();
    let owner_view = admin.branches().live_graph(&branch).unwrap();
    let owner_watch = owner_view
        .observe(ObservationPolicy::meaningful_change())
        .subscribe_reading::<BranchDag>(root)
        .unwrap();
    assert_eq!(
        *owner_watch.current().unwrap(),
        expected,
        "the exact scoped value survives cache reuse or reconstruction"
    );
    assert_eq!(probe.computes() - before, owner_computes);

    let editor = admin.clone().on_branch(branch);
    editor
        .run(Edit {
            body: BODY_IDS[0],
            verb: Verb::Resize(2 * expected),
        })
        .unwrap();
    editor.run(DisableWatcher {}).unwrap();
    answers.push(denial(
        watcher
            .branches()
            .compare_derived_to_target(&branch, &main, root),
    ));
    answers.push(denial(watch.current()));
    answers.push(denial(watch.next(Duration::ZERO)));
    let main_answer = watcher
        .branches()
        .live_graph(&main)
        .unwrap()
        .observe(ObservationPolicy::meaningful_change())
        .subscribe_reading::<BranchDag>(root)
        .unwrap();
    answers.push(format!("{:016x}", *main_answer.current().unwrap()));

    admin.run(DisableWatcher {}).unwrap();
    let before = probe.computes();
    answers.push(denial(watcher.branches().live_graph(&branch)));
    answers.push(denial(watch.current()));
    let revoked = denial(watch.next(Duration::ZERO));
    admin.branches().delete_branch(name).unwrap();
    assert_eq!(denial(watch.next(Duration::ZERO)), revoked);
    answers.push(revoked);
    assert_eq!(probe.computes(), before);
    answers
}

fn denial<T>(result: Result<T, impl WorthQueryUserFacingRefusal>) -> String {
    let summary = result
        .err()
        .expect("the undisclosed action must refuse")
        .user_summary();
    format!(
        "{:?}|{:?}|{}",
        summary.code(),
        summary.category(),
        summary.user_message()
    )
}

fn page_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(root).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            files.extend(page_files(&entry.path()));
        } else if entry
            .path()
            .extension()
            .is_some_and(|extension| extension == "page")
        {
            files.push(entry.path());
        }
    }
    files
}
