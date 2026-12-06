//! Registry transfer through the recorded Directory Home transition.
use std::{
    num::NonZeroUsize,
    path::{Path, PathBuf},
    time::Duration,
};
use worth_query_decl::facade::{application_program::*, application_schema::*};
use worth_query_host::facade::{
    admission::authenticated_principal::*,
    application_contribution::{
        with_bootstrap_advancement, WorthQueryApplicationContributionTuple,
    },
    application_installation::{
        ApplicationBuildIdentity, WorthQueryApplicationLimits, WorthQueryApplicationProgramRoster,
    },
    branches::BranchName,
    domain::WorthQueryInstalledApplicationSchema,
    home_program_transition::{
        WorthQueryHomeProgramTransitionReadSource, WorthQueryHomeProgramTransitionTarget,
    },
    primary_graph::{WorthQueryPrimaryGraphBootstrap, WorthQueryPrimaryGraphInstallationDenial},
    principal_registry::{
        PrincipalRegistryKindTransfer, PrincipalRegistryMigration, PrincipalRegistryMigrationDenial,
    },
    WorthQueryApplicationHome, WorthQueryApplicationHomeLocation, WorthQueryApplicationHomeRequest,
    WorthQueryHomeCloseOptions, WorthQueryHomeConfig, WorthQueryHomeProgramTransitionDenial,
    WorthQueryHomeProgramTransitionOpenPhase, WorthQueryHomeProgramTransitionPlan,
    WorthQueryHomeProgramTransitionStep, DEFAULT_HOST_EXECUTION_POLICY,
};
use worth_relational::facade::{
    indexes::DerivedIndexMaintenanceBudget,
    schema::{
        FreeFormSchemaDiffIntent, HistoricalInterpretationSensitivity, ProposedSchemaTransition,
        SchemaDiffAtom, SchemaDiffDetail, SchemaElementKind, SchemaElementRef,
        SchemaPublicationImpact, SchemaStratum, SchemaSubscriberImpact,
    },
};

use super::{
    legacy::*,
    program,
    schema::{accounts, StockSchema},
};

#[test]
fn a_main_only_registry_is_transferred_once_and_recovers_cold() {
    let path = directory("registry-import");
    let clock = WorthQueryAdmissionClock::system();
    seed_legacy(&path, &clock, false);
    let home = transition(&path, &clock).expect("the explicit import opens the successor");
    let boss = home.session(program::principal(&home, &clock, program::BOSS.0));
    let global = boss.global();
    assert_eq!(global.snapshot().unwrap().rev().sequence().position(), 1);
    let action = accounts::OnboardPrincipal {
        directory: program::CATALOG.to_owned(),
        identity: program::identity("new-clerk"),
        principal: 2,
    }
    .action(&global)
    .unwrap();
    let receipt = global
        .run(action)
        .expect("the imported account and enrollment authorize onboarding");
    assert_eq!(receipt.principal_sequence().position(), 1);
    drop(boss);
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();

    let home = program::open(&clock, Some(&path), false);
    let clerk = home.session(program::principal(&home, &clock, "new-clerk"));
    let global = clerk.global();
    let action = accounts::OnboardPrincipal {
        directory: program::CATALOG.to_owned(),
        identity: program::identity("other-clerk"),
        principal: 3,
    }
    .action(&global)
    .unwrap();
    assert_eq!(
        global.run(action).unwrap().principal_sequence(),
        receipt.sequence()
    );
}

#[test]
fn a_diverged_live_branch_refuses_registry_import() {
    let path = directory("divergent-registry");
    let clock = WorthQueryAdmissionClock::system();
    seed_legacy(&path, &clock, true);
    let refusal = transition(&path, &clock)
        .err()
        .expect("divergence must refuse import");
    assert!(
        matches!(
            refusal.phase(),
            WorthQueryHomeProgramTransitionOpenPhase::Transition {
                cause: WorthQueryHomeProgramTransitionDenial::PrincipalRegistry(
                    PrincipalRegistryMigrationDenial::DivergentBranchPrincipalRegistry { branch },
                ),
                ..
            } if branch == "edits",
        ),
        "{refusal}"
    );
}

fn seed_legacy(path: &Path, clock: &WorthQueryAdmissionClock, diverge: bool) {
    let config = WorthQueryHomeConfig::new(build(), (LegacyRuntime::new(),))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, schema| seed(graph, schema));
    let home =
        WorthQueryApplicationHome::<LegacySchema, LegacyProgram>::open_directory(path, config)
            .unwrap();
    if diverge {
        let scope = WorthQueryRequestScope::new(
            None,
            WorthQueryCancellationSource::new().token(),
            clock.clone(),
        );
        let local = WorthQueryLocalProcessPrincipal::new(
            program::identity(program::BOSS.0),
            program::StockAudience,
            program::LocalProcess,
            Duration::from_secs(600),
        )
        .unwrap();
        let principal = local
            .admit(home.runtime().installed_schema(), clock.clone())
            .unwrap()
            .authenticate_local(&scope)
            .unwrap();
        let admin = home.session(principal);
        let head = admin.branches().observe(admin.branch()).unwrap();
        let branch = admin
            .branches()
            .create_branch(
                admin.branch(),
                &BranchName::new("edits").unwrap(),
                head.revision(),
            )
            .unwrap()
            .branch();
        admin.on_branch(branch).run(SetStatus {
            account: program::identity(program::BOSS.0),
        }).unwrap();
    }
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
}

type Refused = worth_query_host::facade::WorthQueryHomeProgramTransitionOpenRefused<
    LegacySchema,
    LegacyProgram,
    StockSchema,
    program::StockProgram,
>;

fn transition(
    path: &Path,
    clock: &WorthQueryAdmissionClock,
) -> Result<program::StockHome, Refused> {
    let before = request::<LegacySchema, LegacyProgram>(path, clock, (LegacyRuntime::new(),));
    let after =
        request::<StockSchema, program::StockProgram>(path, clock, (program::StockRuntime::new(),));
    let resources = DerivedIndexMaintenanceBudget {
        maximum_work_units: Some(10_000),
        maximum_cold_record_slots: Some(1000),
        maximum_derived_rows: Some(1000),
    };
    let request = after
        .with_program_transition(before, resources, retire_legacy_authority)
        .with_principal_registry_migration(PrincipalRegistryMigration {
            entities: ["PrincipalAccount", "Clerk", "Catalog"]
                .map(transfer)
                .into(),
            relations: ["PrincipalAccountTarget", "PrincipalDirectory"]
                .map(transfer)
                .into(),
            maximum_work_per_kind: NonZeroUsize::new(64).unwrap(),
        });
    with_bootstrap_advancement(DEFAULT_HOST_EXECUTION_POLICY, |phase| {
        request.open_in_advancement(&phase)
    })
    .unwrap()
}

fn retire_legacy_authority(
    from: &WorthQueryHomeProgramTransitionReadSource<'_, '_>,
    to: &WorthQueryHomeProgramTransitionTarget<'_>,
) -> Result<WorthQueryHomeProgramTransitionPlan, WorthQueryPrimaryGraphInstallationDenial> {
    let (source_schema_id, source_schema_version_id) = from
        .schema_registry()
        .authoritative_schema_basis()
        .unwrap()
        .unwrap();
    let (target_schema_id, target_schema_version_id) = to
        .schema_registry()
        .authoritative_schema_basis()
        .unwrap()
        .unwrap();
    let difference = SchemaDiffAtom::new(
        SchemaElementRef::new(
            SchemaElementKind::Schema,
            target_schema_id.clone(),
            target_schema_version_id,
            None,
            "principal registry",
        ),
        vec![SchemaStratum::PublicationContract],
        SchemaPublicationImpact::ObservableSurfaceChanged,
        SchemaSubscriberImpact::None,
        HistoricalInterpretationSensitivity::NotSensitive,
        SchemaDiffDetail::FreeText {
            detail: "transfer principal authority to global truth".into(),
            declared_intent: FreeFormSchemaDiffIntent::Additive,
        },
    );
    Ok(WorthQueryHomeProgramTransitionPlan {
        target: 0,
        schema_transition: Some((
            ProposedSchemaTransition {
                source_schema_id,
                source_schema_version_id,
                target_schema_id,
                target_schema_version_id,
                diff_atoms: vec![difference],
            },
            None,
        )),
        steps: vec![WorthQueryHomeProgramTransitionStep {
            batches: Vec::new(),
        }],
    })
}

fn request<S, P>(
    path: &Path,
    clock: &WorthQueryAdmissionClock,
    configuration: <P::Contributions as WorthQueryApplicationContributionTuple<S>>::Configuration,
) -> WorthQueryApplicationHomeRequest<'static, S, P>
where
    S: ApplicationSchemaComposition,
    P: ApplicationProgramDefinition<S> + 'static,
    P::Contributions: WorthQueryApplicationContributionTuple<S>,
{
    let declaration = S::declaration().unwrap();
    let program = ApplicationProgramAuthoring::<S, P>::begin()
        .with_schema(&declaration)
        .validated_program()
        .unwrap();
    WorthQueryApplicationHomeRequest::new(
        WorthQueryApplicationHomeLocation::Directory(path.to_owned()),
        program,
        WorthQueryApplicationProgramRoster::new(),
        declaration,
        configuration,
        build(),
        WorthQueryApplicationLimits::bounded_serial(clock.clone())
            .with_execution_policy(DEFAULT_HOST_EXECUTION_POLICY)
            .install()
            .unwrap(),
        |_: &_,
         _: &mut WorthQueryPrimaryGraphBootstrap<S>,
         _: &WorthQueryInstalledApplicationSchema<S>| {
            panic!("a recorded Home's transition never initializes branched state")
        },
    )
}

fn transfer(name: &str) -> PrincipalRegistryKindTransfer {
    PrincipalRegistryKindTransfer {
        predecessor: name.to_owned(),
        global: name.to_owned(),
    }
}

fn directory(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()))
}

fn build() -> ApplicationBuildIdentity {
    ApplicationBuildIdentity::parse("5e1f0e1f-0000-4000-8000-5e1f0e1f0000").unwrap()
}
