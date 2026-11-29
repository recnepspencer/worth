//! A real upstream source suffix disjoint from the three preserved outputs.

use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
    WorthQueryApplicationRelationSeed, WorthQueryPrimaryGraphBootstrap,
};

pub(super) fn seed<Schema: TopologySchemaBinding>(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
) {
    for (name, x, y) in [
        ("a", 1, 1),
        ("b", 10, 15),
        ("c", 1, 10),
        ("source-b", 10, 1),
        ("source-c", 14, 10),
    ] {
        let key = format!("anchor-{name}");
        graph
            .bind_entity(
                WorthQueryApplicationEntitySeed::new(Body::reference::<Schema>(), entity_key(&key))
                    .field(
                        select_field::<_, _, _, String, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "BodyKey",
                        ),
                        key.clone(),
                    )
                    .field(
                        select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                            TopologyRecords,
                            Body,
                            Geometry,
                            "Length",
                        ),
                        length(y + 1),
                    )
                    .field(
                        select_field::<_, _, _, <PositionX as RecordSelection>::Value, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "PositionX",
                        ),
                        length(x),
                    )
                    .field(
                        select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "PositionY",
                        ),
                        length(y),
                    ),
            )
            .unwrap();
        crate::checkpoint_recovery::support::principal_bootstrap::link_body_editor(graph, &key);
    }
    // A's ordinary source query reads these two successors, but its provider
    // derives input from A's own Y. B and C still consume actual A/B output
    // authority through the unchanged ChainHandler current_output calls.
    for (from, to) in [
        ("a", "source-b"),
        ("source-b", "source-c"),
        ("source-c", "b"),
        ("b", "c"),
        ("c", "a"),
    ] {
        graph
            .bind_relation(WorthQueryApplicationRelationSeed::new(
                PlanarSuccessor::reference::<Schema>(),
                format!("anchor-{from}-to-{to}"),
                entity_key(&format!("anchor-{from}")),
                entity_key(&format!("anchor-{to}")),
            ))
            .unwrap();
    }
}

fn entity_key<Schema: TopologySchemaBinding>(
    key: &str,
) -> WorthQueryApplicationEntityKey<Schema, Body> {
    WorthQueryApplicationEntityKey::new(key.to_owned()).unwrap()
}
