//! Rank hides the moved row on both opening heads. Only the local edit
//! makes the producer depend on its position.
use super::*;
use worth_ptree::Aabb;

const SPAN: SchemaAspectId = SchemaAspectId::new(26);
const GRID: SchemaAspectId = SchemaAspectId::new(27);

fn check(builder: SchemaBuilder, aspect: SchemaAspectId, query: IndexQuery, moved: i64) {
    let (projection, index) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
    let select = DerivedDecl::tracked(WINNER, move |reads, subject| {
        if reads.get(subject, TAG)?.is_none() {
            return Ok(DerivedOutput::Absent);
        }
        let team = reads.follow(subject, OWNER, 0)?.unwrap();
        let hits = reads.probe_owned(team, aspect, query.clone())?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(
            hits.first().map_or(0, |id| id.slot()),
        )]))
    });
    let schema = builder
        .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(TAG, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
        .aspect(projection)
        .derived(index)
        .derived(select.ranked(RANK, OWNER, 1).reads_authored_indexes())
        .build()
        .unwrap();
    let db = Race::new(schema);
    let mut seed = db.begin(&db.genesis, 1);
    let team = seed
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let mut member = |rank| {
        let id = seed.create_child(MEMBER, team).unwrap();
        seed.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
        seed.put(id, RANK, vec![Value::UInt(rank)]).unwrap();
        id
    };
    let row = member(20);
    let reader = member(10);
    let other = member(30);
    let near = member(3);
    seed.put(reader, TAG, vec![Value::Bool(true)]).unwrap();
    let position = |tx: &mut Tx, id, x| {
        if aspect == SPAN {
            tx.put(id, SPAN, vec![Value::Int(x), Value::Int(x + 1)])
        } else {
            tx.put(id, SCORE, vec![Value::Int(x)])
        }
        .unwrap();
    };
    position(&mut seed, row, 0);
    let base = db.publish(&db.genesis, &db.seal(seed), 1);
    let answer = |root: &Arc<DbRoot>| db.begin(root, 5).get(reader, WINNER).unwrap().unwrap();
    assert_eq!(answer(&base), [Value::UInt(0)]);

    let mut local = db.begin(&base, 2);
    local.put(row, RANK, vec![Value::UInt(5)]).unwrap();
    let prepared = db.seal(local);
    let selected = [Value::UInt(row.slot())];
    assert_ne!(row.slot(), 0);
    assert_eq!(answer(&db.publish(&base, &prepared, 2)), selected);

    let concurrent = |id, x| {
        let mut tx = db.begin(&base, 3);
        position(&mut tx, id, x);
        let head = db.publish(&base, &db.seal(tx), 2);
        assert_eq!(answer(&head), [Value::UInt(0)]);
        head
    };
    // Landing in the read is harmless above the ceiling, and so is any
    // row below the ceiling that stays outside the read.
    for (id, x) in [(other, 0), (near, moved)] {
        let head = concurrent(id, x);
        assert_eq!(answer(&db.publish(&head, &prepared, 3)), selected);
    }
    let head = concurrent(row, moved);
    let mut serial = db.begin(&head, 4);
    serial.put(row, RANK, vec![Value::UInt(5)]).unwrap();
    assert_eq!(
        answer(&db.publish(&head, &db.seal(serial), 3)),
        [Value::UInt(0)]
    );
    let refusal = prepared
        .admit_on_root(&head, None)
        .err()
        .expect("admitted a stale selection");
    assert!(matches!(
        refusal,
        Error::Conflict(ConflictReason::ReadSetChanged)
    ));
}

#[test]
fn lowered_rank_exposes_a_move_out_of_the_predecessor_gap() {
    check(members(), SCORE, neighbor(true), 5);
}

#[test]
fn lowered_rank_exposes_a_move_out_of_the_successor_gap() {
    check(members(), SCORE, neighbor(false), -5);
}

#[test]
fn lowered_rank_exposes_an_interval_moving_off_the_point() {
    let builder = members()
        .aspect(AspectDecl::fields(SPAN, MEMBER, &[FieldPolicy::Open; 2]))
        .index(IndexDecl::Interval {
            aspect: SPAN,
            low: 0,
            high: 1,
        })
        .partition_index(SPAN, OWNER);
    check(builder, SPAN, IndexQuery::Stab(Value::Int(0)), 5);
}

#[test]
fn lowered_rank_exposes_a_box_moving_out_of_the_query() {
    let grid = AspectDecl::fields(GRID, MEMBER, &[FieldPolicy::Open; 6]).projected_from(
        Box::new([SCORE]),
        Some((3, |value, _| {
            let Value::Int(x) = value else { return None };
            let x = f64::from(i32::try_from(*x).ok()?);
            Some(([x; 3], [x + 1.0; 3]))
        })),
    );
    let project = DerivedDecl::new(GRID, &[SCORE], |_, inputs| {
        let [Some([Value::Int(x)])] = inputs else {
            return Ok(DerivedOutput::Absent);
        };
        Ok(DerivedOutput::Inline(
            [*x, *x, *x, x + 1, x + 1, x + 1].map(Value::Int).to_vec(),
        ))
    });
    let builder = members()
        .aspect(grid)
        .derived(project)
        .index(IndexDecl::Spatial { aspect: GRID })
        .partition_index(GRID, OWNER);
    let area = Aabb::new([0; 3], [1; 3]).unwrap();
    check(
        builder,
        GRID,
        IndexQuery::Overlap(area, ([0.0; 3], [1.0; 3]), Vec::new()),
        5,
    );
}

fn spatial_layout(builder: SchemaBuilder, legacy: bool) -> Schema {
    let grid = AspectDecl::fields(GRID, MEMBER, &[FieldPolicy::Open; 6]).projected_from(
        Box::new([SCORE]),
        Some((3, |v, _| {
            let Value::Int(x) = v else { return None };
            let x = f64::from(i32::try_from(*x).ok()?);
            Some(([x; 3], [x + 1.; 3]))
        })),
    );
    let project = DerivedDecl::new(GRID, &[SCORE], move |_, inputs| {
        let [Some([Value::Int(x)])] = inputs else {
            return Ok(DerivedOutput::Absent);
        };
        let area = if legacy {
            Aabb::new([*x; 3], [x + 1; 3]).unwrap()
        } else {
            let x = f64::from(i32::try_from(*x).unwrap());
            Aabb::quantize([x; 3], [x + 1.; 3]).unwrap()
        };
        Ok(DerivedOutput::Inline(
            area.min()
                .into_iter()
                .chain(area.max())
                .map(Value::Int)
                .collect(),
        ))
    });
    builder
        .aspect(grid)
        .derived(project.reads_authored_indexes())
        .index(IndexDecl::Spatial { aspect: GRID })
        .partition_index(GRID, OWNER)
        .build()
        .unwrap()
}

// Round-trip the same commit pages and derived heads the home manifest links.
fn cold(root: &DbRoot) -> Arc<DbRoot> {
    use worth_relational::{put_heads, put_tree, take_heads, take_tree, Incoming, Outgoing};
    let mut copy = root.clone();
    root.pages
        .flushing(|| {
            let mut out = Outgoing::new(&root.pages);
            let commits = put_tree(&root.graph.by_ordinal, &mut out)?;
            let heads = put_heads(&root.derived.checkpoint_heads(), None, &mut out)?;
            let mut input = Incoming::new(&root.pages, out.into_links());
            copy.graph.by_ordinal = take_tree(commits, &mut input)?;
            copy.derived = take_heads(heads, None, &mut input)?.into();
            input.finish()
        })
        .unwrap();
    Arc::new(copy)
}

#[test]
fn reparented_spatial_posting_survives_checkpoint_and_move_replay_once() {
    fn layout(legacy: bool) -> Schema {
        spatial_layout(
            Schema::builder()
                .table(TEAM)
                .table(MEMBER)
                .relation(RelationDecl::new(VIA, TEAM, MEMBER).laws(&[
                    GraphLaw::Owned,
                    GraphLaw::SamePartition,
                    GraphLaw::Cardinality {
                        max_in: Some(1),
                        max_out: None,
                    },
                ]))
                .aspect(AspectDecl::field(OWNER, MEMBER, FieldPolicy::Open))
                .aspect(AspectDecl::field(SCORE, MEMBER, FieldPolicy::Open)),
            legacy,
        )
    }
    let mut db = Race::new(layout(true));
    db.genesis.pages.activate(&db.store).unwrap();
    let scope = ScopeKey::named("members");
    let mut seed = db.begin(&db.genesis, 1);
    let left = seed.create(TEAM, 0, scope).unwrap();
    let right = seed.create(TEAM, 0, scope).unwrap();
    let row = seed.create(MEMBER, 0, scope).unwrap();
    seed.relate(VIA, left, row).unwrap();
    seed.put(row, OWNER, vec![Value::Entity(left)]).unwrap();
    seed.put(row, SCORE, vec![Value::Int(1)]).unwrap();
    let old = cold(&db.publish(&db.genesis, &db.seal(seed), 1));
    db.schema = layout(false);
    let mut reparent = db.begin(&old, 2);
    reparent.unrelate(VIA, left, row).unwrap();
    reparent.relate(VIA, right, row).unwrap();
    reparent
        .put(row, OWNER, vec![Value::Entity(right)])
        .unwrap();
    let base = cold(&db.publish(&old, &db.seal(reparent), 2));
    let mut edit = db.begin(&base, 3);
    edit.put(row, SCORE, vec![Value::Int(10)]).unwrap();
    let (delta, snapshot) = db.seal(edit).admit_on_root(&base, None).unwrap().unwrap();
    let area = Aabb::quantize([0.; 3], [12.; 3]).unwrap();
    for image in [snapshot, None] {
        let at = LogPosition {
            lsn: 3,
            stamp: Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(3)),
        };
        let head = Arc::new(apply(&base, &db.schema, &delta, at, image).unwrap());
        assert_eq!(db.begin(&head, 4).spatial(GRID, &area).unwrap(), [row]);
    }
}

#[test]
fn moving_class_scope_then_child_box_returns_one_hit_live_and_on_replay() {
    let mut db = Race::new(spatial_layout(members(), true));
    db.genesis.pages.activate(&db.store).unwrap();
    let mut seed = db.begin(&db.genesis, 1);
    let team = seed.create_owner(TEAM, ScopeKey::named("first")).unwrap();
    let row = seed.create_child(MEMBER, team).unwrap();
    seed.put(row, OWNER, vec![Value::Entity(team)]).unwrap();
    seed.put(row, SCORE, vec![Value::Int(1)]).unwrap();
    let old = cold(&db.publish(&db.genesis, &db.seal(seed), 1));
    db.schema = spatial_layout(members(), false);
    let mut relocate = db.begin(&old, 2);
    relocate
        .move_scope(team, ScopeKey::named("second"))
        .unwrap();
    let (scope, image) = db
        .seal(relocate)
        .admit_on_root(&old, None)
        .unwrap()
        .unwrap();
    let at = |lsn| LogPosition {
        lsn,
        stamp: Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(lsn)),
    };
    let live = Arc::new(apply(&old, &db.schema, &scope, at(2), image).unwrap());
    let mut edit = db.begin(&live, 3);
    edit.put(row, SCORE, vec![Value::Int(10)]).unwrap();
    let (delta, snapshot) = db.seal(edit).admit_on_root(&live, None).unwrap().unwrap();
    let replay = Arc::new(apply(&old, &db.schema, &scope, at(2), None).unwrap());
    let area = Aabb::quantize([0.; 3], [12.; 3]).unwrap();
    for (base, image) in [(replay, None), (live, snapshot)] {
        let head = Arc::new(apply(&base, &db.schema, &delta, at(3), image).unwrap());
        assert_eq!(db.begin(&head, 4).spatial(GRID, &area).unwrap(), [row]);
    }
}
