//! Warm Directory Home commits across independent declaration and grant axes.
use super::program::{self, QmsHome, DOCUMENTS, SITE};
use super::*;
use std::cell::Cell;
use std::num::NonZeroU64;
use std::time::{Duration, Instant};
use worth_query_decl::facade::{
    application_program::ApplicationProgramAuthoring,
    application_schema::{
        fragment::{declare, Registration},
        *,
    },
};
use worth_query_host::facade::{
    application_contribution::with_bootstrap_advancement,
    application_installation::{WorthQueryApplicationLimits, WorthQueryApplicationProgramRoster},
    primary_graph::WorthQueryApplicationRelationSeed,
    storage::StoreCommitDurability,
    WorthQueryApplicationHomeLocation, WorthQueryApplicationHomeRequest,
    DEFAULT_HOST_EXECUTION_POLICY,
};

const DOCUMENT_COUNT: usize = 1_000;
const BASE_DOCUMENT_ACTIONS: usize = 5;
const BASE_ASSIGNMENTS: usize = 15;

thread_local! {
    static EXTRA_OPERATIONS: Cell<usize> = const { Cell::new(0) };
}

pub struct BenchmarkOperations;

impl Registration<QmsSchema> for BenchmarkOperations {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<QmsSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<QmsSchema>, ApplicationSchemaDeclarationDenial>
    {
        Ok(declare_operations(builder, EXTRA_OPERATIONS.get()))
    }
}

fn scaled_home(actions: usize, grants: usize, clock: &WorthQueryAdmissionClock) -> QmsHome {
    struct ResetWidth;
    impl Drop for ResetWidth {
        fn drop(&mut self) {
            EXTRA_OPERATIONS.set(0);
        }
    }
    let _width = ResetWidth;
    EXTRA_OPERATIONS.set(actions - BASE_DOCUMENT_ACTIONS);
    let declaration = declare(QmsSchema).expect("benchmark schema closes");
    assert_eq!(
        declaration
            .erased()
            .members()
            .iter()
            .filter(|member| matches!(member, ApplicationSchemaMember::Operation { .. }))
            .count(),
        actions,
    );
    let program = ApplicationProgramAuthoring::<QmsSchema, program::QmsProgram>::begin()
        .with_schema(&declaration)
        .validated_program()
        .expect("benchmark program validates");
    let limits = WorthQueryApplicationLimits::bounded_serial(clock.clone())
        .with_execution_policy(DEFAULT_HOST_EXECUTION_POLICY)
        .install()
        .expect("benchmark resource limits");
    let location = temp_home_path(&format!("warm-commit-{actions}-{grants}"));
    let request = WorthQueryApplicationHomeRequest::new(
        WorthQueryApplicationHomeLocation::Directory(location),
        program,
        WorthQueryApplicationProgramRoster::new(),
        declaration,
        (program::runtime(),),
        program::build(),
        limits,
        move |_, graph, installed| {
            program::seed(graph, installed, DOCUMENT_COUNT - DOCUMENTS.len())?;
            for index in 0..grants - BASE_ASSIGNMENTS {
                let assignment = format!("benchmark-grant-{index:04}");
                let document = format!("key-{index:04}");
                program::seed_assignment(graph, &assignment, "carol", "approver")?;
                graph.bind_relation(WorthQueryApplicationRelationSeed::new(
                    Covers::reference(),
                    format!("covers-{assignment}"),
                    program::key(&assignment),
                    program::key(&document),
                ))?;
            }
            Ok(())
        },
    )
    .with_branch_authorization(program::branches_of(SITE))
    .with_global_initial_state(super::global_registry::seed_global)
    .with_commit_durability(StoreCommitDurability::CheckpointSync {
        interval: NonZeroU64::new(1_000).unwrap(),
    });
    with_bootstrap_advancement(DEFAULT_HOST_EXECUTION_POLICY, |phase| {
        request.open_in_advancement(&phase)
    })
    .expect("bootstrap advancement")
    .unwrap_or_else(|denial| panic!("scaled Directory Home: {denial}"))
}

/// Declare independent, principal-only operations through the real schema
/// builder. The measured operation and its policy are identical at every width.
fn declare_operations(
    mut builder: ApplicationSchemaDeclarationBuilder<QmsSchema>,
    extra: usize,
) -> ApplicationSchemaDeclarationBuilder<QmsSchema> {
    macro_rules! ops {
        ($tens:literal; $($ones:literal),+) => {$(
            {
                struct ExtraOperation;
                impl ApplicationOperationMarkerIdentity<QmsSchema> for ExtraOperation {
                    type InputBinding = ApproveDocumentInput;
                    const IDENTIFIER: &'static str = concat!("AdditionalOperation", $tens, $ones);
                }
                impl ApplicationOperationAuthorization<QmsSchema> for ExtraOperation {
                    type Mode = PrincipalOnly;
                }
                if $tens * 10 + $ones < extra {
                    let operation = ApplicationOperationRef::<QmsSchema, ExtraOperation, _>::from_declaration();
                    builder = builder
                        .operation(operation.definition().no_external_effect().no_aftermath().finish())
                        .operation_requires_principal(operation)
                        .operation_projection_work_budget(operation, 4)
                        .operation_read_field(operation, DocumentRow::COL.document_id)
                        .operation_write(operation, DocumentRow::COL.approved);
                }
            }
        )+};
    }
    macro_rules! decades {
        ($($tens:literal),+) => {$(ops!($tens; 0, 1, 2, 3, 4, 5, 6, 7, 8, 9);)+};
    }
    decades!(0, 1, 2, 3, 4, 5, 6, 7, 8, 9);
    builder
}

fn sample(actions: usize, grants: usize) -> (usize, usize) {
    let clock = WorthQueryAdmissionClock::system();
    let home = scaled_home(actions, grants, &clock);
    let alice = session(&home, &clock, "alice");
    let intent = |index| ApproveDocument {
        document: "D1".to_owned(),
        approved: index % 2 == 0,
    };
    let commit = |index| {
        alice.run(intent(index)).unwrap_or_else(|denial| {
            panic!("warm commit at {actions} actions/{grants} grants: {denial:?}")
        });
    };
    for index in 0..20 {
        commit(index);
    }
    let published = latency(20..70, commit);
    let head = home.committed_basis_version();
    let dry_run = latency(20..70, |index| {
        alice
            .dry_run(intent(index))
            .expect("the same candidate prepares");
    });
    assert_eq!(home.committed_basis_version(), head);
    let mut allocations: Vec<_> = (70..75)
        .map(|index| crate::cost::measure(|| commit(index)))
        .collect();
    allocations.sort_unstable();
    let allocations = allocations[2];
    assert!(allocations.0 > 0);
    println!(
        "{actions} operations, {grants} grants: publish p50 {:?}, p95 {:?}; dry run p50 {:?}, p95 {:?}; {} allocations, {} bytes",
        published.0, published.1, dry_run.0, dry_run.1, allocations.0, allocations.1,
    );
    allocations
}

fn latency(samples: std::ops::Range<usize>, operation: impl Fn(usize)) -> (Duration, Duration) {
    let mut elapsed: Vec<_> = samples
        .map(|index| {
            let start = Instant::now();
            operation(index);
            start.elapsed()
        })
        .collect();
    elapsed.sort_unstable();
    let count = elapsed.len();
    (
        elapsed[count.div_ceil(2) - 1],
        elapsed[(count * 95).div_ceil(100) - 1],
    )
}

#[test]
#[ignore = "opt-in release measurements on a Directory Home"]
fn warm_commit_scales_across_declared_operations_and_stored_grants() {
    assert!(!cfg!(debug_assertions), "run the cost court with --release");
    let baseline = sample(10, 50);
    for (actions, grants) in [(100, 50), (10, 500), (100, 500)] {
        let (calls, bytes) = sample(actions, grants);
        assert!(calls * 10 <= baseline.0 * 11, "allocation-count slope");
        assert!(bytes * 10 <= baseline.1 * 11, "allocation-byte slope");
    }
}
