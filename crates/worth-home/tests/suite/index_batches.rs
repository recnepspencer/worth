//! Apply the same edits to two homes with stable identities, one aspect
//! at a time versus one commit per batch. Reopen before the next batch.

use worth_authz::{Ability, FieldPolicy, RankedRow};
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId, ScopeKey};
use worth_ptree::Aabb;
use worth_relational::{cluster_of, AspectDecl, Error, IndexDecl, Schema, Tx, MAIN};
use worth_store::RamDisk;
use worth_value::{CanonicalF64, Value};

use super::fixture::{admit, clock, open, principal, BOUNDS, LABEL, NODE, NOTE, READINGS, SCOPE};

const OTHER: ScopeKey = ScopeKey::__from_raw_storage(2);

fn indexed(disk: &RamDisk) -> Home {
    let open_field = FieldPolicy::Open;
    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(BOUNDS, NODE, &[open_field; 6]))
        .aspect(AspectDecl::fields(READINGS, NODE, &[open_field; 2]))
        .aspect(AspectDecl::fields(LABEL, NODE, &[open_field; 2]))
        .aspect(AspectDecl::field(NOTE, NODE, open_field))
        .index(IndexDecl::Spatial { aspect: BOUNDS })
        .index(IndexDecl::Arena { aspect: READINGS })
        .index(IndexDecl::Interval {
            aspect: READINGS,
            low: 0,
            high: 1,
        })
        .index(IndexDecl::Multikey { aspect: LABEL })
        .index(IndexDecl::Text {
            aspect: NOTE,
            field: 0,
        })
        .build()
        .unwrap();
    open(disk, schema, &clock())
}

fn id(slot: u64) -> EntityId {
    EntityId::new(NODE, slot, 0)
}

#[test]
fn one_batch_updates_distant_ordered_roots_across_a_checkpoint_and_tail() {
    let disk = RamDisk::new();
    let mut builder = Schema::builder().table(NODE);
    for i in 1..=1025 {
        let aspect = SchemaAspectId::new(i);
        builder = builder
            .aspect(AspectDecl::field(aspect, NODE, FieldPolicy::Open))
            .index(IndexDecl::Ordered { aspect, field: 0 });
    }
    let schema = builder.build().unwrap();
    let home = open(&disk, schema.clone(), &clock());
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let write = |tx: &mut Tx, i: u32, n| tx.put(id(1), SchemaAspectId::new(i), vec![Value::Int(n)]);
    home.act(MAIN, |tx| {
        tx.insert(id(1), cluster_of(SCOPE), SCOPE)?;
        write(tx, 1, 10)?;
        write(tx, 32, 20)?;
        write(tx, 1025, 30)
    })
    .unwrap();
    home.checkpoint().unwrap();
    home.act(MAIN, |tx| {
        write(tx, 32, 21)?;
        write(tx, 33, 40)?;
        write(tx, 1025, 31)
    })
    .unwrap();
    drop(home);
    let home = open(&disk, schema, &clock());
    let current = home.view(MAIN, reader, None).unwrap();
    home.undo(MAIN, None).unwrap();
    let prior = home.view(MAIN, reader, None).unwrap();
    for (view, values) in [(&prior, [10, 20, 30]), (&current, [10, 21, 31])] {
        for (i, n) in [1, 32, 1025].into_iter().zip(values) {
            let key = Value::Int(n);
            assert_eq!(
                view.ordered(SchemaAspectId::new(i), 0, key.clone()..=key)
                    .unwrap(),
                [id(1)]
            );
        }
    }
    let added = SchemaAspectId::new(33);
    assert!(prior.ordered(added, 0, ..).unwrap().is_empty());
    assert_eq!(current.ordered(added, 0, ..).unwrap(), [id(1)]);
}

fn setup(disk: &RamDisk) -> Home {
    let home = indexed(disk);
    for scope in [SCOPE, OTHER] {
        admit(&home, principal(scope.get()), scope, &[Ability::Read]);
    }
    home.act(MAIN, |tx| {
        for slot in 0..48 {
            let scope = if slot % 2 == 0 { SCOPE } else { OTHER };
            tx.insert(id(slot), cluster_of(scope), scope)?;
        }
        Ok(())
    })
    .unwrap();
    home
}

enum Change {
    Write(EntityId, SchemaAspectId, Vec<Value>),
    Remove(EntityId, SchemaAspectId),
    Move(EntityId, ScopeKey),
}

impl Change {
    fn apply(&self, tx: &mut Tx) -> Result<(), Error> {
        match self {
            Self::Write(entity, aspect, fields) => tx.put(*entity, *aspect, fields.clone()),
            Self::Remove(entity, aspect) => tx.remove(*entity, *aspect),
            Self::Move(entity, scope) => tx.move_scope(*entity, *scope),
        }
    }
}

fn bounds(x: i64, end: i64) -> Vec<Value> {
    [x, 0, 0, end, 1, 1].map(Value::Int).to_vec()
}

fn batch(round: u64) -> Vec<Change> {
    use Change::{Move, Remove, Write};
    let mut seed = 0x51_07_u64 + round;
    let mut changes = Vec::new();
    for slot in 0..48 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let pick = (seed >> 32) % 10;
        let entity = id(slot);
        let x = slot as i64 * 10;
        if round > 0 && pick == 0 {
            for aspect in [BOUNDS, READINGS, LABEL, NOTE] {
                changes.push(Remove(entity, aspect));
            }
            continue;
        }
        if round > 0 && pick < 4 {
            // A cluster move releases and re-inserts the same entity.
            changes.push(Move(entity, if slot % 2 == 0 { OTHER } else { SCOPE }));
        }
        let start = if round > 0 && pick == 4 { x + 4096 } else { x };
        let end = start + if round == 0 || pick == 5 { 2 } else { 8 };
        changes.push(Write(entity, BOUNDS, bounds(start, end)));
        let upper = if round > 0 && pick == 6 {
            start - 1
        } else {
            end
        };
        changes.push(Write(
            entity,
            READINGS,
            vec![Value::Int(start), Value::Int(upper)],
        ));
        let tags = if round > 0 && pick == 7 {
            vec![Value::Float(CanonicalF64::from_f64(1.0).expect("finite fixture")); 2]
        } else {
            vec![Value::Int(pick as i64), Value::Int((slot % 5) as i64)]
        };
        changes.push(Write(entity, LABEL, tags));
        let text = match pick {
            0 => "",
            1..=3 => "alpha beta beta",
            4..=6 => "gamma alpha",
            _ => "beta",
        };
        changes.push(Write(entity, NOTE, vec![Value::text(text)]));
        if pick == 8 {
            changes.push(Write(entity, NOTE, vec![Value::text("gamma gamma")]));
            changes.push(Write(entity, LABEL, vec![Value::Int(8); 2]));
        }
    }
    changes
}

#[derive(Debug, PartialEq)]
struct Answer {
    hits: Vec<Vec<EntityId>>,
    ranks: [Vec<RankedRow>; 2],
    counts: (u64, u64),
}

fn answers(home: &Home) -> [Answer; 2] {
    [SCOPE, OTHER].map(|scope| {
        let view = home.view(MAIN, principal(scope.get()), None).unwrap();
        let mut hits = Vec::new();
        for x in (0..48).map(|slot| slot * 10 + 7).chain([0, 2, 4096, 4220]) {
            hits.push(view.stab(READINGS, &Value::Int(x)).unwrap());
            let area = Aabb::new([x, 0, 0], [x, 1, 1]).unwrap();
            hits.push(view.spatial(BOUNDS, &area).unwrap());
        }
        hits.push(
            view.spatial(BOUNDS, &Aabb::new([0; 3], [5000; 3]).unwrap())
                .unwrap(),
        );
        for key in 0..10 {
            hits.push(view.probe_exact(LABEL, &Value::Int(key)).unwrap());
        }
        let pair = [Value::Int(1), Value::Int(3)];
        hits.push(view.probe_and(LABEL, &pair).unwrap());
        hits.push(view.probe_or(LABEL, &pair).unwrap());
        hits.push(view.probe_range(LABEL, &pair[0], &pair[1]).unwrap());
        let ranks = [&["alpha"][..], &["beta", "gamma"]].map(|query| {
            let ranked = view.rank(NOTE, query, 48).unwrap();
            assert!(ranked.iter().all(|hit| hit.row().scope() == scope));
            ranked
        });
        Answer {
            hits,
            ranks,
            counts: (view.rows_projected(), view.rows_disclosed()),
        }
    })
}

fn apply_to_both(bulk: &Home, single: &Home, changes: &[Change]) {
    for change in changes {
        single.act(MAIN, |tx| change.apply(tx)).unwrap();
    }
    bulk.act(MAIN, |tx| {
        changes.iter().try_for_each(|change| change.apply(tx))
    })
    .unwrap();
}

#[test]
fn seeded_index_batches_match_single_row_commits_and_reopen_cold() {
    let (left, right) = (RamDisk::new(), RamDisk::new());
    let (mut bulk, mut single) = (setup(&left), setup(&right));
    for round in 0..3 {
        apply_to_both(&bulk, &single, &batch(round));
        let expected = answers(&single);
        assert_eq!(answers(&bulk), expected, "round {round}");
        bulk.checkpoint().unwrap();
        single.checkpoint().unwrap();
        drop((bulk, single));
        bulk = indexed(&left);
        single = indexed(&right);
        assert_eq!(answers(&bulk), expected);
        assert_eq!(answers(&single), expected);
    }
}

#[test]
fn arena_batches_match_single_updates_across_emptying_and_refilling_clusters() {
    let (left, right) = (RamDisk::new(), RamDisk::new());
    let (mut bulk, single) = (setup(&left), setup(&right));
    let write = |slot, n| Change::Write(id(slot), READINGS, vec![Value::Int(n), Value::Int(n + 1)]);
    let remove = |slot| Change::Remove(id(slot), READINGS);
    let arenas = |home: &Home| {
        [SCOPE, OTHER].map(|scope| {
            let view = home.view(MAIN, principal(scope.get()), None).unwrap();
            assert!(view.arena(READINGS, 99).unwrap().is_none());
            let arena = view.arena(READINGS, cluster_of(scope)).unwrap().unwrap();
            assert_eq!(arena.width(), 2);
            (arena.entities().to_vec(), arena.values().to_vec())
        })
    };
    for (changes, expected) in [
        (
            vec![write(0, 10), write(1, 20), write(2, 30), write(3, 40)],
            [
                (vec![id(0), id(2)], vec![10, 11, 30, 31]),
                (vec![id(1), id(3)], vec![20, 21, 40, 41]),
            ],
        ),
        (
            vec![remove(0), remove(1), write(2, 50), remove(3)],
            [(vec![id(2)], vec![50, 51]), (vec![], vec![])],
        ),
        (
            vec![remove(2), write(3, 60)],
            [(vec![], vec![]), (vec![id(3)], vec![60, 61])],
        ),
    ] {
        apply_to_both(&bulk, &single, &changes);
        assert_eq!(arenas(&single), expected);
        assert_eq!(arenas(&bulk), expected);
        bulk.checkpoint().unwrap();
        drop(bulk);
        bulk = indexed(&left);
        assert_eq!(arenas(&bulk), arenas(&single));
    }
}

#[test]
fn a_bad_spatial_row_refuses_the_whole_batch() {
    let home = setup(&RamDisk::new());
    home.act(MAIN, |tx| tx.put(id(0), BOUNDS, bounds(0, 5)))
        .unwrap();
    let before = answers(&home);
    let refused = home.act(MAIN, |tx| {
        tx.put(id(0), BOUNDS, bounds(4096, 4100))?;
        tx.put(id(2), BOUNDS, vec![Value::text("bad"); 6])
    });
    assert!(matches!(refused, Err(Error::Schema(_))));
    assert_eq!(answers(&home), before);
}

#[test]
fn changing_only_the_upper_bounds_replaces_both_values_at_the_same_keys() {
    let home = setup(&RamDisk::new());
    for end in [3, 8] {
        home.act(MAIN, |tx| {
            for slot in [0, 2] {
                tx.put(id(slot), READINGS, vec![Value::Int(1), Value::Int(end)])?;
                tx.put(id(slot), BOUNDS, bounds(1, end))?;
            }
            Ok(())
        })
        .unwrap();
    }
    let view = home.view(MAIN, principal(1), None).unwrap();
    assert_eq!(view.stab(READINGS, &Value::Int(8)).unwrap(), [id(0), id(2)]);
    let edge = Aabb::new([8, 0, 0], [8, 1, 1]).unwrap();
    assert_eq!(view.spatial(BOUNDS, &edge).unwrap(), [id(0), id(2)]);
}

#[test]
fn reparenting_a_shared_index_field_retires_one_document_without_allocating_another() {
    use worth_id::HomeId;
    use worth_store::{PageRef, PagedNodeStore, RamMedia, Store, StoreConfig};
    let disk = RamDisk::new();
    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::field(LABEL, NODE, FieldPolicy::Open))
        .aspect(AspectDecl::field(NOTE, NODE, FieldPolicy::Open))
        .index(IndexDecl::Ordered {
            aspect: NOTE,
            field: 0,
        })
        .index(IndexDecl::Multikey { aspect: NOTE })
        .extract(
            NOTE,
            worth_relational::Extractor::new(|input| Ok(input.fields().to_vec())),
        )
        .partition_index(NOTE, LABEL)
        .build()
        .unwrap();
    let home = open(&disk, schema, &clock());
    home.act(MAIN, |tx| {
        for slot in 1..=4 {
            tx.insert(id(slot), cluster_of(SCOPE), SCOPE)?;
        }
        for slot in [3, 4] {
            tx.put(id(slot), LABEL, vec![Value::Entity(id(1))])?;
            tx.put(id(slot), NOTE, vec![Value::text("word")])?;
        }
        Ok(())
    })
    .unwrap();
    home.act(MAIN, |tx| tx.put(id(3), LABEL, vec![Value::Entity(id(2))]))
        .unwrap();
    home.checkpoint().unwrap();
    drop(home);
    // With one row left under the old owner, its number tree must retain
    // NEXT = 2. The new owner assigns document zero to the moved row.
    fn numbers(pages: &PagedNodeStore, page: PageRef, leaves: &mut Vec<(EntityId, u64, u64)>) {
        let bytes = pages.read(page).unwrap();
        // Inline frame + column tag + leaf tag + count, then two (id,u64) entries.
        if bytes.len() == 21 + 48 && bytes[16] == 0 && bytes[45..61] == [255; 16] {
            for entity in [id(3), id(4)] {
                if bytes[21..37] == entity.to_le_bytes() {
                    let read = |at| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
                    leaves.push((entity, read(37), read(61)));
                }
            }
        }
        for child in pages.children(page).unwrap() {
            numbers(pages, child, leaves);
        }
    }
    let (store, recovery) = Store::open(
        RamMedia::new(&disk),
        StoreConfig::new(HomeId::from_bytes([9; 16])),
    )
    .unwrap();
    let mut leaves = Vec::new();
    numbers(store.pages(), recovery.roots()[0], &mut leaves);
    leaves.sort_unstable();
    assert_eq!(leaves, [(id(3), 0, 1), (id(4), 1, 2)]);
}
