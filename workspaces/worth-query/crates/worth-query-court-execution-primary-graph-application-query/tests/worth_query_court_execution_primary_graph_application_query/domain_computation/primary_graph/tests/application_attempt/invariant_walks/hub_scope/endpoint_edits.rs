use super::*;
use worth_execution::ExecutionAllocationPolicy;
use worth_relational::facade::{
    mvcc::RelationalTransactionIntent,
    symbols::ClientKey,
    transactions::{
        CreateIntent, DeleteRelationIntent, EntityReference, MutationIntent,
        RelationMutationIntent, RelationSpec, UpdateRelationEndpointsIntent, WorkerIntentBatch,
    },
};

#[derive(Clone, Copy, Debug)]
enum Edit {
    Create,
    Delete,
    Retarget,
}

#[test]
fn typed_kind_adjacency_resolves_both_versions_after_endpoint_edits() {
    let _isolation = isolated_request_owner();
    for edit in [Edit::Create, Edit::Delete, Edit::Retarget] {
        let (seed, before, after): (&[(u64, u64)], _, _) = match edit {
            Edit::Create => (&[], [None; 2], [Some(0); 2]),
            Edit::Delete => (&[(0, 2), (2, 0)], [Some(0); 2], [None; 2]),
            Edit::Retarget => (&[(0, 2), (2, 0)], [Some(0); 2], [Some(1); 2]),
        };
        let units = [10, 50, 500].map(|degree| {
            let (world, target, evaluated) =
                hub_world(degree, Read::KindAdjacency, seed, [before, after]);
            let work = validate_endpoint_edit(&world, &target, edit);
            assert_eq!(evaluated.get(), Some(&None), "{edit:?}");
            work
        });
        eprintln!("Typed rule work after {edit:?} at 10, 50, and 500 Next links: {units:?}");
        assert_eq!(units, [units[0]; 3], "{edit:?}");
    }
}

fn validate_endpoint_edit(world: &World, target: &HubTarget, edit: Edit) -> u64 {
    let request = live_scope();
    world
        .application
        .with_application_advancement(&request, |phase| {
            let execution = phase
                .checked_execution_request_for(world.application.product_runtime())
                .unwrap();
            let (_, selected, _) = world
                .application
                .select_product_branch_for_test(
                    &execution,
                    world
                        .application
                        .product_runtime()
                        .default_branch_for_test(),
                )
                .unwrap()
                .into_parts_for_test();
            let snapshot = world.invariant.snapshot(&phase).unwrap();
            let mut endpoints = std::collections::BTreeMap::new();
            for node in snapshot.entities(&execution, Node::reference()).unwrap() {
                let key: u64 = snapshot
                    .field(
                        &execution,
                        &node,
                        select_field::<_, _, _, u64, _, _>(
                            WalkSchemaRecords,
                            Node,
                            NodeData,
                            "NodeKey",
                        ),
                    )
                    .unwrap()
                    .unwrap();
                endpoints.insert(key, *node.entity_id_for_test());
            }
            let hub = endpoints[&2];
            target.set(hub).unwrap();
            let graph = world.application.primary_graph_for_test().unwrap();
            let kind = *graph
                .layout_for_test()
                .relation("InnerLink")
                .unwrap()
                .kind_for_test();
            let mut batch = WorkerIntentBatch::new("edit inner links");
            match edit {
                Edit::Create => {
                    for (source, to) in [(hub, endpoints[&0]), (endpoints[&0], hub)] {
                        batch = batch.push(MutationIntent::Create(CreateIntent::Relation(
                            RelationSpec {
                                partition_id: hub.partition_id,
                                kind_id: kind,
                                client_key: ClientKey::raw(format!("inner-{source:?}")),
                                source: EntityReference::Existing(source),
                                target: EntityReference::Existing(to),
                                fields: Default::default(),
                            },
                        )));
                    }
                }
                Edit::Delete | Edit::Retarget => {
                    for edge in snapshot
                        .relations(&execution, InnerLink::reference())
                        .unwrap()
                    {
                        let relation_id = edge.relation_id();
                        let update = match edit {
                            Edit::Delete => {
                                RelationMutationIntent::Delete(DeleteRelationIntent { relation_id })
                            }
                            _ => {
                                let other = endpoints[&1];
                                let (source, target) = if *edge.from().entity_id_for_test() == hub {
                                    (hub, other)
                                } else {
                                    (other, hub)
                                };
                                RelationMutationIntent::UpdateEndpoints(
                                    UpdateRelationEndpointsIntent {
                                        relation_id,
                                        kind_id: kind,
                                        source: EntityReference::Existing(source),
                                        target: EntityReference::Existing(target),
                                    },
                                )
                            }
                        };
                        batch = batch.push(MutationIntent::Relation(update));
                    }
                }
            }
            // Carry the same authored Next append as the hub cost court so the
            // installed schema-compliance rules govern this Native candidate.
            let next = *graph
                .layout_for_test()
                .relation("Next")
                .unwrap()
                .kind_for_test();
            batch = batch.push(MutationIntent::Create(CreateIntent::Relation(
                RelationSpec {
                    partition_id: hub.partition_id,
                    kind_id: next,
                    client_key: ClientKey::raw("next-append"),
                    source: EntityReference::Existing(endpoints[&1]),
                    target: EntityReference::Existing(hub),
                    fields: Default::default(),
                },
            )));
            graph
                .integration_handle_for_test()
                .with_runtime(&execution, |runtime| {
                    let mut tx = runtime
                        .begin_branch_transaction(
                            selected.relational_basis_for_test(),
                            RelationalTransactionIntent::ordinary(),
                        )
                        .unwrap();
                    tx.push_batch(batch, ExecutionAllocationPolicy::SystemAllocation)
                        .unwrap();
                    let validation = tx.validate(&execution, runtime).unwrap();
                    validation
                        .custom_invariant_execution_receipts()
                        .iter()
                        .find(|receipt| receipt.rule_id().as_str() == "graph-walk-probe")
                        .expect("the typed probe judged the Native candidate")
                        .work_units()
                        .get()
                })
        })
        .unwrap()
}
