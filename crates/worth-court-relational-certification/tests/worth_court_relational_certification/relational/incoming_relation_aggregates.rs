mod audit;

use super::durable_publication::branch_history_publications::fork;
use super::proposal_records::{create_entity_with_fields, create_relation};
use std::sync::Arc;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_foundational::facade::{
    aspects, AbsenceLaw, AspectBinding, AspectEquivalenceBasis, AspectEvolutionPolicy,
    AspectFieldLocator, AspectIdentity, AspectMaskContract, AspectValue, ScalarAspectType,
};
use worth_relational::facade::{
    config::{CascadeDeletePolicy, RelationalRuntimeProfile},
    durability::{
        RecoveryVerificationMode, RelationalCheckpointArtifactPolicy, RelationalCheckpointMember,
    },
    history::{BranchId, CommitId},
    identity::{EntityId, KindId, RelationId},
    indexes::*,
    mvcc::RelationalTransactionIntent,
    runtime::{RelationalRuntime, RelationalRuntimeApi},
    schema::DeclaredAspectContractBinding,
    transactions::*,
};
use worth_testkit_relational::{
    aspect_storage::{
        aspect_field_locator, aspect_key, field_key, publications::release_test_commit_snapshot,
        AspectSchemaFixture,
    },
    durable_medium::TestDurableMedium,
    durable_publication::{capture, field_patch},
    ordinary_records,
    shared_relational_certification_test_execution_policy::serial_request,
};

const ENTITY: KindId = KindId(1);
const RELATION: KindId = KindId(2);

fn locator() -> AspectFieldLocator {
    aspect_field_locator(aspect_key("amount"), field_key("amount"))
}

fn runtime(medium: Option<&Arc<TestDurableMedium>>) -> RelationalRuntime {
    runtime_with_policy(medium, CascadeDeletePolicy::CascadeDeleteRelations)
}

fn runtime_with_policy(
    medium: Option<&Arc<TestDurableMedium>>,
    cascade: CascadeDeletePolicy,
) -> RelationalRuntime {
    let mut fixture = AspectSchemaFixture::with_default_declared_aspects(cascade);
    fixture.entity_aspects.push(DeclaredAspectContractBinding {
        binding: AspectBinding::EntityField {
            field: field_key("amount"),
        },
        contract: aspects()
            .contract()
            .for_key(aspect_key("amount"))
            .identified_by(AspectIdentity(921))
            .at_revision(aspects().vocabulary().revision(1))
            .scalar_with(
                ScalarAspectType::Int64,
                AspectMaskContract::scalar(),
                AbsenceLaw::Optional,
                AspectEquivalenceBasis::ExactCanonicalValue,
                AspectEvolutionPolicy::ExplicitBreakRequired,
            ),
    });
    let builder = RelationalRuntimeApi::builder()
        .profile(RelationalRuntimeProfile::CertificationCore)
        .schema_registry(fixture.build_registry());
    match medium {
        Some(medium) => builder.build_durable(medium.attachment()).unwrap(),
        None => builder.build().unwrap(),
    }
}

fn install(runtime: &RelationalRuntime, op: IncomingRelationAggregateOp) -> DerivedIndexId {
    runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: format!("incoming-{op:?}"),
            branch_scoped: true,
            unique_entity_kind: None,
            kind: DerivedIndexKind::IncomingRelationFieldAggregate {
                relation_kind: RELATION,
                target_kind: ENTITY,
                source_field: locator(),
                op,
            },
        })
        .unwrap()
        .index_id
}

fn source(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    name: &str,
    amount: i64,
) -> EntityId {
    let name_patch = field_patch("name", "name", name);
    let fields = name_patch
        .iter()
        .map(|(locator, value)| (locator.clone(), value.clone()))
        .chain([(locator(), AspectValue::Int64(amount))])
        .collect();
    create_entity_with_fields(execution, runtime, name, AspectFieldPatch::new(fields))
}

fn main_branch() -> BranchId {
    BranchId("main".into())
}

fn commit(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    branch: &BranchId,
    mutation: MutationIntent,
) -> CommitId {
    let (_, basis) = runtime
        .observe_branch(&runtime.branch_identity(branch).unwrap())
        .unwrap();
    let mut transaction = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .unwrap();
    transaction
        .push_batch(
            WorkerIntentBatch::new("aggregate-edit").push(mutation),
            execution.allocation_policy(),
        )
        .unwrap();
    let committed = transaction.commit(execution, runtime).unwrap();
    release_test_commit_snapshot(runtime, &committed);
    committed.commit.commit_id
}

fn set_amount(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    branch: &BranchId,
    entity_id: EntityId,
    amount: Option<i64>,
) {
    let fields = match amount {
        Some(amount) => {
            AspectFieldPatch::from_locator(locator(), AspectValue::Int64(amount)).into()
        }
        None => FieldAuthoringPatch {
            aspect_clears: vec![aspect_key("amount")],
            mode: AspectMutationMode::UpsertOptionalOrNoopClear,
            ..Default::default()
        },
    };
    commit(
        execution,
        runtime,
        branch,
        MutationIntent::Entity(EntityMutationIntent::UpdateFields(
            UpdateEntityFieldsIntent { entity_id, fields },
        )),
    );
}

fn relink(relation_id: RelationId, source: EntityId, target: EntityId) -> MutationIntent {
    MutationIntent::Relation(RelationMutationIntent::UpdateEndpoints(
        UpdateRelationEndpointsIntent {
            relation_id,
            kind_id: RELATION,
            source: EntityReference::Existing(source),
            target: EntityReference::Existing(target),
        },
    ))
}

fn observe(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    branch: &BranchId,
    index: DerivedIndexId,
    target: EntityId,
) -> Result<(i64, u64), IncomingRelationAggregateDenial> {
    let (_, basis) = runtime
        .observe_branch(&runtime.branch_identity(branch).unwrap())
        .unwrap();
    let snapshot = runtime
        .snapshots()
        .snapshot_for_observation(&basis.observation())
        .unwrap();
    let observed = runtime
        .index_access()
        .incoming_relation_aggregate(execution, &snapshot, index, target)
        .map(|observed| (observed.value, observed.source_count));
    runtime.snapshots().release_snapshot(&snapshot).unwrap();
    observed
}

#[test]
fn signed_and_count_indexes_reflect_link_field_and_source_changes() {
    use IncomingRelationAggregateDenial as Denial;
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = runtime(None);
    let sum = install(&runtime, IncomingRelationAggregateOp::SumI64);
    let count = install(&runtime, IncomingRelationAggregateOp::Count);
    let branch = main_branch();
    let first = source(execution, &runtime, "first", 7);
    let second = source(execution, &runtime, "second", 2);
    let a = ordinary_records::create_entity(execution, &runtime, "a");
    let b = ordinary_records::create_entity(execution, &runtime, "b");
    let link = create_relation(execution, &runtime, first, a, "first-link");
    create_relation(execution, &runtime, second, a, "second-link");

    let read = |index, target| observe(execution, &runtime, &branch, index, target);
    assert_eq!(read(sum, a), Ok((9, 2)));
    assert_eq!(read(count, a), Ok((2, 2)));
    set_amount(execution, &runtime, &branch, second, Some(i64::MAX));
    assert_eq!(read(sum, a), Err(Denial::ArithmeticOverflow));
    set_amount(execution, &runtime, &branch, second, None);
    assert_eq!(read(sum, a), Err(Denial::InvalidScalar));
    assert_eq!(read(count, a), Ok((2, 2)));
    set_amount(execution, &runtime, &branch, second, Some(-3));
    assert_eq!(read(sum, a), Ok((4, 2)));

    let competing = create_relation(execution, &runtime, first, b, "competing-link");
    assert_eq!(read(sum, a), Err(Denial::AmbiguousSourceRelation));
    assert_eq!(read(count, a), Err(Denial::AmbiguousSourceRelation));
    assert_eq!(read(sum, b), Err(Denial::AmbiguousSourceRelation));
    commit(
        execution,
        &runtime,
        &branch,
        MutationIntent::Relation(RelationMutationIntent::Delete(DeleteRelationIntent {
            relation_id: competing,
        })),
    );
    commit(execution, &runtime, &branch, relink(link, first, b));
    assert_eq!(read(sum, a), Ok((-3, 1)));
    assert_eq!(read(sum, b), Ok((7, 1)));
    let deleted = ordinary_records::delete_entity(execution, &runtime, first);
    release_test_commit_snapshot(&runtime, &deleted);
    assert_eq!(read(sum, b), Ok((0, 0)));
    assert_eq!(read(count, b), Ok((0, 0)));
}

#[test]
fn fork_and_durable_tail_preserve_exact_branch_aggregate_state() {
    use IncomingRelationAggregateDenial as Denial;
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let producer = runtime(Some(&medium));
    let sum = install(&producer, IncomingRelationAggregateOp::SumI64);
    let count = install(&producer, IncomingRelationAggregateOp::Count);
    let first = source(execution, &producer, "first", i64::MAX);
    let second = source(execution, &producer, "second", 1);
    let target = ordinary_records::create_entity(execution, &producer, "target");
    create_relation(execution, &producer, first, target, "first-link");
    create_relation(execution, &producer, second, target, "second-link");
    let branch = BranchId("aggregate-fork".into());
    fork(execution, &producer, &branch.0);
    assert_eq!(
        observe(execution, &producer, &branch, sum, target),
        Err(Denial::ArithmeticOverflow)
    );
    let first_checkpoint = capture(execution, &producer);
    let prior_members: Vec<_> = first_checkpoint
        .members()
        .iter()
        .map(|member| match member {
            RelationalCheckpointMember::New { locator, .. }
            | RelationalCheckpointMember::Carried { locator } => *locator,
            RelationalCheckpointMember::Placed { .. } => {
                unreachable!("these captures retain their isolated members")
            }
        })
        .collect();
    medium.file_checkpoint(first_checkpoint);
    set_amount(execution, &producer, &branch, second, Some(-1));

    let recover = || {
        let mut recovered = runtime(Some(&medium));
        let plan = recovered
            .durability()
            .recovery_plan_from_source(
                execution,
                medium.recovery_source(),
                RecoveryVerificationMode::NormalRecoveryVerification,
            )
            .unwrap();
        recovered
            .durability_recovery()
            .recover(execution, plan)
            .unwrap();
        recovered
    };
    let recovered = recover();
    // Capture before any read can materialize the carried generations.
    let second_checkpoint = recovered
        .durability_authority()
        .native_checkpoint_with_policy(
            execution,
            execution.allocation_policy(),
            RelationalCheckpointArtifactPolicy::ExternalMembers {
                current_members: &prior_members,
                source: Some(medium.clone()),
            },
        )
        .expect("recapture recovered aggregate generations");
    medium.file_checkpoint(second_checkpoint);
    for runtime in [recovered, recover()] {
        assert_eq!(
            observe(execution, &runtime, &main_branch(), sum, target),
            Err(Denial::ArithmeticOverflow)
        );
        assert_eq!(
            observe(execution, &runtime, &branch, sum, target),
            Ok((i64::MAX - 1, 2))
        );
        assert_eq!(
            observe(execution, &runtime, &branch, count, target),
            Ok((2, 2))
        );
    }
}

#[test]
fn cancelled_and_unfunded_aggregate_reads_refuse_without_losing_generation() {
    use IncomingRelationAggregateDenial as Denial;
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = runtime(None);
    let index = install(&runtime, IncomingRelationAggregateOp::SumI64);
    let from = source(execution, &runtime, "source", 24);
    let to = ordinary_records::create_entity(execution, &runtime, "target");
    create_relation(execution, &runtime, from, to, "link");

    let cancel = CancellationSource::new();
    cancel.cancel();
    let cancelled = host.clone().with_cancellation(cancel.token());
    assert_eq!(
        observe(
            &ExecutionRequest::serial(&cancelled),
            &runtime,
            &main_branch(),
            index,
            to
        ),
        Err(Denial::Execution(RelationalExecutionDenialCause::Cancelled))
    );
    let memory = SerialMemoryBudget::new(Some(0));
    let zero_memory =
        SerialRequest::from_memory(memory.clone(), CancellationSource::new().token(), None);
    assert!(matches!(
        observe(
            &ExecutionRequest::serial(&zero_memory),
            &runtime,
            &main_branch(),
            index,
            to
        ),
        Err(Denial::Execution(
            RelationalExecutionDenialCause::PolicyMemoryExhausted { .. }
        ))
    ));
    assert_eq!(memory.charged_memory_bytes(), 0);
    let policy = worth_foundational::ExecutionRequestPolicy::new(
        worth_foundational::ExecutionPosture::Serial,
        worth_foundational::DeterminismContract::CanonicalBitwise,
        worth_foundational::ExecutionBudget::new(std::num::NonZeroUsize::MIN, None, Some(0)),
    );
    let zero_work = SerialRequest::from_policy(&policy, CancellationSource::new().token(), None);
    assert_eq!(
        observe(
            &ExecutionRequest::serial(&zero_work),
            &runtime,
            &main_branch(),
            index,
            to
        ),
        Err(Denial::Execution(
            RelationalExecutionDenialCause::WorkExhausted
        )),
    );
    assert_eq!(
        observe(execution, &runtime, &main_branch(), index, to),
        Ok((24, 1))
    );
}
