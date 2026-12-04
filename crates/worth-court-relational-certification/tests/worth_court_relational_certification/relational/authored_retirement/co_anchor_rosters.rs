//! A submitted roster covers live ownership at every declared anchor.
use super::*;
use worth_dst::{DstRunner, Seed, Spec};

#[test]
fn a_missing_member_at_either_anchor_refuses_the_whole_retirement() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let mut runtime = registration::runtime();
    let receipt = runtime
        .prepare_initial_schema_installation()
        .unwrap()
        .install(RelationalSchemaRegistry::new())
        .unwrap();
    let (_, installed) = receipt.issue_application_publication_owner();
    let targets = targets(&[
        "first-owner",
        "second-owner",
        "first-member",
        "second-member",
    ]);
    let mut batch = creates("owned entities", &targets);
    for (owner, member) in targets[..2].iter().zip(&targets[2..]) {
        batch = batch.push(MutationIntent::Create(CreateIntent::Relation(
            RelationSpec {
                partition_id: PartitionId::main(),
                kind_id: KindId(2),
                client_key: owner.client_key.clone(),
                source: EntityReference::Created(member.clone()),
                target: EntityReference::Created(owner.clone()),
                fields: AspectFieldPatch::default(),
            },
        )));
    }
    let mut transaction = begin_main_transaction(&runtime);
    transaction
        .push_batch(batch, execution.allocation_policy())
        .unwrap();
    let result = transaction.commit(execution, &runtime).unwrap();
    let ids = targets
        .iter()
        .map(|target| result.created_entity(target).unwrap())
        .collect::<Vec<_>>();
    release_test_commit_snapshot(&runtime, &result);
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    let kinds = [AuthoredOwnedMemberKind {
        member_kind: KindId(1),
        owner_relation: KindId(2),
    }];
    let roles = ids[2..]
        .iter()
        .enumerate()
        .map(|(ordinal, id)| RequiredOutputRoleTarget {
            role: format!("member-{ordinal}"),
            entity_name: "node".into(),
            kind: KindId(1),
            posture: RequiredOutputRolePosture::Retire,
            target: EntityReference::Existing(*id),
        })
        .collect::<Vec<_>>();
    for seed in 0..256 {
        DstRunner::run(&Spec::new(Seed::new(seed), 1_700_000_000, 1), |_, run| {
            let primary = run.rng().pick(&[0, 1]);
            let other = 1 - primary;
            let anchors = AuthoredRetirementAnchors::declared(ids[primary], vec![ids[other]]);
            let refusal = runtime.readmit_authored_owned_member_retirement(
                execution, &installed, &basis, &anchors,
                &roles[primary..=primary], &kinds,
            ).unwrap_err();
            let TransactionCommitError::Publication { error, .. } = refusal else {
                panic!("expected typed roster refusal, seed {seed}: {refusal:?}");
            };
            assert_eq!(error.authored_retirement_refusal(),
                Some(worth_relational::facade::publication::AuthoredRetirementRefusal::MissingOwnedMember));
            assert_eq!(error.context.affected_records, [RecordRef::Entity(ids[other + 2])]);
            Ok::<_, std::convert::Infallible>(())
        }).unwrap();
    }
}
