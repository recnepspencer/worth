//! Producers settle the indexed rows themselves here. A concurrent edit
//! of an input reaches the reader only through another producer's output.
use super::*;
use worth_id::EntityId;
use worth_value::InlineBytes;

const PLACED: SchemaAspectId = SchemaAspectId::new(41);
const ITEM: TableId = TableId::new(41);
const ITEM_OWNER: SchemaAspectId = SchemaAspectId::new(42);
const ITEM_AT: SchemaAspectId = SchemaAspectId::new(43);
const MADE: SchemaAspectId = SchemaAspectId::new(44);
const TALLY: TableId = TableId::new(42);
const TALLY_OWNER: SchemaAspectId = SchemaAspectId::new(45);
const TALLY_AT: SchemaAspectId = SchemaAspectId::new(46);

struct World {
    db: Race,
    base: Arc<DbRoot>,
    team: EntityId,
    rows: Vec<EntityId>,
}

/// One member per `(rank, score)`.
fn world(schema: Schema, members: &[(u64, i64)]) -> World {
    let db = Race::new(schema);
    let mut seed = db.begin(&db.genesis, 1);
    let team = seed
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let rows = members
        .iter()
        .map(|&(rank, score)| {
            let id = seed.create_child(MEMBER, team).unwrap();
            seed.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
            seed.put(id, RANK, vec![Value::UInt(rank)]).unwrap();
            seed.put(id, SCORE, vec![Value::Int(score)]).unwrap();
            id
        })
        .collect();
    let base = db.publish(&db.genesis, &db.seal(seed), 1);
    World {
        db,
        base,
        team,
        rows,
    }
}

impl World {
    fn edit(&self, from: &Arc<DbRoot>, (row, field, value): (usize, SchemaAspectId, Value)) -> Tx {
        let mut tx = self.db.begin(from, 3);
        tx.put(self.rows[row], field, vec![value]).unwrap();
        tx
    }

    fn read(&self, root: &Arc<DbRoot>, id: EntityId, field: SchemaAspectId) -> Value {
        let mut tx = self.db.begin(root, 9);
        let cell = tx.get(id, field).unwrap().unwrap();
        cell.to_vec().remove(0)
    }
}

fn ranked_members() -> SchemaBuilder {
    let (projection, index) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
    members()
        .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
        .aspect(projection)
        .derived(index.footprint(RANK, |cell| {
            let [Value::UInt(rank)] = cell else { panic!() };
            Ok(worth_value::Footprint::Keys(vec![*rank]).into())
        }))
}

/// `PLACED` copies `SCORE`, and `WINNER` probes it from the same stage.
fn same_stage() -> Schema {
    let place = DerivedDecl::tracked(PLACED, |reads, id| {
        let score = reads.get(id, SCORE)?;
        Ok(DerivedOutput::Inline(score.unwrap().to_vec()))
    });
    let elect = DerivedDecl::tracked(WINNER, |reads, id| {
        let team = reads.follow(id, OWNER, 0)?.unwrap();
        let hit = reads.probe_owned_first(team, PLACED, neighbor(false))?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(
            hit.map_or(0, |id| id.slot()),
        )]))
    });
    ranked_members()
        .aspect(AspectDecl::field(PLACED, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
        .index(IndexDecl::Ordered {
            aspect: PLACED,
            field: 0,
        })
        .partition_index(PLACED, OWNER)
        .derived(elect.ranked(RANK, OWNER).observes(
            worth_relational::Observed::Index(PLACED),
            worth_relational::Reach::EarlierRanks,
        ))
        .derived(place.ranked(RANK, OWNER))
        .build()
        .unwrap()
}

fn refuses(result: Result<(), Error>) {
    assert!(
        matches!(result, Err(Error::Conflict(ConflictReason::ReadSetChanged))),
        "{result:?}"
    );
}

#[test]
fn a_lowered_rank_fences_the_same_stage_output_it_now_exposes() {
    let w = world(same_stage(), &[(20, 0), (10, 7), (30, 9), (3, -5)]);
    let slot = |row: usize| Value::UInt(w.rows[row].slot());
    assert_ne!(w.rows[0].slot(), 0);
    let winner = |root: &Arc<DbRoot>| w.read(root, w.rows[1], WINNER);
    // Its own output at seven is not a candidate, nor is a later one.
    assert_eq!(winner(&w.base), Value::UInt(0));
    // Rank thirty sees every lower output, and the nearest one wins.
    assert_eq!(w.read(&w.base, w.rows[2], WINNER), slot(0));

    let lower = (0, RANK, Value::UInt(5));
    let prepared = w.db.seal(w.edit(&w.base, lower.clone()));
    assert_eq!(winner(&w.db.publish(&w.base, &prepared, 2)), slot(0));
    let moved = |row, score| {
        let tx = w.edit(&w.base, (row, SCORE, Value::Int(score)));
        w.db.publish(&w.base, &w.db.seal(tx), 2)
    };
    // A later rank, and an earlier one that stays outside the gap, are free.
    for (row, score) in [(2, 0), (3, -6)] {
        let head = moved(row, score);
        assert_eq!(winner(&w.db.publish(&head, &prepared, 3)), slot(0));
    }
    // The exposed row leaves the gap on the receiving head.
    let head = moved(0, -1);
    refuses(prepared.admit_on_root(&head, None).map(drop));
    let retried = w.db.seal(w.edit(&head, lower));
    assert_eq!(winner(&w.db.publish(&head, &retried, 3)), Value::UInt(0));
}

#[test]
fn moving_the_nearest_output_fences_the_lower_rank_output_it_exposes() {
    let w = world(same_stage(), &[(5, 0), (6, 5), (10, -7), (30, 9)]);
    let winner = |root: &Arc<DbRoot>| w.read(root, w.rows[2], WINNER);
    let slot = |row: usize| Value::UInt(w.rows[row].slot());
    assert_ne!(slot(0), slot(1));
    assert_eq!(winner(&w.base), slot(0));
    let leave = (0, SCORE, Value::Int(20));
    let prepared = w.db.seal(w.edit(&w.base, leave.clone()));
    assert_eq!(winner(&w.db.publish(&w.base, &prepared, 2)), slot(1));
    let concurrent = |row, score| {
        let tx = w.edit(&w.base, (row, SCORE, Value::Int(score)));
        let head = w.db.publish(&w.base, &w.db.seal(tx), 2);
        assert_eq!(winner(&head), slot(0));
        head
    };
    // A later rank lands inside the new gap without entering the prefix.
    let head = concurrent(3, 1);
    assert_eq!(winner(&w.db.publish(&head, &prepared, 3)), slot(1));
    // The other row moves past ours, where only the settled probe sees it.
    let head = concurrent(1, 30);
    refuses(prepared.admit_on_root(&head, None).map(drop));
    let retried = w.db.seal(w.edit(&head, leave));
    assert_eq!(winner(&w.db.publish(&head, &retried, 3)), slot(0));
}

/// Every member makes an item at terminal stage zero. At stage one its
/// team, which holds no rank, tallies the nearest item.
fn terminal_stages() -> Schema {
    let make = DerivedDecl::tracked(MADE, |reads, id| {
        let team = reads.follow(id, OWNER, 0)?.unwrap();
        let score = reads.get(id, SCORE)?.unwrap().to_vec();
        let owner = vec![Value::Entity(team)];
        let fields = vec![(ITEM_OWNER, owner), (ITEM_AT, score)];
        reads.emit(ITEM, InlineBytes::default(), fields)?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(1)]))
    });
    let tally = DerivedDecl::tracked(WINNER, |reads, team| {
        let mut at = vec![Value::Int(-1)];
        if let Some(item) = reads.probe_owned_first(team, ITEM_AT, neighbor(false))? {
            at = reads.get(item, ITEM_AT)?.unwrap().to_vec();
        }
        let owner = vec![Value::Entity(team)];
        let fields = vec![(TALLY_OWNER, owner), (TALLY_AT, at.clone())];
        reads.emit(TALLY, InlineBytes::default(), fields)?;
        Ok(DerivedOutput::Inline(at))
    });
    let open = |aspect, table| AspectDecl::field(aspect, table, FieldPolicy::Open);
    let emitted = [(ITEM, ITEM_OWNER, 41), (TALLY, TALLY_OWNER, 42)];
    let vias = emitted.map(|(_, _, via)| via).into_iter().chain([VIA]);
    let policy = vias.fold(RebacPolicy::new(), |policy, via| {
        policy.inherit_through(RelationKind::new(via))
    });
    let classed = |builder: SchemaBuilder, (table, owner, via)| {
        let one = GraphLaw::Cardinality {
            max_out: Some(1),
            max_in: None,
        };
        let edge = RelationDecl::new(via, table, TEAM).laws(&[one, GraphLaw::SamePartition]);
        builder
            .table(table)
            .aspect(open(owner, table))
            .relation(edge)
            .disclosed_with(table, TEAM, via)
    };
    emitted
        .into_iter()
        .fold(ranked_members().policy(policy), classed)
        .aspect(open(MADE, MEMBER))
        .aspect(open(ITEM_AT, ITEM))
        .aspect(open(WINNER, TEAM))
        .aspect(open(TALLY_AT, TALLY))
        .index(IndexDecl::Ordered {
            aspect: ITEM_AT,
            field: 0,
        })
        .partition_index(ITEM_AT, ITEM_OWNER)
        .derived(
            tally
                .emits(TALLY)
                .disclosed_emission(TALLY, TALLY_OWNER)
                .observes(
                    worth_relational::Observed::Index(ITEM_AT),
                    worth_relational::Reach::Settled,
                )
                .reads_indexes(),
        )
        .derived(make.emits(ITEM).disclosed_emission(ITEM, ITEM_OWNER))
        .build()
        .unwrap()
}

#[test]
fn moving_the_nearest_item_fences_the_earlier_stage_row_it_exposes() {
    let w = world(terminal_stages(), &[(1, 0), (2, 5), (3, 9)]);
    let nearest = |root: &Arc<DbRoot>| w.read(root, w.team, WINNER);
    assert_eq!(nearest(&w.base), Value::Int(0));
    let score = |row, at| (row, SCORE, Value::Int(at));
    let prepared = w.db.seal(w.edit(&w.base, score(0, 20)));
    assert_eq!(nearest(&w.db.publish(&w.base, &prepared, 2)), Value::Int(5));
    let concurrent = |row, at| {
        let tx = w.edit(&w.base, score(row, at));
        let head = w.db.publish(&w.base, &w.db.seal(tx), 2);
        assert_eq!(nearest(&head), Value::Int(0));
        head
    };
    // The items this row makes stay beyond the nearest one.
    let head = concurrent(2, 30);
    assert_eq!(nearest(&w.db.publish(&head, &prepared, 3)), Value::Int(5));
    // The team reran on neither of these heads, so only the fence can tell.
    for (row, at, settled) in [(1, 7, 7), (2, 2, 2)] {
        let head = concurrent(row, at);
        refuses(prepared.admit_on_root(&head, None).map(drop));
        let retried = w.db.seal(w.edit(&head, score(0, 20)));
        assert_eq!(
            nearest(&w.db.publish(&head, &retried, 3)),
            Value::Int(settled)
        );
    }
}

#[test]
fn successive_emission_stages_submit_each_reached_reader_only_once() {
    let w = world(terminal_stages(), &[(1, 0), (2, 5), (3, 9)]);
    let mut prepared = w.db.seal(w.edit(&w.base, (0, SCORE, Value::Int(20))));
    let next = w.db.publish(&w.base, &prepared, 2);
    assert_eq!(w.read(&next, w.team, WINNER), Value::Int(5));
    let report = prepared.take_details().0;
    // The edited maker and the team tally are the two reached readers.
    assert_eq!(report.loaded_targets, 2);
    assert_eq!(report.seed_visits, report.loaded_targets);
}
