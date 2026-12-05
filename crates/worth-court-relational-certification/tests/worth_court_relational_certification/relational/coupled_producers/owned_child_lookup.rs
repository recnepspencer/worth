//! Keyed reads of the actual authored prefix, before it can publish.
use super::*;
use worth_execution::ExecutionWorkCeiling;
use worth_relational::facade::{
    indexes::{
        DerivedIndexDefinition, DerivedIndexId, DerivedIndexKind, RelatedEntityEndpoint,
        RelatedEntityOrderingDirection, RelatedEntityOrderingField,
    },
    read::{RelationalOwnedChildAnswer, RelationalOwnedChildLookup, RelationalPinnedRead},
};
use worth_testkit_relational::aspect_storage::{
    aspect_field_locator, publications::string_aspect_value,
};

const OWNING: KindId = KindId(2);
const CHILD: KindId = KindId(1);

struct Court {
    world: World,
    index: DerivedIndexId,
}

impl Court {
    fn new(execution: &ExecutionRequest<'_, '_>) -> Self {
        let world = World::new(execution, true, false);
        let basis = world.basis();
        let index = world
            .runtime
            .index_authority()
            .register(DerivedIndexDefinition {
                index_id: DerivedIndexId(0),
                name: "owned-node-name".into(),
                kind: DerivedIndexKind::RelatedEntityOrdering {
                    relation_kind: OWNING,
                    parent_endpoint: RelatedEntityEndpoint::TargetParent,
                    child_kind: CHILD,
                    ordering: vec![RelatedEntityOrderingField::new(
                        aspect_field_locator(aspect_key("name"), field_key("name")),
                        RelatedEntityOrderingDirection::Ascending,
                    )],
                },
                branch_scoped: false,
                unique_entity_kind: Some(CHILD),
            })
            .unwrap()
            .index_id;
        let built = world.runtime.index_authority().build_for_basis(
            execution,
            worth_relational::facade::indexes::DerivedIndexBuildRequest {
                source_commit_id: basis.observation().commit_id().unwrap(),
                branch_id: basis.identity().branch_id().clone(),
                index_ids: vec![index],
            },
            &basis,
        );
        assert_eq!(built.generations.len(), 1);
        Self { world, index }
    }

    fn add(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        keys: impl IntoIterator<Item = String>,
    ) -> CommitResult {
        let mut batch = WorkerIntentBatch::new("seed-children");
        for key in keys {
            batch = batch.push(create_intent(&key)).push(link(
                &key,
                EntityReference::Created(target(&key)),
                self.world.source,
            ));
        }
        let mut tx = begin_main_transaction(&self.world.runtime);
        tx.push_batch(batch, execution.allocation_policy()).unwrap();
        tx.commit(execution, &self.world.runtime).unwrap()
    }

    fn read<Phase>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        pin: &RelationalPinnedRead<Phase>,
        owner: EntityId,
        key: &str,
    ) -> Result<RelationalOwnedChildAnswer, RelationalExecutionDenialCause> {
        pin.lookup_owned_child(
            execution,
            RelationalOwnedChildLookup {
                index: self.index,
                relation_kind: OWNING,
                child_kind: CHILD,
                locator: &aspect_field_locator(aspect_key("name"), field_key("name")),
                owner,
                key: &string_aspect_value(key),
            },
        )
    }

    fn committed(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    ) -> RelationalPinnedRead {
        self.world
            .runtime
            .read_truth()
            .pin_read_capability(snapshot, &[self.index], execution)
            .unwrap()
    }
}

fn link(key: &str, child: EntityReference, owner: EntityId) -> MutationIntent {
    MutationIntent::Create(CreateIntent::Relation(RelationSpec {
        partition_id: PartitionId::main(),
        kind_id: OWNING,
        client_key: ClientKey::raw(format!("owned-{key}")),
        source: child,
        target: EntityReference::Existing(owner),
        fields: string_aspect_field_patch([(aspect_key("label"), field_key("label"), key)]),
    }))
}

struct Inspect<F>(F);

impl<F> RelationalAuthoredCoupledProducerAssembly for Inspect<F>
where
    F: Fn(&ExecutionRequest<'_, '_>, &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>),
{
    fn assemble(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<ControlFlow<()>, RelationalCoupledAssemblyFailure> {
        (self.0)(execution, &candidate.pin_source(execution)?);
        Ok(ControlFlow::Continue(()))
    }
}

#[test]
fn applied_owned_key_lookups_scale_with_index_depth() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let court = Court::new(execution);
    let owner = court.world.source;
    let mut filled = 0;
    let mut measurements = Vec::new();
    for size in [50usize, 200, 800, 5_000] {
        while filled < size {
            let next = (filled + 200).min(size);
            let seeded = court.add(
                execution,
                (filled..next).map(|index| format!("key-{index:04}")),
            );
            release_test_commit_snapshot(&court.world.runtime, &seeded);
            filled = next;
        }
        let sample = RefCell::new(None);
        let proposal = court.world.prepare(execution, &Inspect(|execution: &ExecutionRequest<'_, '_>, pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>| {
            let measure = |key| {
                let (answer, report) = execution.run(ExecutionWorkCeiling::new(None), |_| {
                    court.read(execution, pin, owner, key).unwrap()
                }).unwrap();
                (answer, report.charged_work())
            };
            let (present, present_work) = measure("key-0007");
            let (absent, absent_work) = measure("key-0007-missing");
            assert!(present.child().is_some());
            assert!(absent.child().is_none());
            sample.replace(Some([(present.examined(), present_work), (absent.examined(), absent_work)]));
        })).unwrap();
        drop(proposal);
        let row = sample
            .into_inner()
            .expect("the coupled decision read the applied prefix");
        eprintln!("{size} children: present {:?}, absent {:?}", row[0], row[1]);
        measurements.push((size, row));
    }
    for (size, row) in &measurements {
        for (probes, _) in row {
            assert!(*probes <= size.ilog2() as usize + 3, "{measurements:?}");
        }
    }
    for pair in measurements.windows(2) {
        for (small, large) in pair[0].1.into_iter().zip(pair[1].1) {
            assert!(large.1 <= small.1 + 10, "{measurements:?}");
        }
    }
}

#[test]
fn applied_creation_takes_an_absent_key() {
    transition(|court, _, _| {
        let key = "created";
        let owner = court.world.source;
        (
            create(key).push(link(key, EntityReference::Created(target(key)), owner)),
            vec![
                (owner, "held", Expected::Original),
                (owner, key, Expected::New),
            ],
        )
    });
}

#[test]
fn applied_deletion_vacates_the_owned_key() {
    transition(|court, child, edge| {
        let batch = WorkerIntentBatch::new("delete-child")
            .push(MutationIntent::Relation(RelationMutationIntent::Delete(
                DeleteRelationIntent { relation_id: edge },
            )))
            .push(MutationIntent::Entity(EntityMutationIntent::Delete(
                DeleteEntityIntent { entity_id: child },
            )));
        (batch, vec![(court.world.source, "held", Expected::Absent)])
    });
}

#[test]
fn applied_rename_vacates_the_old_key_and_claims_the_new_key() {
    transition(|court, child, _| {
        (
            update(child, "renamed"),
            vec![
                (court.world.source, "held", Expected::Absent),
                (court.world.source, "renamed", Expected::Original),
            ],
        )
    });
}

#[test]
fn applied_move_vacates_the_old_owner_and_claims_the_new_owner() {
    transition(|court, child, edge| {
        let batch = WorkerIntentBatch::new("move-child").push(MutationIntent::Relation(
            RelationMutationIntent::UpdateEndpoints(UpdateRelationEndpointsIntent {
                relation_id: edge,
                kind_id: OWNING,
                source: EntityReference::Existing(child),
                target: EntityReference::Existing(court.world.carrier),
            }),
        ));
        (
            batch,
            vec![
                (court.world.source, "held", Expected::Absent),
                (court.world.carrier, "held", Expected::Original),
            ],
        )
    });
}

enum Expected {
    Absent,
    Original,
    New,
}

fn transition(
    draft: impl FnOnce(
        &Court,
        EntityId,
        RelationId,
    ) -> (WorkerIntentBatch, Vec<(EntityId, &'static str, Expected)>),
) {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let court = Court::new(execution);
    let seeded = court.add(execution, ["held".into(), "sibling".into()]);
    let original = seeded.created_entity(&target("held")).unwrap();
    let edge = seeded
        .changed_records
        .iter()
        .find_map(|record| match record {
            RecordRef::Relation(relation) => {
                let projection = court.committed(execution, &seeded.snapshot).project_read();
                projection
                    .read_exact_relation_metadata(execution, *relation)
                    .unwrap()
                    .filter(|metadata| metadata.source == original)
                    .map(|_| *relation)
            }
            RecordRef::Entity(_) => None,
        })
        .unwrap();
    release_test_commit_snapshot(&court.world.runtime, &seeded);
    let (batch, points) = draft(&court, original, edge);
    let applied = RefCell::new(Vec::new());
    let proposal = court.world.prepare_with_prefix(execution, batch, &Inspect(|execution: &ExecutionRequest<'_, '_>, pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>| {
        applied.replace(points.iter().map(|(owner, key, _)| {
            court.read(execution, pin, *owner, key).unwrap().child()
        }).collect());
    })).unwrap();
    let committed = court.world.publish(execution, proposal);
    let pin = court.committed(execution, &committed.snapshot);
    let actual = applied.into_inner();
    assert_eq!(actual.len(), points.len());
    for ((owner, key, expected), actual) in points.into_iter().zip(actual) {
        let expected = match expected {
            Expected::Absent => None,
            Expected::Original => Some(original),
            Expected::New => Some(committed.created_entity(&target(key)).unwrap()),
        };
        assert_eq!(actual, expected);
        assert_eq!(
            court.read(execution, &pin, owner, key).unwrap().child(),
            expected
        );
    }
    release_test_commit_snapshot(&court.world.runtime, &committed);
}

#[test]
fn an_applied_duplicate_cannot_supply_a_key_fact_or_publish() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let court = Court::new(execution);
    let owner = court.world.source;
    let seeded = court.add(execution, ["held".into(), "other".into()]);
    let other = seeded.created_entity(&target("other")).unwrap();
    let before = court.world.basis();
    let looked = std::cell::Cell::new(false);
    let proposal = court.world.prepare_with_prefix(
        execution,
        update(other, "held"),
        &Inspect(
            |execution: &ExecutionRequest<'_, '_>,
             pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>| {
                assert_eq!(
                    court.read(execution, pin, owner, "held"),
                    Err(RelationalExecutionDenialCause::EquivalenceContractUnavailable)
                );
                looked.set(true);
            },
        ),
    );
    assert!(looked.get(), "the duplicate reached the applied lookup");
    let Err(TransactionCommitError::Conflict {
        error: conflict, ..
    }) = proposal
    else {
        panic!("expected owned-key conflict at candidate admission");
    };
    assert!(
        matches!(conflict.class, ConflictClass::OwnedKeyCollision { owner: held, key, .. }
        if held == owner && key == string_aspect_value("held"))
    );
    assert_eq!(court.world.basis(), before);
    let pin = court.committed(execution, &seeded.snapshot);
    assert_eq!(
        court.read(execution, &pin, owner, "held").unwrap().child(),
        seeded.created_entity(&target("held"))
    );
    assert_eq!(
        court.read(execution, &pin, owner, "other").unwrap().child(),
        Some(other)
    );
    release_test_commit_snapshot(&court.world.runtime, &seeded);
}
