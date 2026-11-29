//! Replace exactly the observed third-hop edge through ordinary unlink/link.
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_testkit_execution_primary_graph_application_attempt::domain_computation::primary_graph::tests::application_attempt::invariant_walks::schema::*;
use crate::domain_computation::primary_graph::tests::application_attempt::invariant_walks::world::World;
use crate::domain_computation::primary_graph::tests::application_attempt::invariant_walks::program::authorization::authorize;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationEffectProgram;
use worth_query_execution::facade::domain_computation::WorthQueryPrincipalResolutionMode;
use worth_execution::ExecutionAllocationPolicy as Allocation;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;

pub fn replace_next(
    world: &World,
    request: &WorthQueryRequestScope,
    target: u64,
) -> WorthQueryApplicationEffectProgram<WalkSchema, ReplaceNext, ReplaceNextInput, Node> {
    world
        .application
        .with_host_advancement(|phase| {
            let host = phase.test_host_request_for_test();
            let execution = host
                .execution_request_for(world.application.product_runtime())
                .unwrap();
            let (admission, from) = authorize(
                world,
                &phase,
                &execution,
                request,
                2,
                ReplaceNext::reference(),
                None,
            );
            let selected = world
                .application
                .select_product_branch_for_test(
                    &execution,
                    world
                        .application
                        .product_runtime()
                        .default_branch_for_test(),
                )
                .unwrap();
            let old = selected
                .resolve_entity(
                    &phase,
                    select_field::<_, _, _, u64, _, _>(
                        WalkSchemaRecords,
                        Node,
                        NodeData,
                        "NodeKey",
                    ),
                    3,
                    request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let new = selected
                .resolve_entity(
                    &phase,
                    select_field::<_, _, _, u64, _, _>(
                        WalkSchemaRecords,
                        Node,
                        NodeData,
                        "NodeKey",
                    ),
                    target,
                    request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let (_, projection, _) = world
                .invariant
                .project_admitted_operation(
                    &phase,
                    &admission,
                    |reader, subject| {
                        reader
                            .require_decision_entity(subject, Node::reference())
                            .unwrap();
                        reader
                            .require_decision_field(
                                subject,
                                select_field::<_, _, _, u64, _, _>(
                                    WalkSchemaRecords,
                                    Node,
                                    NodeData,
                                    "NodeKey",
                                ),
                            )
                            .unwrap();
                        let previous = reader
                            .resolve_entity(
                                select_field::<_, _, _, u64, _, _>(
                                    WalkSchemaRecords,
                                    Node,
                                    NodeData,
                                    "NodeKey",
                                ),
                                3,
                            )
                            .unwrap();
                        reader
                            .require_decision_relation(Next::reference(), subject, &previous)
                            .unwrap();
                        let replacement = reader
                            .resolve_entity(
                                select_field::<_, _, _, u64, _, _>(
                                    WalkSchemaRecords,
                                    Node,
                                    NodeData,
                                    "NodeKey",
                                ),
                                target,
                            )
                            .unwrap();
                        reader
                            .require_decision_entity(&replacement, Node::reference())
                            .unwrap();
                    },
                    Allocation::SystemAllocation,
                )
                .unwrap()
                .into_parts();
            let mut reads = world
                .application
                .begin_projected_application_read_attempt(
                    &phase,
                    admission,
                    projection,
                    Allocation::SystemAllocation,
                )
                .unwrap();
            let observed = reads
                .observe_relation(&execution, Next::reference(), &from, &old)
                .unwrap();
            assert_eq!(
                observed.count(),
                1,
                "the actual third-hop edge must exist before editing"
            );
            let mut effects = reads
                .complete_projected_dependencies(&phase, Allocation::SystemAllocation)
                .unwrap()
                .begin_effect_program();
            let from = effects.existing_entity(&from).unwrap();
            let new = effects.existing_entity(&new).unwrap();
            effects.unlink(Next::reference(), observed).unwrap();
            effects
                .link(
                    Next::reference(),
                    format!("replacement-{target}"),
                    &from,
                    &new,
                )
                .unwrap();
            effects.finish().unwrap()
        })
        .unwrap()
}
