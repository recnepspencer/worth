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
        .derived(compute.ranked(RANK, OWNER, 0))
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
        assert_eq!(
            (
                report.dag_waves,
                report.dag_nodes_executed,
                report.speculated_attempted
            ),
            (1, 2, 0)
        );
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
            .derived(posting.footprint(RANK, |_| Ok(Footprint::All.into()))),
    )
    .derived(
        root.emits(ITEM)
            .disclosed_emission(ITEM, PARENT)
            .ranked(RANK, OWNER, 0),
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
        Some([5, 5, 5, 6, 6, 6].map(Value::Int).as_slice())
    );
}

#[test]
fn fixed_footprints_require_a_strictly_earlier_source_and_auto_dependencies_cannot_cycle() {
    let scalar = |output| DerivedDecl::tracked(output, |_, _| Ok(DerivedOutput::Absent));
    let source = |d: DerivedDecl, input| d.footprint(input, |_| Ok(Footprint::All.into()));
    let base = || ranked().aspect(AspectDecl::field(TAG, MEMBER, FieldPolicy::Open));
    for at in [0, 1, 2] {
        let schema = base()
            .derived(scalar(WINNER).ranked(RANK, OWNER, at))
            .derived(source(scalar(TAG).ranked(RANK, OWNER, 1), WINNER))
            .build();
        if at == 0 {
            assert!(schema.is_ok());
        } else {
            assert!(matches!(
                schema,
                Err(Error::Schema("fixed stage precedes its writer"))
            ));
        }
    }
    let auto = |out, input| source(scalar(out).ranked_auto(RANK, OWNER, &[], &[]), input);
    for input in [WINNER, TAG] {
        let schema = base()
            .derived(auto(WINNER, input))
            .derived(auto(TAG, WINNER))
            .build();
        assert!(matches!(schema, Err(Error::ProducerStageCycle)));
    }
}
