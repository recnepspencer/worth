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
