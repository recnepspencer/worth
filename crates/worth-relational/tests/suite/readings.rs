use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{ReadSession, RecordedRead as Read, RecordedReads};

fn record(count: u32, read: impl Fn(u32) -> Read) -> RecordedReads {
    let mut session = ReadSession::default();
    for i in 0..count {
        session.observe(read(i));
    }
    session.finish()
}

const TABLE: TableId = TableId::new(7);
const HEIGHT: SchemaAspectId = SchemaAspectId::new(9);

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
        producer: "bounds",
        partition: Some(i.to_le_bytes().to_vec()),
    });
    assert_eq!(
        reads.reads(),
        [Read::Coverage {
            producer: "bounds",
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
