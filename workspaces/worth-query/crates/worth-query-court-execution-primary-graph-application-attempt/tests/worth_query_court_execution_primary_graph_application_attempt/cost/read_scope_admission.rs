use std::hint::black_box;
use std::process::Command;
use std::time::Instant;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_execution_foundation::facade::domain_computation::application_contract_admission::{
    graph_reads_exactly_match_targets, installed_read_scope_position,
};
use worth_query_installation::facade::ApplicationOperationDecisionReadTarget as Target;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::{
    world_installation::installed_authorization_world, Account, AccountPolicy, ExecutionRecords,
    TouchAccountOperation,
};

#[test]
fn installed_field_admission_preserves_exact_grants_without_allocating() {
    const PROBE: &str = "WORTH_QUERY_FIELD_ADMISSION_ALLOCATION_PROBE";
    if std::env::var_os(PROBE).is_some() {
        check_installed_field_admission();
    } else {
        let name = concat!(
            module_path!(),
            "::installed_field_admission_preserves_exact_grants_without_allocating"
        )
        .split_once("::")
        .unwrap()
        .1;
        let output = worth_query_testkit_execution_primary_graph_application_attempt_2::process_deadline::output(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name, "--test-threads=1", "--nocapture"])
                .env(PROBE, "1"),
        )
        .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed; 0 failed"),
            "{stdout}{}",
            String::from_utf8_lossy(&output.stderr)
        );
        println!("{stdout}");
    }
}

fn check_installed_field_admission() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let operation = world
        .application
        .installed_schema()
        .installed_operation(TouchAccountOperation::reference())
        .unwrap();
    let contract = operation.contracts().graph_reads();
    let status = select_field::<_, _, _, String, _, _>(
        ExecutionRecords,
        Account,
        AccountPolicy,
        "AccountStatus",
    );
    let label = select_field::<_, _, _, String, _, _>(
        ExecutionRecords,
        Account,
        AccountPolicy,
        "AccountLabel",
    );
    let required = [
        Target::Entity {
            entity: status.entity().into(),
        },
        field_target(status.entity(), status.aspect(), status.field()),
        field_target(label.entity(), label.aspect(), label.field()),
    ];
    assert!(graph_reads_exactly_match_targets(contract, &required));
    assert!(!graph_reads_exactly_match_targets(contract, &required[..2]));

    let cases = [
        (required[1].clone(), Some((0, 1))),
        (required[2].clone(), Some((0, 1))),
        (
            field_target(status.entity(), status.aspect(), "AccountNote"),
            None,
        ),
        (field_target(status.entity(), status.aspect(), ""), None),
        (
            field_target(status.entity(), status.aspect(), "Account Status"),
            None,
        ),
        (
            field_target("Outside", status.aspect(), status.field()),
            None,
        ),
        (
            field_target(status.entity(), "Outside", status.field()),
            None,
        ),
    ];
    const REPEATS: usize = 10_000;
    let start = Instant::now();
    let region = stats_alloc::Region::new(&stats_alloc::INSTRUMENTED_SYSTEM);
    for _ in 0..REPEATS {
        for (target, expected) in &cases {
            assert_eq!(
                installed_read_scope_position(black_box(contract), black_box(target)),
                *expected
            );
        }
    }
    let allocations = region.change();
    let elapsed = start.elapsed();
    println!(
        "{} warm admission checks: {} allocations, {} reallocations in {elapsed:?}",
        REPEATS * cases.len(),
        allocations.allocations,
        allocations.reallocations
    );
    assert_eq!(allocations.allocations, 0);
    assert_eq!(allocations.reallocations, 0);
}

fn field_target(entity: &str, aspect: &str, field: &str) -> Target {
    Target::Field {
        entity: entity.into(),
        aspect: aspect.into(),
        field: field.into(),
    }
}
