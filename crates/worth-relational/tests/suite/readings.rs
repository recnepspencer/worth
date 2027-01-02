use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{
    FieldSelection::{Fields, Whole},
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
fn only_overflow_coarsens_rows_and_point_outputs_stay_exact() {
    let row = |i| Read::Row {
        row: EntityId::new(TABLE, u64::from(i), 1),
        aspects: Fields([HEIGHT].into()),
    };
    assert_eq!(record(65536, row).units(), 65536);
    let expected = [Read::Table {
        table: TABLE,
        outputs: Default::default(),
        aspects: Fields([HEIGHT].into()),
    }];
    assert_eq!(record(70000, row).reads(), expected);
    let output = Read::Output {
        producer: "height",
        row: EntityId::new(TABLE, 1, 1),
        aspect: HEIGHT,
    };
    let mut session = ReadSession::default();
    session.observe(output.clone());
    for i in 0..65536 {
        session.observe(row(i));
    }
    assert_eq!(session.finish().reads(), [output, expected[0].clone()]);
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
        projected: Fields([HEIGHT].into()),
    });
    assert_eq!(
        reads.reads(),
        [Read::Index {
            index: "bounds",
            table: TABLE,
            projected: Fields([HEIGHT].into())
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
        projected: Fields([HEIGHT].into()),
    };
    let mut session = ReadSession::default();
    for i in 0..65536 {
        session.observe(area(i, "bounds"));
    }
    assert!(!session.covers_areas("bounds", TABLE, &Fields([HEIGHT].into())));
    session.observe(area(65536, "bounds"));
    assert!(session.covers_areas("bounds", TABLE, &Fields([HEIGHT].into())));
    assert!(!session.covers_areas("bounds", TableId::new(8), &Fields([HEIGHT].into())));
    assert!(!session.covers_areas(
        "bounds",
        TABLE,
        &Fields([HEIGHT, SchemaAspectId::new(10)].into())
    ));
    for other in ["area", "zone"] {
        assert!(!session.covers_areas(other, TABLE, &Fields([HEIGHT].into())));
        session.observe(area(0, other));
        assert!(session.covers_areas(other, TABLE, &Fields([HEIGHT].into())));
    }
    assert_eq!(session.finish().reads().len(), 3);
}

#[test]
fn query_and_coverage_overflow_retain_their_scope() {
    let reads = record(65537, |i| Read::Query {
        selector: "tall",
        table: TABLE,
        operands: i.to_le_bytes().to_vec(),
        projected: Fields([HEIGHT].into()),
    });
    assert_eq!(
        reads.reads(),
        [Read::Table {
            table: TABLE,
            outputs: Default::default(),
            aspects: Fields([HEIGHT].into())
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
        projected: Fields([HEIGHT].into()),
        target: TABLE,
    });
    assert_eq!(
        reads.reads(),
        [
            Read::Table {
                table: TABLE,
                outputs: Default::default(),
                aspects: Fields([HEIGHT].into())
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
            let projected = Fields([HEIGHT].into());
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
                    projected: Fields([SchemaAspectId::new(id)].into()),
                },
                8 => Read::Table {
                    table: TABLE,
                    outputs: Default::default(),
                    aspects: Fields([SchemaAspectId::new(id)].into()),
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
        let reads = parent.finish();
        match reads.reads() {
            [Read::Index {
                projected: Fields(fields),
                ..
            }] if category == 7 => assert_eq!(fields.len(), 2),
            [Read::Table {
                aspects: Fields(fields),
                ..
            }] if category == 8 => assert_eq!(fields.len(), 2),
            _ => assert_eq!(reads.reads().len(), 2, "{items:?}"),
        }
    }
}

#[test]
fn presence_whole_and_explicit_outputs_survive_union_in_either_order() {
    let row = EntityId::new(TABLE, 1, 1);
    let output = SchemaAspectId::new(13);
    for selections in [
        [Fields(Default::default()), Whole, Fields([HEIGHT].into())],
        [Whole, Fields([HEIGHT].into()), Fields(Default::default())],
    ] {
        let mut session = ReadSession::default();
        for aspects in selections {
            session.observe(Read::Row {
                row,
                aspects: aspects.clone(),
            });
            session.observe(Read::Table {
                table: TABLE,
                outputs: if aspects == Whole {
                    Default::default()
                } else {
                    [output].into()
                },
                aspects,
            });
        }
        assert_eq!(
            session.finish().reads(),
            [
                Read::Row {
                    row,
                    aspects: Whole
                },
                Read::Table {
                    table: TABLE,
                    aspects: Whole,
                    outputs: [output].into()
                }
            ]
        );
    }
}

#[test]
fn only_tagged_canonical_selections_are_admitted() {
    use worth_value::Value::{Entity, Text, UInt};
    let row = EntityId::new(TABLE, 2, 1);
    let mut wire = vec![UInt(0)];
    let read = Read::Row {
        row,
        aspects: Fields([HEIGHT, SchemaAspectId::new(11)].into()),
    };
    read.encode(&mut wire).unwrap();
    assert_eq!(
        wire,
        [
            UInt(0),
            Text("row".into()),
            Entity(row),
            UInt(1),
            UInt(2),
            UInt(9),
            UInt(11)
        ]
    );
    let decode = |tail: &[_]| worth_relational::memo_metadata(&|_| None, &|_, _| None, tail, None);
    assert_eq!(decode(&wire).unwrap().unwrap().reads.reads(), [read]);
    for suffix in [
        vec![1, 2, 11, 9],
        vec![1, 2, 9, 9],
        vec![2],
        vec![1, 1],
        vec![0, 9],
        vec![1, 0, 9],
    ] {
        let mut bad = wire[..3].to_vec();
        bad.extend(suffix.into_iter().map(UInt));
        assert!(matches!(
            decode(&bad),
            Err(worth_relational::Error::Corrupt(_))
        ));
    }
    for bad in [
        vec![UInt(0), Entity(row)],
        vec![UInt(0), Text("unknown".into())],
    ] {
        assert!(matches!(
            decode(&bad),
            Err(worth_relational::Error::Corrupt(_))
        ));
    }
}

#[test]
fn widening_skips_an_irreducible_larger_category() {
    let mut session = ReadSession::default();
    for relation in 0..65535 {
        session.observe(Read::Neighbours {
            relation,
            owner: EntityId::new(TABLE, 1, 1),
            incoming: false,
            limit: 1,
        });
    }
    for slot in [1, 2] {
        session.observe(Read::Row {
            row: EntityId::new(TABLE, slot, 1),
            aspects: Fields(Default::default()),
        });
    }
    let saved = session.finish();
    assert_eq!(saved.units(), 65536);
    assert_eq!(
        saved
            .reads()
            .iter()
            .filter(|read| matches!(read, Read::Neighbours { .. }))
            .count(),
        65535
    );
    assert!(saved.reads().contains(&Read::Table {
        table: TABLE,
        aspects: Fields(Default::default()),
        outputs: Default::default()
    }));
}

#[test]
fn tagged_table_outputs_are_canonical_and_separate_from_authored_fields() {
    use worth_value::Value::{Text, UInt};
    let read = Read::Table {
        table: TABLE,
        aspects: Whole,
        outputs: [HEIGHT, SchemaAspectId::new(11)].into(),
    };
    let mut wire = vec![UInt(0)];
    read.encode(&mut wire).unwrap();
    assert_eq!(
        wire,
        [
            UInt(0),
            Text("table".into()),
            UInt(7),
            UInt(0),
            UInt(2),
            UInt(9),
            UInt(11)
        ]
    );
    let decode = |tail: &[_]| worth_relational::memo_metadata(&|_| None, &|_, _| None, tail, None);
    assert_eq!(decode(&wire).unwrap().unwrap().reads.reads(), [read]);
    for invalid in [9, 8] {
        let mut bad = wire.clone();
        *bad.last_mut().unwrap() = UInt(invalid);
        assert!(matches!(
            decode(&bad),
            Err(worth_relational::Error::Corrupt(_))
        ));
    }
}

#[test]
fn asked_keeps_duplicates_in_order_through_widening_and_storage() {
    use worth_relational::{memo_metadata, RecipeStamp};
    use worth_value::{RawBytes, Value};
    let recipe = RecipeStamp {
        name: "price",
        version: 1,
        output: ("band", 1),
        schema: 7,
    };
    let ask = |byte, len| Read::Asked {
        recipe,
        question: RawBytes::try_new(vec![byte; len]).unwrap(),
        answer_digest: [byte; 32],
    };
    let asks = [ask(b'z', 64), ask(b'a', 65), ask(b'z', 64)];
    let mut session = ReadSession::default();
    for ask in &asks {
        session.observe(ask.clone());
    }
    assert_eq!(session.units(), 3 + 4 + 3);
    for i in 0..65537 {
        session.observe(Read::Row {
            row: EntityId::new(TABLE, i, 1),
            aspects: Whole,
        });
    }
    let reads = session.finish();
    assert_eq!(reads.units(), 11);
    assert_eq!(&reads.reads()[1..], &asks);
    let mut wire = vec![Value::UInt(0)];
    for read in reads.reads() {
        read.encode(&mut wire).unwrap();
    }
    let decoded = memo_metadata(
        &|name| (name == recipe.name).then_some(recipe),
        &|_, _| None,
        &wire,
        Some(recipe),
    )
    .unwrap()
    .unwrap();
    let other = RecipeStamp {
        name: "other",
        ..recipe
    };
    assert!(matches!(
        memo_metadata(&|_| Some(recipe), &|_, _| None, &wire, Some(other)),
        Err(worth_relational::Error::Corrupt(_))
    ));
    assert_eq!(decoded.reads.reads(), reads.reads());
}

#[test]
fn a_second_eviction_invalidates_an_in_flight_comparison_of_a_shared_ancestor() {
    use std::{num::NonZeroUsize, sync::Arc};
    use worth_authz::Audience;
    use worth_id::HomeId;
    use worth_relational::{
        DbRoot, Pages, ReadView, ReadingKey, Readings, RecipeStamp, Schema, Standing, MAIN,
    };
    use worth_store::{RamDisk, RamMedia, Store, StoreConfig};
    use worth_value::{RawBytes, Timestamp};

    let home = HomeId::from_bytes([19; 16]);
    let (store, _) = Store::open(RamMedia::new(&RamDisk::new()), StoreConfig::new(home)).unwrap();
    let schema = Schema::builder().build().unwrap();
    let pages = Pages::recovering(store.checkpoint_reader().unwrap());
    let root = Arc::new(DbRoot::genesis(&schema, home, &pages).unwrap());
    let who = Audience::new(EntityId::new(TABLE, 1, 0), MAIN, Timestamp::UNIX_EPOCH);
    let view = ReadView::at(schema, root.clone(), who, None).unwrap();
    let mut graph = Readings::new(NonZeroUsize::MIN, NonZeroUsize::MIN);
    graph.track(&root, MAIN).unwrap();
    let recipe = RecipeStamp {
        name: "sum",
        version: 1,
        output: ("total", 1),
        schema: 7,
    };
    let question = |n| RawBytes::try_new(vec![n]).unwrap();
    let key = |n| ReadingKey::new(recipe.question_key(&question(n)), [0; 32], &view);
    let reads = |children: &[u8]| {
        record(children.len() as u32, |i| Read::Asked {
            recipe,
            question: question(children[i as usize]),
            answer_digest: [0; 32],
        })
    };
    let at = view.commit();
    let first = graph.admit(key(1), at, &reads(&[])).unwrap();
    let second = graph.admit(key(2), at, &reads(&[])).unwrap();
    let _middle = graph.admit(key(3), at, &reads(&[1, 2])).unwrap();
    let root = graph.admit(key(4), at, &reads(&[3])).unwrap();
    assert!(matches!(
        graph.standing(&key(4), at, &[]),
        Standing::Current(_)
    ));
    drop(first);
    let Standing::Compare { token, .. } = graph.standing(&key(4), at, &[]) else {
        panic!("removing the first leaf must reach the root");
    };
    drop(second);
    graph.counts();
    assert!(!graph.confirm(root.id(), at, token));
}

#[test]
fn an_answer_lookup_round_trips_beside_disclosure_witnesses() {
    use std::collections::BTreeSet;
    use worth_id::{CommitId, ScopeKey};
    use worth_relational::{
        memo_metadata, memo_row, DirectDisclosure, MemoDeadline, MemoWitness, MAIN,
    };
    use worth_value::Value;

    let subject = EntityId::new(TABLE, 1, 1);
    for selected in [false, true] {
        let reads = record(1, |_| Read::Witness {
            subject,
            table: TABLE,
            selected,
        });
        for n in 0..=2 {
            for domain in 0..=2 {
                let witnesses: BTreeSet<_> = (0..n)
                    .map(|i| MemoWitness {
                        entity: EntityId::new(TABLE, i + 1, 1),
                        scope: ScopeKey::DEFAULT,
                        needed: (3, (1..=domain).collect()),
                    })
                    .collect();
                for own in 0..=witnesses.len() {
                    for deadline in [None, Some(MemoDeadline::Row(subject))] {
                        let deadlines: BTreeSet<_> = deadline.into_iter().collect();
                        let direct = DirectDisclosure {
                            witnesses: witnesses.iter().take(own).cloned().collect(),
                            deadlines: deadlines.clone(),
                        };
                        let row = memo_row(
                            (&[1; 32], MAIN, CommitId::from_bytes([2; 32])),
                            ([3; 32], "status"),
                            &Value::Bool(selected),
                            (&BTreeSet::new(), &witnesses, &deadlines, Some(&direct)),
                            &reads,
                            None,
                        )
                        .unwrap();
                        let decoded = memo_metadata(&|_| None, &|_, _| None, &row[5..], None)
                            .unwrap()
                            .unwrap();
                        assert_eq!(decoded.reads.reads(), reads.reads());
                        assert!(decoded.witnesses == witnesses);
                        assert!(decoded.direct.witnesses == direct.witnesses);
                        assert!(decoded.deadline_sources == deadlines);
                        assert!(decoded.direct.deadlines == direct.deadlines);
                    }
                }
            }
        }
    }
}

#[test]
fn every_observation_round_trips_as_the_first_read() {
    use worth_relational::{memo_metadata, RecipeStamp, ResolutionSelection};
    use worth_value::{PersistentNameId, RawBytes};

    let row = EntityId::new(TABLE, 2, 1);
    let name = PersistentNameId::from_bytes([5; 32]);
    let recipe = RecipeStamp {
        name: "height",
        version: 1,
        output: ("size", 1),
        schema: 7,
    };
    for read in [
        Read::Asked {
            recipe,
            question: RawBytes::from_array(&[1]),
            answer_digest: [2; 32],
        },
        Read::Resolution(name, ResolutionSelection::Exact),
        Read::HeldName(row),
        Read::Lineage(name, 3),
        Read::Witness {
            subject: row,
            table: TABLE,
            selected: true,
        },
        Read::Group {
            table: TABLE,
            aspect: HEIGHT,
            owner: row,
            key: vec![1],
        },
        Read::Row {
            row,
            aspects: Whole,
        },
        Read::Neighbours {
            relation: 1,
            owner: row,
            incoming: true,
            limit: 2,
        },
        Read::NeighbourBatch {
            relation: 1,
            sources: vec![row],
            incoming: false,
            limit: 1,
            projected: Whole,
            target: TABLE,
        },
        Read::Output {
            producer: "height",
            row,
            aspect: HEIGHT,
        },
        Read::Area {
            aspect: HEIGHT,
            partition: vec![1],
            corners: ([0; 3], [1; 3]),
            index: "height",
            table: TABLE,
            operands: vec![2],
            projected: Whole,
        },
        Read::Query {
            selector: "height",
            table: TABLE,
            operands: vec![3],
            projected: Whole,
        },
        Read::Coverage {
            producer: "height",
            partition: Some((0, row)),
            routes: page(Some(row)),
        },
        Read::Index {
            index: "height",
            table: TABLE,
            projected: Whole,
        },
        Read::Table {
            table: TABLE,
            aspects: Whole,
            outputs: [HEIGHT].into(),
        },
        Read::Relation { relation: 1 },
        Read::Pairs {
            producer: "height",
            routes: page(Some(row)),
            operands: vec![4],
        },
    ] {
        let wire = record(1, |_| read.clone())
            .evidence(&Default::default())
            .unwrap();
        let decoded = memo_metadata(
            &|name| (name == recipe.name).then_some(recipe),
            &|_, name| (name == "height").then_some("height"),
            &wire,
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(decoded.reads.reads(), [read]);
    }
}

#[test]
fn malformed_witnesses_are_corrupt() {
    use worth_value::Value::{Bool, Entity, Int, Text, UInt};
    let row = Entity(EntityId::new(TABLE, 1, 1));
    for fields in [
        vec![row.clone(), UInt(7)],
        vec![row.clone(), UInt(7), Int(1)],
        vec![row.clone(), UInt(7), UInt(1)],
        vec![row.clone(), UInt(7), UInt(1), UInt(1)],
        vec![row.clone(), UInt(7), UInt(1), Bool(false)],
        vec![row.clone(), Bool(true), Bool(false)],
        vec![row, UInt(u64::MAX), Bool(true)],
        vec![UInt(1), UInt(7), Bool(true)],
    ] {
        let mut wire = vec![UInt(0), Text("witness".into())];
        wire.extend(fields);
        assert!(
            matches!(
                worth_relational::memo_metadata(&|_| None, &|_, _| None, &wire, None),
                Err(worth_relational::Error::Corrupt("memo dependencies"))
            ),
            "{wire:?}"
        );
    }
}
