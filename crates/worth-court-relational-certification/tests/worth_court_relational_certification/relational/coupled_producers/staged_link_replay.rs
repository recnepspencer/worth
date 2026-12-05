//! An ordered edit and flat journal replay must publish the same root.
use super::*;
use worth_relational::facade::storage::RecordLifecycleState;

struct LinkStage {
    owner: EntityId,
    partition: PartitionId,
    from: EntityId,
    to: EntityId,
}

impl RelationalAuthoredCoupledProducerAssembly for LinkStage {
    fn assemble(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<ControlFlow<()>, RelationalCoupledAssemblyFailure> {
        candidate.append_authored_stage(
            execution,
            self.owner,
            &RelationalContentAttachments::default(),
            vec![WorkerIntentBatch::new("later-link").push(link(
                self.partition,
                "replacement",
                self.from,
                self.to,
            ))],
        )?;
        Ok(ControlFlow::Continue(()))
    }
}

fn link(partition: PartitionId, key: &str, from: EntityId, to: EntityId) -> MutationIntent {
    MutationIntent::Create(CreateIntent::Relation(RelationSpec {
        partition_id: partition,
        kind_id: KindId(2),
        client_key: ClientKey::raw(key),
        source: EntityReference::Existing(from),
        target: EntityReference::Existing(to),
        fields: AspectFieldPatch::default(),
    }))
}

fn commit_batch(
    world: &World,
    execution: &ExecutionRequest<'_, '_>,
    batch: WorkerIntentBatch,
) -> CommitResult {
    let mut txn = begin_main_transaction(&world.runtime);
    txn.push_batch(batch, execution.allocation_policy())
        .unwrap();
    let committed = txn.commit(execution, &world.runtime).unwrap();
    release_test_commit_snapshot(&world.runtime, &committed);
    committed
}

#[test]
fn journal_replay_preserves_links_created_in_ordered_edit_stages() {
    assert_replayed_links(PartitionId::main());
}

#[test]
fn journal_replay_preserves_ordered_links_in_a_new_partition() {
    assert_replayed_links(PartitionId(19));
}

fn assert_replayed_links(partition: PartitionId) {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let world = World::new(execution, true, true);
    let mut endpoints = [world.source, world.carrier];
    endpoints.sort();
    let [first, last] = endpoints;
    let original = commit_batch(
        &world,
        execution,
        WorkerIntentBatch::new("initial-link").push(link(
            PartitionId::main(),
            "initial",
            first,
            last,
        )),
    );
    let [RecordRef::Relation(retired)] = original.changed_records.as_slice() else {
        panic!("the seed writes one link");
    };

    let owners = world
        .runtime
        .readmit_edit_coupled_stage_owners(
            execution,
            &world.installed,
            &world.basis(),
            world.source,
            &[world.carrier],
        )
        .unwrap();
    // The prefix allocates the high endpoint's link first. Canonical replay
    // sorts the two creations by source endpoint, reversing that order.
    let prefix = WorkerIntentBatch::new("replace-links")
        .push(MutationIntent::Relation(RelationMutationIntent::Delete(
            DeleteRelationIntent {
                relation_id: *retired,
            },
        )))
        .push(link(partition, "reverse", last, first));
    let proposal = world
        .prepare_owners_with_prefix(
            execution,
            owners,
            prefix,
            &LinkStage {
                owner: world.carrier,
                partition,
                from: first,
                to: last,
            },
        )
        .unwrap();
    let edit = world.publish(execution, proposal);
    release_test_commit_snapshot(&world.runtime, &edit);
    let successor = commit_batch(&world, execution, create("after-replacing-links"));

    let recovered = world
        .replay(execution)
        .expect("the successor authenticates the edited root");
    let mut reader = begin_main_transaction(&recovered);
    let retired = reader.read_relation(execution, *retired).unwrap();
    assert_eq!(
        retired.effective().unwrap().retired_at_version,
        Some(edit.commit.version_id)
    );
    let mut links = Vec::new();
    for record in &edit.changed_records {
        if let RecordRef::Relation(id) = record {
            let read = reader.read_relation(execution, *id).unwrap();
            let value = read.effective().unwrap();
            if value.lifecycle == RecordLifecycleState::Live {
                links.push((value.source.clone(), value.target.clone()));
            }
        }
    }
    links.sort();
    assert_eq!(
        links,
        [
            (
                EntityReference::Existing(first),
                EntityReference::Existing(last)
            ),
            (
                EntityReference::Existing(last),
                EntityReference::Existing(first)
            ),
        ]
    );
    let head = recovered
        .observe_branch(&recovered.main_branch_identity())
        .unwrap()
        .1;
    assert_eq!(
        head.observation().commit_id(),
        Some(successor.commit.commit_id)
    );
}
