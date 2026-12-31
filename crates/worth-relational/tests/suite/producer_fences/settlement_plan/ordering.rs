use super::*;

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
                    let key = RawBytes::default();
                    r.emit(table, key.clone(), vec![(owner, vec![Value::Entity(team)])])?;
                    r.emit_birth(table, key, 51, RawBytes::try_new(*b"first").unwrap())?;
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
                    let _caught = r.output(id, Q);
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
    assert_eq!(
        defect(&refused.map(drop).unwrap_err()),
        ProducerDefect::OutOfOrder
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
