//! A descendant that writes through hidden lineage history publishes only its own bindings.
use worth_execution::ExecutionRequest;
use worth_relational::facade::durability::{
    RecoveryVerificationMode, RelationalCheckpointMember, RelationalDurableColdSource,
    RelationalDurableMemberLocator, RelationalNativeCheckpoint,
};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::LineageId;
use worth_relational::facade::lineage::{LineageRecordTarget, PersistentNameOfRecord};
use worth_testkit_relational::durable_medium::TestDurableMedium;

use super::bounded_naming_fixture::{
    create_named_entities, delete_entity, durable_named_runtime, observe_branch,
};
use super::checkpoint_wire_fixture::{field, rows, CHECKPOINT_MAGIC};
use super::naming_ack_isolation_and_rebind::{capture_only, try_ack};
use super::naming_branch_root_and_dissolve::fork_retained_at;

#[test]
fn rewritten_historical_fork_seals_no_hidden_reverse_bindings() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    for cold_fork in [false, true] {
        let medium = TestDurableMedium::new();
        let runtime = durable_named_runtime(&medium, u64::MAX / 4);
        let main = runtime.main_branch_identity().branch_id().clone();
        let child = BranchId("retirement-fork".into());
        let key = ["restored-name".into()];
        let (_, original, names) = create_named_entities(request, &runtime, &main, &key);
        let original = original[0];
        let basis = observe_branch(&runtime, &main);
        delete_entity(request, &runtime, &main, original);
        let (_, restored, restored_names) = create_named_entities(request, &runtime, &main, &key);
        assert_eq!(restored_names, names);
        let restored_lineage = runtime
            .with_persistent_names_at_observation(
                request,
                &observe_branch(&runtime, &main).observation(),
                |view| match view.name_of_record(LineageRecordTarget::Entity(restored[0])) {
                    PersistentNameOfRecord::Live { lineage, .. } => lineage,
                    answer => panic!("main must have a restored binding, got {answer:?}"),
                },
            )
            .unwrap();
        let mut prior = Vec::new();
        if cold_fork {
            let checkpoint = capture_only(request, &runtime, &medium, &[]);
            medium.file_checkpoint(checkpoint.clone());
            try_ack(request, &checkpoint).unwrap();
            prior.extend(
                checkpoint
                    .members()
                    .iter()
                    .map(RelationalCheckpointMember::locator),
            );
        }
        fork_retained_at(request, &runtime, &basis, &child).unwrap();
        delete_entity(request, &runtime, &child, original);

        let checkpoint = capture_only(request, &runtime, &medium, &prior);
        medium.file_checkpoint(checkpoint.clone());
        try_ack(request, &checkpoint).unwrap();
        drop(runtime);

        let mut reopened = durable_named_runtime(&medium, u64::MAX / 4);
        let plan = reopened
            .durability()
            .recovery_plan_from_source(
                request,
                medium.recovery_source(),
                RecoveryVerificationMode::NormalRecoveryVerification,
            )
            .unwrap();
        reopened
            .durability_recovery()
            .recover(request, plan)
            .unwrap();
        let child_basis = observe_branch(&reopened, &child);
        reopened
            .with_persistent_names_at_observation(request, &child_basis.observation(), |view| {
                assert!(matches!(
                    view.name_of_record(LineageRecordTarget::Entity(original)),
                    PersistentNameOfRecord::Ended { lineage, .. } if lineage != restored_lineage
                ));
            })
            .unwrap();

        // The reverse rows can leak even when ordinary lookup of the visible
        // holder succeeds. Inspect both independent keys in the reopened image.
        for table in [7, 8] {
            assert!(has_binding(
                &checkpoint,
                &medium,
                &main,
                table,
                restored_lineage
            ));
            assert!(!has_binding(
                &checkpoint,
                &medium,
                &child,
                table,
                restored_lineage
            ));
        }
    }
}

fn has_binding(
    checkpoint: &RelationalNativeCheckpoint,
    medium: &TestDurableMedium,
    branch: &BranchId,
    table: u8,
    lineage: LineageId,
) -> bool {
    let branches = rows(field(
        field(
            field(
                checkpoint.bytes().strip_prefix(CHECKPOINT_MAGIC).unwrap(),
                "manifest",
            ),
            "naming",
        ),
        "branches",
    ));
    let mut branch = Some(branch.clone());
    let key = [&[table], lineage.0.to_be_bytes().as_slice()].concat();
    while let Some(current) = branch {
        let root = branches
            .iter()
            .find(|root| {
                rmp_serde::from_slice::<BranchId>(field(root, "branch")).unwrap() == current
            })
            .expect("checkpoint contains the branch or its delta base");
        for page in rows(field(root, "pages")) {
            let first: Vec<u8> = rmp_serde::from_slice(field(page, "first")).unwrap();
            let last: Vec<u8> = rmp_serde::from_slice(field(page, "last")).unwrap();
            if key < first || key > last {
                continue;
            }
            let member: RelationalDurableMemberLocator =
                rmp_serde::from_slice(field(page, "member")).unwrap();
            let bytes = medium.read_member(member, member.length).unwrap();
            let (entries,): (Vec<(Vec<u8>, Vec<u8>)>,) =
                rmp_serde::from_slice(&bytes[18..]).unwrap();
            if let Some((_, value)) = entries.iter().find(|(stored_key, _)| stored_key == &key) {
                return value[0] != 2;
            }
        }
        branch = rmp_serde::from_slice(field(root, "delta_base")).unwrap();
    }
    false
}
