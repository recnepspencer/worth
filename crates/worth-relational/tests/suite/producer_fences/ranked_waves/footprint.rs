use super::*;
use worth_value::Footprint;

#[test]
fn an_authored_index_waits_for_the_ranked_scalar_without_bypassing_the_frontier() {
    let (field, posting) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
    let index =
        AspectDecl::field(TAG, MEMBER, FieldPolicy::Open).projected_from(Box::new([WINNER]), None);
    let fixed = DerivedDecl::new(TAG, &[WINNER], |_, inputs| {
        let [Some([Value::Int(n)])] = inputs else {
            return Ok(DerivedOutput::Absent);
        };
        Ok(DerivedOutput::Inline(vec![Value::Int(n + 1)]))
    });
    let compute = DerivedDecl::tracked(WINNER, |r, id| {
        let score = r.get(id, SCORE)?.unwrap();
        Ok(DerivedOutput::Inline(score.to_vec()))
    });
    let schema = members()
        .aspect(field)
        .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
        .aspect(index)
        .derived(posting.footprint(RANK, |cell| {
            let [Value::UInt(rank)] = cell else { panic!() };
            Ok(Footprint::Keys(vec![*rank]).into())
        }))
        .derived(compute.ranked(RANK, OWNER))
        .derived(fixed)
        .index(IndexDecl::Ordered {
            aspect: TAG,
            field: 0,
        })
        .partition_index(TAG, OWNER)
        .build()
        .unwrap();
    let mut twins = Twins::new(schema);
    let (a, b) = twins.commit(|tx| {
        let team = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        (insert(tx, team, 1, 5), insert(tx, team, 2, 7))
    });
    for report in twins.reports {
        assert_eq!((report.dag_waves, report.dag_nodes_executed), (1, 2));
    }
    let mut tx = twins.db.begin(&twins.roots[1], 2);
    for (id, expected) in [(a, 6), (b, 8)] {
        assert_eq!(
            tx.get(id, TAG).unwrap().as_deref(),
            Some([Value::Int(expected)].as_slice())
        );
    }
}

#[test]
fn an_emitted_spatial_projection_can_wait_for_the_childs_derived_position() {
    let (field, posting) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
    let root = DerivedDecl::tracked(WINNER, |reads, id| {
        let owner = reads.follow(id, OWNER, 0)?.unwrap();
        let score = reads.get(id, SCORE)?.unwrap();
        let [Value::Int(x)] = *score else { panic!() };
        reads.emit(
            ITEM,
            InlineBytes::default(),
            vec![
                (PARENT, vec![Value::Entity(owner)]),
                (SPAN, vec![Value::Int(x), Value::Int(x + 1)]),
            ],
        )?;
        Ok(DerivedOutput::Inline(vec![Value::Int(x)]))
    });
    let captured = Arc::new(Mutex::new(None));
    let ids = captured.clone();
    let child = DerivedDecl::tracked(POSITION, move |reads, id| {
        *ids.lock().unwrap() = Some(id);
        let span = reads.get(id, SPAN)?.unwrap();
        let [Value::Int(left), Value::Int(right)] = *span else {
            panic!()
        };
        Ok(DerivedOutput::Inline(vec![Value::Int(left + right)]))
    });
    // GRID is a fixed projection of POSITION. Both become marked at
    // emission, before POSITION has a value in the produced-key graph.
    let schema = indexed_items(
        members()
            .table(ITEM)
            .aspect(field)
            .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
            .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
            .derived(posting),
    )
    .derived(
        root.global_barrier("all child spans contribute to the spatial projection")
            .emits(ITEM)
            .disclosed_emission(ITEM, PARENT)
            .ranked(RANK, OWNER),
    )
    .derived(child)
    .build()
    .unwrap();
    let mut twins = Twins::new(schema);
    twins.commit(|tx| {
        let team = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        insert(tx, team, 1, 2)
    });
    for report in twins.reports {
        assert_eq!((report.dag_waves, report.dag_nodes_executed), (1, 1));
    }
    let mut tx = twins.db.begin(&twins.roots[1], 2);
    let item = captured.lock().unwrap().unwrap();
    assert_eq!(
        tx.get(item, GRID).unwrap().as_deref(),
        Some(unit_cube(5).1.as_slice())
    );
}

#[test]
fn a_stage_projection_orders_its_source_and_refuses_cycles() {
    let scalar = |output| DerivedDecl::tracked(output, |_, _| Ok(DerivedOutput::Absent));
    let source = |d: DerivedDecl, input| d.footprint(input, |_| Ok(Footprint::Keys(vec![]).into()));
    let base = || ranked().aspect(AspectDecl::field(TAG, MEMBER, FieldPolicy::Open));
    let schema = base()
        .derived(scalar(WINNER).ranked(RANK, OWNER))
        .derived(source(scalar(TAG).ranked(RANK, OWNER), WINNER))
        .build();
    assert!(schema.is_ok());
    let auto = |out, input| source(scalar(out).ranked(RANK, OWNER), input);
    for input in [WINNER, TAG] {
        let schema = base()
            .derived(auto(WINNER, input))
            .derived(auto(TAG, WINNER))
            .build();
        assert!(matches!(
            schema,
            Err(Error::ProducerOrder {
                problem: worth_relational::OrderProblem::Cycle,
                ..
            })
        ));
    }
}

#[test]
fn admission_matches_the_verified_contracts() {
    let vector = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/lean/relational/FootprintDag.lean"
    ))
    .split_once("def admissionVector : List Nat := [")
    .unwrap()
    .1
    .split_once(']')
    .unwrap()
    .0;
    let expected: Vec<u64> = vector
        .split(',')
        .map(|n| n.trim().parse().unwrap())
        .collect();
    let mut actual = Vec::new();
    for (root, projection, barrier) in [
        (false, false, false),
        (true, false, false),
        (true, true, false),
        (false, false, true),
        (true, false, true),
    ] {
        let (field, mut posting) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
        if root {
            posting = posting.footprint(RANK, |cell| {
                let [Value::UInt(rank)] = cell else { panic!() };
                Ok(Footprint::Keys(vec![*rank]).into())
            });
        }
        let mut builder = members()
            .aspect(field)
            .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
            .aspect(AspectDecl::field(TAG, MEMBER, FieldPolicy::Open))
            .derived(posting);
        let scalar = |out| {
            DerivedDecl::tracked(out, |r, id| {
                Ok(DerivedOutput::Inline(r.get(id, SCORE)?.unwrap().to_vec()))
            })
            .ranked(RANK, OWNER)
        };
        let mut target = scalar(TAG);
        if projection {
            builder = builder
                .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
                .derived(scalar(WINNER));
            target = target.footprint(WINNER, |cell| {
                let [Value::Int(score)] = cell else {
                    return Ok(Footprint::Keys(vec![]).into());
                };
                Ok(Footprint::Keys(vec![*score as u64]).into())
            });
        } else if barrier {
            target = target.global_barrier("must inspect whole partition");
        }
        let schema = match builder.derived(target).build() {
            Err(Error::MissingRankedFootprint {
                output: TAG,
                root: MEMBER,
            }) => {
                actual.push(0);
                continue;
            }
            result => result.unwrap(),
        };
        let bound = schema.derived().iter().find(|d| d.output() == TAG).unwrap();
        let kind = if bound.is_global_barrier() {
            3
        } else if bound.footprint_binding().is_some() {
            2
        } else {
            1
        };
        let mut twins = Twins::new(schema);
        twins.commit(|tx| {
            let team = tx
                .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
                .unwrap();
            insert(tx, team, 1, 5);
            insert(tx, team, 2, 7);
        });
        for report in twins.reports {
            assert_eq!(report.dag_waves, if kind == 1 { 1 } else { 2 });
        }
        actual.push(kind);
    }
    assert_eq!(actual, expected);
}
