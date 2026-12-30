//! Registration permutations exercise the component and index vectors against
//! the same schema builder and live transaction that applications use.
use super::*;
use std::sync::Mutex;
use worth_relational::{DependencyStep, OrderProblem};
use worth_value::InlineBytes;

const P: SchemaAspectId = SchemaAspectId::new(10);
const C: SchemaAspectId = SchemaAspectId::new(20);
const Q: SchemaAspectId = SchemaAspectId::new(30);
const MODEL: &str = include_str!("../../../../../proofs/lean/relational/SettlementPlan.lean");

fn schedule(order: [usize; 3], feedback: bool) -> Result<Schema, Error> {
    let (aspect, rank) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
    let p = DerivedDecl::tracked(P, |r, id| {
        let team = r.follow(id, OWNER, 0)?.unwrap();
        Ok(DerivedOutput::Inline(
            r.produced(team, C)?.unwrap().to_vec(),
        ))
    })
    .ranked(RANK, OWNER)
    .observes(Observed::Aspect(C), Reach::Settled);
    let c = DerivedDecl::tracked(C, |r, team| {
        let all = r.probe_owned(team, Q, IndexQuery::Stab(Value::Int(1)))?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(all.len() as u64)]))
    })
    .observes(Observed::Index(Q), Reach::Settled);
    let mut q = DerivedDecl::tracked(Q, |_, _| {
        Ok(DerivedOutput::Inline(vec![Value::Int(0), Value::Int(2)]))
    })
    .ranked(RANK, OWNER);
    if feedback {
        q = q.observes(Observed::Aspect(P), Reach::EarlierRanks);
    }
    let mut decls = [Some(p), Some(c), Some(q)];
    let mut builder = members()
        .aspect(aspect)
        .derived(rank.footprint(RANK, |_| Ok(worth_value::Footprint::Keys(vec![1]).into())))
        .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(P, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(C, TEAM, FieldPolicy::Open))
        .aspect(AspectDecl::fields(Q, MEMBER, &[FieldPolicy::Open; 2]))
        .index(IndexDecl::Interval {
            aspect: Q,
            low: 0,
            high: 1,
        })
        .partition_index(Q, OWNER);
    for n in order {
        builder = builder.derived(decls[n].take().unwrap());
    }
    builder.build()
}

#[test]
fn condition_between_ranked_families() {
    let expected = [
        DependencyStep {
            reader: P,
            writer: C,
            observed: Observed::Aspect(C),
            reach: Reach::Settled,
        },
        DependencyStep {
            reader: C,
            writer: Q,
            observed: Observed::Index(Q),
            reach: Reach::Settled,
        },
        DependencyStep {
            reader: Q,
            writer: P,
            observed: Observed::Aspect(P),
            reach: Reach::EarlierRanks,
        },
    ];
    let vector = expected.map(|e| e.reader.get());
    assert!(MODEL.contains(&format!(
        "def planVector : List Nat := {}",
        format!("{vector:?}").replace(' ', "")
    )));
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        assert_eq!(
            schedule(order, true).err(),
            Some(Error::ProducerOrder {
                problem: OrderProblem::Cycle,
                path: Box::new(expected)
            })
        );
        let db = Race::new(schedule(order, false).unwrap());
        let mut tx = db.begin(&db.genesis, 1);
        let team = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        let ids = [0, 90].map(|rank| {
            let id = tx.create_child(MEMBER, team).unwrap();
            tx.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
            tx.put(id, RANK, vec![Value::UInt(rank)]).unwrap();
            id
        });
        let root = db.publish(&db.genesis, &db.seal(tx), 1);
        let mut check = db.begin(&root, 2);
        for id in ids {
            assert_eq!(
                check.get(id, P).unwrap().unwrap().to_vec(),
                [Value::UInt(2)]
            );
        }
    }
}

#[test]
fn index_sources_are_suppliers() {
    let writers = [40, 50, 60].map(SchemaAspectId::new);
    let [emitter, a, b] = writers;
    let index = SchemaAspectId::new(70);
    let table = TableId::new(42);
    let owner = SchemaAspectId::new(90);
    let mut actual = Vec::new();
    for writer in writers {
        let simple = |out| DerivedDecl::tracked(out, |_, _| Ok(DerivedOutput::Absent));
        let mut builder = members_with_outputs(&[(table, owner)])
            .aspect(AspectDecl::field(P, TEAM, FieldPolicy::Open))
            .derived(simple(P).observes(Observed::Index(index), Reach::Settled))
            .aspect(
                AspectDecl::fields(index, table, &[FieldPolicy::Open; 2])
                    .projected_from(Box::new([a, b]), None),
            )
            .index(IndexDecl::Interval {
                aspect: index,
                low: 0,
                high: 1,
            });
        for id in writers {
            let mut producer = simple(id);
            let subject = if id == emitter {
                producer = producer.emits(table).disclosed_emission(table, owner);
                TEAM
            } else {
                table
            };
            if id == writer {
                producer = producer.observes(Observed::Aspect(P), Reach::Settled);
            }
            builder = builder
                .aspect(AspectDecl::field(id, subject, FieldPolicy::Open))
                .derived(producer);
        }
        let error = builder.build().err().unwrap();
        let Error::ProducerOrder {
            problem: OrderProblem::Cycle,
            path,
        } = error
        else {
            panic!("{error:?}")
        };
        assert_eq!(path.len(), 2);
        assert_eq!(path[0].observed, Observed::Index(index));
        actual.push(path[0].writer.get());
    }
    assert_eq!(actual, [40, 50, 60]);
    assert!(MODEL.contains(&format!(
        "def indexVector : List Nat := {}",
        format!("{actual:?}").replace(' ', "")
    )));
}

#[test]
fn mutual_targets_are_lawful() {
    // Neither emitter reads the other population. Authored references name
    // identities allocated on the first edit, without a value observation.
    let ids = Arc::new(Mutex::new([None; 2]));
    let outputs = [0, 1].map(|i| (TableId::new(50 + i), SchemaAspectId::new(90 + i)));
    let mut builder = members_with_outputs(&outputs);
    for (i, (table, owner)) in (0..).zip(outputs) {
        let [writer, pointer, field, watch] =
            [50 + i, 60 + i, 70 + i, 80 + i].map(SchemaAspectId::new);
        let log = ids.clone();
        builder = builder
            .aspect(AspectDecl::field(pointer, TEAM, FieldPolicy::Open))
            .aspect(AspectDecl::field(writer, TEAM, FieldPolicy::Open))
            .aspect(AspectDecl::field(field, table, FieldPolicy::Open))
            .aspect(AspectDecl::field(watch, table, FieldPolicy::Open))
            .derived(
                DerivedDecl::tracked(writer, move |r, team| {
                    let target = r.follow(team, pointer, 0)?.unwrap_or(team);
                    r.emit(
                        table,
                        InlineBytes::default(),
                        vec![
                            (field, vec![Value::Entity(target)]),
                            (owner, vec![Value::Entity(team)]),
                        ],
                    )?;
                    Ok(DerivedOutput::Inline(vec![Value::UInt(1)]))
                })
                .emits(table)
                .disclosed_emission(table, owner)
                .observes(Observed::Aspect(pointer), Reach::Settled),
            )
            .derived(DerivedDecl::tracked(watch, move |_, id| {
                log.lock().unwrap()[i as usize] = Some(id);
                Ok(DerivedOutput::Absent)
            }));
    }
    let db = Race::new(builder.build().unwrap());
    let mut tx = db.begin(&db.genesis, 1);
    let team = tx
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let head = db.publish(&db.genesis, &db.seal(tx), 1);
    let [a, b] = ids.lock().unwrap().map(Option::unwrap);
    let mut tx = db.begin(&head, 2);
    for (key, target) in [(60, b), (61, a)] {
        tx.put(team, SchemaAspectId::new(key), vec![Value::Entity(target)])
            .unwrap();
    }
    let head = db.publish(&head, &db.seal(tx), 2);
    let mut verify = db.begin(&head, 3);
    for (id, key, other) in [(a, 70, b), (b, 71, a)] {
        assert_eq!(
            verify
                .get(id, SchemaAspectId::new(key))
                .unwrap()
                .unwrap()
                .to_vec(),
            [Value::Entity(other)]
        );
    }
}

#[test]
fn two_readers_share_the_closed_operand_at_each_cut() {
    // The operand stops at the nearest row, including an explicit zero.
    // Its own published value and both readers must use the same evaluation.
    for order in [
        [P, C, Q],
        [P, Q, C],
        [C, P, Q],
        [C, Q, P],
        [Q, C, P],
        [Q, P, C],
    ] {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (aspect, index) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
        let mut builder = members()
            .aspect(aspect)
            .derived(index.footprint(RANK, |_| Ok(worth_value::Footprint::Keys(vec![1]).into())))
            .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open));
        for output in order {
            let visits = calls.clone();
            let d = if output == Q {
                DerivedDecl::tracked(output, move |r, id| {
                    visits.lock().unwrap().push(id);
                    let value = match r.earlier()?.last() {
                        None => vec![Value::UInt(99)],
                        Some(&previous) => r.get(previous, SCORE)?.unwrap().to_vec(),
                    };
                    Ok(DerivedOutput::Inline(value))
                })
                .observes(Observed::Aspect(SCORE), Reach::EarlierRanks)
                .observes(Observed::Aspect(RANK), Reach::EarlierRanks)
            } else {
                DerivedDecl::tracked(output, |r, id| {
                    Ok(DerivedOutput::Inline(r.produced(id, Q)?.unwrap().to_vec()))
                })
                .observes(Observed::Aspect(Q), Reach::Settled)
            };
            builder = builder
                .aspect(AspectDecl::field(output, MEMBER, FieldPolicy::Open))
                .derived(d.ranked(RANK, OWNER));
        }
        let db = Race::new(builder.build().unwrap());
        let mut tx = db.begin(&db.genesis, 1);
        let team = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        let [a, b, c] = [(1, 8), (2, 0), (3, 4)].map(|(rank, value)| {
            let id = tx.create_child(MEMBER, team).unwrap();
            tx.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
            tx.put(id, RANK, vec![Value::UInt(rank)]).unwrap();
            tx.put(id, SCORE, vec![Value::UInt(value)]).unwrap();
            id
        });
        let mut root = db.publish(&db.genesis, &db.seal(tx), 1);
        for (nonce, expected) in [
            (2, vec![(a, 99), (b, 8), (c, 0)]),
            (3, vec![(a, 99), (b, 8), (c, 0)]),
            (4, vec![(a, 99), (c, 8), (b, 5)]),
            (5, vec![(a, 99), (b, 8)]),
        ] {
            let mut tx = db.begin(&root, nonce);
            let seen = std::mem::take(&mut *calls.lock().unwrap());
            assert_eq!(
                seen.len(),
                seen.iter().collect::<std::collections::BTreeSet<_>>().len(),
                "{nonce}: {seen:?}"
            );
            if nonce == 2 {
                assert_eq!(seen.len(), 3);
            }
            if nonce == 3 {
                assert!(seen.is_empty(), "a future field woke a prefix");
            }
            for (id, value) in expected {
                for field in order {
                    assert_eq!(
                        tx.get(id, field).unwrap().unwrap().to_vec(),
                        [Value::UInt(value)]
                    );
                }
            }
            match nonce {
                2 => tx.put(c, SCORE, vec![Value::UInt(5)]).unwrap(),
                3 => tx.put(b, RANK, vec![Value::UInt(4)]).unwrap(),
                4 => {
                    tx.delete(c).unwrap();
                }
                _ => break,
            }
            root = db.publish(&root, &db.seal(tx), nonce);
        }
    }
}

#[test]
fn shuffling_the_schema_preserves_names_logged_bytes_and_cycle_witnesses() {
    use worth_relational::{LoggedDelta, NamingScheme};

    let mut seed = 0x853c_49e6_748f_ea9b_u64;
    let mut baseline = None;
    for i in 0..200 {
        let mut order = [0, 1, 2];
        for j in (1..order.len()).rev() {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            order.swap(j, (seed >> 32) as usize % (j + 1));
        }
        let table = TableId::new(51);
        let owner = SchemaAspectId::new(52);
        let name = Arc::new(Mutex::new(None));
        let record = name.clone();
        let mut decls = [
            Some(
                DerivedDecl::tracked(P, move |r, id| {
                    let team = r.follow(id, OWNER, 0)?.unwrap();
                    let key = InlineBytes::default();
                    r.emit(table, key.clone(), vec![(owner, vec![Value::Entity(team)])])?;
                    r.emit_birth(table, key, 51, InlineBytes::try_new(*b"first").unwrap())?;
                    Ok(DerivedOutput::Inline(vec![Value::UInt(1)]))
                })
                .emits(table)
                .disclosed_emission(table, owner),
            ),
            Some(
                DerivedDecl::tracked(C, move |r, id| {
                    let mut recorded = record.lock().unwrap();
                    assert!(recorded.replace(r.name_of(id)?.unwrap()).is_none());
                    Ok(DerivedOutput::Inline(vec![Value::UInt(2)]))
                })
                .observes(Observed::Names(table), Reach::Settled),
            ),
            Some(DerivedDecl::tracked(Q, |_, _| {
                Ok(DerivedOutput::Inline(vec![Value::UInt(3)]))
            })),
        ];
        let mut builder = members_with_outputs(&[(table, owner)])
            .naming(NamingScheme::new(51))
            .aspect(AspectDecl::field(P, MEMBER, FieldPolicy::Open))
            .aspect(AspectDecl::field(C, table, FieldPolicy::Open))
            .aspect(AspectDecl::field(Q, TEAM, FieldPolicy::Open));
        for index in order {
            builder = builder.derived(decls[index].take().unwrap());
        }
        let db = Race::new(builder.build().unwrap());
        let mut tx = db.begin(&db.genesis, 1);
        let team = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        let member = tx.create_child(MEMBER, team).unwrap();
        tx.put(member, OWNER, vec![Value::Entity(team)]).unwrap();
        let workers = [1usize, 2, 4, 8][i % 4];
        let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
        let mut prepared = Prepared::seal_tx(tx, None, None, policy, db.store.blobs(), &|| {
            Ok(worth_value::Timestamp::UNIX_EPOCH)
        })
        .unwrap();
        let delta = LoggedDelta::prepare(prepared.delta().unwrap().clone()).unwrap();
        let waves = prepared.take_details().0.settlement_waves;
        let witness = schedule(order, true).err().unwrap();
        let answer = (
            name.lock().unwrap().take().unwrap(),
            delta.bytes().to_vec(),
            waves,
            witness,
        );
        assert_eq!(
            baseline.get_or_insert_with(|| answer.clone()),
            &answer,
            "seed {seed}"
        );
    }
}

#[test]
fn a_settled_sibling_does_not_admit_equal_rank_on_a_strict_input() {
    let (aspect, index) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
    let mut builder = members()
        .aspect(aspect)
        .derived(index.footprint(RANK, |_| Ok(worth_value::Footprint::Keys(vec![1]).into())))
        .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open));
    for output in [P, C, Q] {
        builder = builder.aspect(AspectDecl::field(output, MEMBER, FieldPolicy::Open));
    }
    for output in [C, Q] {
        builder = builder.derived(
            DerivedDecl::tracked(output, |_, _| {
                Ok(DerivedOutput::Inline(vec![Value::UInt(1)]))
            })
            .ranked(RANK, OWNER),
        );
    }
    let db = Race::new(
        builder
            .derived(
                DerivedDecl::tracked(P, |r, id| {
                    let _caught = r.produced(id, Q);
                    Ok(DerivedOutput::Inline(vec![Value::UInt(2)]))
                })
                .ranked(RANK, OWNER)
                .observes(Observed::Aspect(C), Reach::Settled)
                .observes(Observed::Aspect(Q), Reach::EarlierRanks),
            )
            .build()
            .unwrap(),
    );
    let mut tx = db.begin(&db.genesis, 1);
    let team = tx
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let id = tx.create_child(MEMBER, team).unwrap();
    tx.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
    tx.put(id, RANK, vec![Value::UInt(0)]).unwrap();
    let refused = Prepared::seal_tx(
        tx,
        None,
        None,
        ExecutionRequestPolicy::Serial,
        db.store.blobs(),
        &|| Ok(worth_value::Timestamp::UNIX_EPOCH),
    );
    assert!(
        matches!(refused, Err(Error::Producer(reason)) if reason.contains("strict predecessor order"))
    );
}

#[test]
fn the_first_cyclic_component_reports_its_shortest_path() {
    let other = SchemaAspectId::new(40);
    for order in [[P, C, Q, other], [other, Q, C, P], [Q, P, other, C]] {
        let mut builder = members();
        for output in order {
            let mut producer = DerivedDecl::tracked(output, |_, _| Ok(DerivedOutput::Absent));
            let writers = if output == P {
                vec![C, Q]
            } else if output == C {
                vec![Q]
            } else if output == Q {
                vec![P]
            } else {
                vec![other]
            };
            for writer in writers {
                producer = producer.observes(Observed::Aspect(writer), Reach::Settled);
            }
            builder = builder
                .aspect(AspectDecl::field(output, TEAM, FieldPolicy::Open))
                .derived(producer);
        }
        let step = |reader, writer| DependencyStep {
            reader,
            writer,
            observed: Observed::Aspect(writer),
            reach: Reach::Settled,
        };
        assert_eq!(
            builder.build().err(),
            Some(Error::ProducerOrder {
                problem: OrderProblem::Cycle,
                path: Box::new([step(P, Q), step(Q, P)]),
            })
        );
    }
}
