//! A just-published successor's retained export answers from its live journal
//! entry: the full export's exact description, with no journal read. Recorded
//! damage, foreign runtimes and Memory subjects keep the full export's answer.
use super::*;

struct Published {
    medium: std::sync::Arc<TestDurableMedium>,
    runtime: worth_relational::facade::runtime::RelationalRuntime,
    basis: worth_relational::facade::branch::AdmittedRelationalBranchBasis,
}

fn published(execution: &ExecutionRequest<'_, '_>, key: &str) -> Published {
    let medium = TestDurableMedium::new();
    let runtime = durable_runtime(&medium);
    create_entity(execution, &runtime, "live-predecessor");
    let association = Association::from_bytes(b"live-published-component").unwrap();
    let performed = perform(execution, &runtime, &association, key);
    let basis = performed.next_basis().clone();
    let result = runtime.settle_performed_publication(performed).unwrap();
    release_test_commit_snapshot(&runtime, &result);
    Published {
        medium,
        runtime,
        basis,
    }
}

#[test]
fn live_published_component_equals_the_full_export_without_a_journal_read() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let Published {
        medium,
        runtime,
        basis,
    } = published(execution, "live-successor");
    let port = runtime.owner_component_services().basis_port();
    let artifact = medium.offered().pop().unwrap();
    for advanced in [false, true] {
        let reads = medium.canonical_journal_reads();
        let live = port
            .export_live_published_component(execution, &basis)
            .unwrap();
        assert_eq!(
            medium.canonical_journal_reads(),
            reads,
            "advanced={advanced}: the live entry needs no frame read or decode"
        );
        let full = port
            .export_recorded_retained_component(execution, &basis)
            .unwrap();
        assert!(
            medium.canonical_journal_reads() > reads,
            "the full export reads and re-authenticates the stored frame"
        );
        assert_eq!(live, full, "advanced={advanced}");
        let Target::Canonical(subject) = live.target() else {
            panic!("a published successor is canonical")
        };
        assert_eq!(subject.position(), artifact.position());
        assert_eq!(
            subject.artifact_digest(),
            artifact.payload_digest().as_bytes()
        );
        // A later publication leaves the retained subject's entry exact.
        create_entity(execution, &runtime, "later-unrelated-advance");
    }
}

#[test]
fn live_published_component_refuses_recorded_damage_and_foreign_runtimes() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let Published {
        medium,
        runtime,
        basis,
    } = published(execution, "damaged-successor");
    let foreign_medium = TestDurableMedium::new();
    let foreign = durable_runtime(&foreign_medium);
    assert!(matches!(
        foreign
            .owner_component_services()
            .basis_port()
            .export_live_published_component(execution, &basis),
        Err(RelationalRecordedComponentRefusal::Basis(
            worth_relational::facade::branch::RelationalBranchBasisDenial::ForeignRuntime { .. }
        ))
    ));
    // A self-consistent frame of another commit at the same position fails
    // the readback's index agreement, which the cell records as damage.
    let substitute = published(execution, "substituted-successor");
    let artifact = substitute.medium.offered().pop().unwrap();
    assert_eq!(
        artifact.position(),
        medium.offered().pop().unwrap().position()
    );
    medium.replace_artifact(artifact);
    let port = runtime.owner_component_services().basis_port();
    let full = port.export_recorded_retained_component(execution, &basis);
    assert!(full.is_err(), "the readback proves the damage: {full:?}");
    let reads = medium.canonical_journal_reads();
    let live = port.export_live_published_component(execution, &basis);
    assert!(live.is_err(), "recorded damage declines the live entry");
    assert_eq!(format!("{live:?}"), format!("{full:?}"));
    assert_eq!(
        medium.canonical_journal_reads(),
        reads,
        "the recorded damage refuses before any new read"
    );
}

#[test]
fn live_published_component_of_a_memory_runtime_is_the_full_export() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    create_entity(execution, &runtime, "memory-successor");
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    let port = runtime.owner_component_services().basis_port();
    let live = port
        .export_live_published_component(execution, &basis)
        .unwrap();
    assert!(matches!(live.target(), Target::Canonical(_)));
    assert_eq!(
        live,
        port.export_recorded_retained_component(execution, &basis)
            .unwrap()
    );
}
