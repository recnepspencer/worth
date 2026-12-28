use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{
    PageRoutes, ReadSession, RecordedRead as Read, RecordedReads, WatchFootprint,
};

fn record(count: u32, read: impl Fn(u32) -> Read) -> RecordedReads {
    let mut session = ReadSession::default();
    for i in 0..count {
        session.observe(read(i));
    }
    session.finish()
}

const TABLE: TableId = TableId::new(7);
const HEIGHT: SchemaAspectId = SchemaAspectId::new(9);

fn page(key: Option<EntityId>) -> PageRoutes {
    let mut routes = PageRoutes::recording(&WatchFootprint::new().with(TABLE, HEIGHT));
    if let Some(key) = key {
        routes.posting(HEIGHT, key);
    }
    routes
}

#[test]
fn only_overflow_coarsens_rows_and_output_columns() {
    let row = |i| Read::Row {
        row: EntityId::new(TABLE, u64::from(i), 1),
        aspects: [HEIGHT].into(),
    };
    assert_eq!(record(65536, row).units(), 65536);
    let expected = [Read::Table {
        table: TABLE,
        aspects: [HEIGHT].into(),
    }];
    assert_eq!(record(70000, row).reads(), expected);
    assert_eq!(
        record(65537, |i| Read::Output {
            producer: "height",
            row: EntityId::new(TABLE, u64::from(i), 1),
            aspect: HEIGHT
        })
        .reads(),
        expected
    );
}

#[test]
fn empty_probes_coarsen_to_the_index_in_every_lane() {
    let reads = record(65537, |i| Read::Area {
        aspect: HEIGHT,
        partition: Vec::new(),
        corners: ([0; 3], [0; 3]),
        index: "bounds",
        table: TABLE,
        operands: i.to_le_bytes().to_vec(),
        projected: [HEIGHT].into(),
    });
    assert_eq!(
        reads.reads(),
        [Read::Index {
            index: "bounds",
            table: TABLE,
            projected: [HEIGHT].into()
        }]
    );
}

#[test]
fn only_an_overflowed_index_covers_its_later_areas() {
    let area = |i: u32, index| Read::Area {
        aspect: HEIGHT,
        partition: Vec::new(),
        corners: ([0; 3], [0; 3]),
        index,
        table: TABLE,
        operands: i.to_le_bytes().to_vec(),
        projected: [HEIGHT].into(),
    };
    let mut session = ReadSession::default();
    for i in 0..65536 {
        session.observe(area(i, "bounds"));
    }
    assert!(!session.covers_areas("bounds", TABLE, &[HEIGHT].into()));
    session.observe(area(65536, "bounds"));
    assert!(session.covers_areas("bounds", TABLE, &[HEIGHT].into()));
    assert!(!session.covers_areas("bounds", TableId::new(8), &[HEIGHT].into()));
    assert!(!session.covers_areas("bounds", TABLE, &[HEIGHT, SchemaAspectId::new(10)].into()));
    for other in ["area", "zone"] {
        assert!(!session.covers_areas(other, TABLE, &[HEIGHT].into()));
        session.observe(area(0, other));
        assert!(session.covers_areas(other, TABLE, &[HEIGHT].into()));
    }
    assert_eq!(session.finish().reads().len(), 3);
}

#[test]
fn query_and_coverage_overflow_retain_their_scope() {
    let reads = record(65537, |i| Read::Query {
        selector: "tall",
        table: TABLE,
        operands: i.to_le_bytes().to_vec(),
        projected: [HEIGHT].into(),
    });
    assert_eq!(
        reads.reads(),
        [Read::Table {
            table: TABLE,
            aspects: [HEIGHT].into()
        }]
    );
    let reads = record(65537, |i| Read::Coverage {
        routes: page(Some(EntityId::new(TABLE, u64::from(i), 1))),
        producer: "bounds",
        partition: Some((0, EntityId::new(TABLE, u64::from(i), 1))),
    });
    assert_eq!(
        reads.reads(),
        [Read::Coverage {
            routes: page(None),
            producer: "bounds",
            partition: None
        }]
    );
    let reads = record(65537, |i| Read::Pairs {
        routes: page(Some(EntityId::new(TABLE, u64::from(i), 1))),
        producer: "near",
        operands: i.to_le_bytes().to_vec(),
    });
    assert_eq!(
        reads.reads(),
        [Read::Coverage {
            routes: page(None),
            producer: "near",
            partition: None
        }]
    );
}

#[test]
fn batch_overflow_retains_target_columns_as_well_as_the_relation() {
    let reads = record(65537, |i| Read::NeighbourBatch {
        relation: 3,
        sources: vec![EntityId::new(TABLE, u64::from(i), 1)],
        incoming: false,
        limit: 1,
        projected: [HEIGHT].into(),
        target: TABLE,
    });
    assert_eq!(
        reads.reads(),
        [
            Read::Table {
                table: TABLE,
                aspects: [HEIGHT].into()
            },
            Read::Relation { relation: 3 }
        ]
    );
    let reads = record(65537, |i| Read::Neighbours {
        relation: 3,
        owner: EntityId::new(TABLE, u64::from(i), 1),
        incoming: true,
        limit: 2,
    });
    assert_eq!(reads.reads(), [Read::Relation { relation: 3 }]);
}

#[test]
fn each_disclosed_read_keeps_distinct_observations_and_merges_repeats() {
    let lean =
        include_str!("../../../../proofs/lean/composition/relational_signal/ReadingMarks.lean");
    let script = lean
        .split_once("def categoryVector ")
        .unwrap()
        .1
        .split_once("theorem category_vector")
        .unwrap()
        .0;
    let values: Vec<u32> = script
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().unwrap())
        .collect();
    assert_eq!(values.len(), 33);
    for (category, items) in values.as_chunks::<3>().0.iter().enumerate() {
        let mut parent = ReadSession::default();
        for &id in items {
            let row = EntityId::new(TABLE, u64::from(id), 1);
            let projected = [HEIGHT].into();
            let operands = id.to_le_bytes().to_vec();
            let read = match category {
                0 => Read::Row {
                    row,
                    aspects: projected,
                },
                1 => Read::Neighbours {
                    relation: 1,
                    owner: row,
                    incoming: false,
                    limit: 1,
                },
                2 => Read::NeighbourBatch {
                    relation: 1,
                    sources: vec![row],
                    incoming: false,
                    limit: 1,
                    target: TABLE,
                    projected,
                },
                3 => Read::Output {
                    producer: "height",
                    row,
                    aspect: HEIGHT,
                },
                4 => Read::Area {
                    aspect: HEIGHT,
                    partition: vec![],
                    corners: ([0; 3], [0; 3]),
                    index: "area",
                    table: TABLE,
                    operands,
                    projected,
                },
                5 => Read::Query {
                    selector: "low",
                    table: TABLE,
                    operands,
                    projected,
                },
                6 => Read::Coverage {
                    routes: page(Some(row)),
                    producer: "path",
                    partition: Some((0, row)),
                },
                7 => Read::Index {
                    index: "area",
                    table: TABLE,
                    projected: [SchemaAspectId::new(id)].into(),
                },
                8 => Read::Table {
                    table: TABLE,
                    aspects: [SchemaAspectId::new(id)].into(),
                },
                9 => Read::Relation { relation: id },
                10 => Read::Pairs {
                    routes: page(Some(row)),
                    producer: "pair",
                    operands,
                },
                _ => unreachable!(),
            };
            let mut child = ReadSession::default();
            child.observe(read);
            parent.include(&child.finish());
        }
        assert_eq!(parent.finish().reads().len(), 2, "{items:?}");
    }
}
