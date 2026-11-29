//! The six editable bodies and their successor rings for checkpoint recovery.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;

pub(in crate::checkpoint_recovery) fn seed_cycle<Schema: TopologySchemaBinding>(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
) {
    for (name, x, y) in [
        ("a", 1, 1),
        ("b", 10, 1),
        ("c", 1, 10),
        ("isolated", 50, 50),
        ("island", 60, 50),
        ("atoll", 50, 60),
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
                    // The initial performed publication writes an equal derived
                    // value; native revisions still decide whether it can reuse.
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
        principal_bootstrap::link_body_editor(graph, &key);
    }
    for (from, to) in [
        ("a", "b"),
        ("b", "c"),
        ("c", "a"),
        ("isolated", "island"),
        ("island", "atoll"),
        ("atoll", "isolated"),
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
