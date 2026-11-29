//! A requested upstream resolution does not strand another prepared prerequisite.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;

fn tail_seed(graph: &mut WorthQueryPrimaryGraphBootstrap<CheckpointSchema>) {
    seed(graph);
    let keys = ["diamond-tail", "diamond-tail-b", "diamond-tail-c"];
    for (key, (x, y)) in keys.into_iter().zip([(0, 0), (9, 0), (0, 9)]) {
        graph
            .bind_entity(
                WorthQueryApplicationEntitySeed::new(
                    Body::reference::<CheckpointSchema>(),
                    entity_key(key),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "BodyKey",
                    ),
                    key.to_owned(),
                )
                .field(
                    select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                        TopologyRecords,
                        Body,
                        Geometry,
                        "Length",
                    ),
                    length(151 + y),
                )
                .field(
                    select_field::<_, _, _, <PositionX as RecordSelection>::Value, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "PositionX",
                    ),
                    length(150 + x),
                )
                .field(
                    select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "PositionY",
                    ),
                    length(150 + y),
                ),
            )
            .unwrap();
        crate::checkpoint_recovery::support::principal_bootstrap::link_body_editor(graph, key);
    }
    for (from, to) in [(0, 1), (1, 2), (2, 0)] {
        graph
            .bind_relation(WorthQueryApplicationRelationSeed::new(
                PlanarSuccessor::reference::<CheckpointSchema>(),
                format!("{}-to-{}", keys[from], keys[to]),
                entity_key(keys[from]),
                entity_key(keys[to]),
            ))
            .unwrap();
    }
}

#[cfg(test)]
mod serial {
    use super::*;
    #[test]
    fn a_dropped_prerequisite_is_inspected_after_the_earlier_requested_output_resolves() {
        let _guard = checkpoint_recovery_test_guard();
        let profile =
            worth_query_host::facade::runtime::WorthQueryOutputDemandResourceProfile::standard();
        let application = support::install_program_with_seed::<program::ChainProgram>(
            None, profile, 4096, tail_seed,
        );
        let (scope, principal) = authenticate(&application);
        let request = application.request(&principal, &scope);
        let mut left = request
            .demand(PlanarOutputDemand::new("diamond-left"))
            .start_in_program::<program::ChainProgram, program::ChainRoot>(&application)
            .unwrap();
        let mut right = request
            .demand(PlanarOutputDemand::new("diamond-right"))
            .start_in_program::<program::ChainProgram, program::ChainRoot>(&application)
            .unwrap();
        let mut join = request
            .demand(ChainDemand("diamond-join".into()))
            .start_dependent_in_program::<program::ChainProgram, program::ChainConnection>(
                &application,
            )
            .unwrap();
        let mut tail = request
            .demand(ChainDemand("diamond-tail".into()))
            .start_dependent_in_program::<program::ChainProgram, program::ChainConnection>(
                &application,
            )
            .unwrap();
        settle!(left, request);
        settle!(right, request);
        settle!(join, request);
        settle!(tail, request);
        take_all_decisions();
        change_root!(request, application, "diamond-left", 5, 0x9176_4406_u64);
        change_root!(request, application, "diamond-join", 104, 0x9176_4407_u64);
        change_root!(request, application, "diamond-right", 54, 0x9176_4408_u64);
        settled_in_one_advance!(tail, request, "the caller with two prepared prerequisites");
        assert_eq!(
            take_decisions("diamond-join"),
            [[6, 55]],
            "the earlier member resolves both actual upstreams before it completes"
        );
        assert_eq!(
            output_lengths!(request, ["diamond-left", "diamond-right"]),
            [6, 55]
        );
    }
}
