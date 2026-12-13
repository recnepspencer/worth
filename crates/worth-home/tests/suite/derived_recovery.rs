//! The page and row counters cover the complete edit, including the fence
//! and history publication. The callback count is independent of the graph.
use super::{
    classes::Class,
    fixture::{clock, config, open, SCOPE},
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_authz::{FieldPolicy, RebacPolicy};
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, Error, Schema, WalkDirection, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

const ITEMS: Class = Class {
    owner: TableId::new(61),
    child: TableId::new(62),
    via: 43,
};
const VALUE: SchemaAspectId = SchemaAspectId::new(1);
const LIMITS: SchemaAspectId = SchemaAspectId::new(2);
const TOTAL: SchemaAspectId = SchemaAspectId::new(3);
const OTHER: SchemaAspectId = SchemaAspectId::new(4);
const PICK: SchemaAspectId = SchemaAspectId::new(5);

fn schema(calls: &Arc<AtomicUsize>) -> Schema {
    let calls = calls.clone();
    let open = FieldPolicy::Open;
    let builder = Schema::builder()
        .table(ITEMS.owner)
        .table(ITEMS.child)
        .policy(ITEMS.inherited(RebacPolicy::new()));
    ITEMS
        .declare(builder)
        .aspect(AspectDecl::field(VALUE, ITEMS.owner, open))
        .aspect(AspectDecl::field(OTHER, ITEMS.owner, open))
        .aspect(AspectDecl::field(PICK, ITEMS.owner, open))
        .aspect(AspectDecl::fields(LIMITS, ITEMS.child, &[open; 2]))
        .aspect(AspectDecl::field(TOTAL, ITEMS.owner, open))
        .derived(DerivedDecl::tracked(TOTAL, move |r, id| {
            calls.fetch_add(1, Ordering::SeqCst);
            let input = if r.get(id, PICK)?.is_some() {
                OTHER
            } else {
                VALUE
            };
            let Some(fields) = r.get(id, input)? else {
                return Ok(DerivedOutput::Absent);
            };
            let [Value::Int(value)] = fields.as_ref() else {
                panic!("integer")
            };
            if input == OTHER {
                return Ok(DerivedOutput::Inline(fields.to_vec()));
            }
            let children = r.neighbors(ITEMS.via, WalkDirection::In, id)?;
            let hits = r.stab(id.slot(), LIMITS, (0, 1), &Value::Int(5))?;
            let mut sum = 0;
            r.scan_cluster(id.slot(), LIMITS, |_, fields| {
                if let [Value::Int(low), _] = fields {
                    sum += low;
                }
            })?;
            Ok(DerivedOutput::Inline(vec![Value::Int(
                value + sum + (children.len() + hits.len()) as i64,
            )]))
        }))
        .build()
        .unwrap()
}

fn seed(home: &Home, n: u64) {
    for start in (0..n).step_by(1000) {
        home.act(MAIN, |tx| {
            for cluster in start..(start + 1000).min(n) {
                let id = ITEMS.owner_of(cluster);
                tx.insert(id, cluster, SCOPE)?;
                tx.put(id, VALUE, vec![Value::Int(7)])?;
            }
            Ok(())
        })
        .unwrap();
    }
}

fn total(home: &Home, id: EntityId) -> i64 {
    let v = home
        .begin(MAIN, None)
        .unwrap()
        .get(id, TOTAL)
        .unwrap()
        .unwrap();
    let [Value::Int(n)] = v.as_slice() else {
        panic!("integer total")
    };
    *n
}

mod scale {
    use super::*;
    fn isolated(n: u64) {
        let disk = RamDisk::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let schema = schema(&calls);
        let clock = clock();
        let home = open(&disk, schema.clone(), &clock);
        seed(&home, n);
        let id = ITEMS.owner_of(n / 3);
        home.act(MAIN, |tx| tx.put(id, VALUE, vec![Value::Int(8)]))
            .unwrap();
        home.close().unwrap();
        drop(home);
        calls.store(0, Ordering::SeqCst);
        let home = open(&disk, schema, &clock);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        let pages = home.tree_loads().unwrap();
        let rows = home.decoded_rows().unwrap();
        let other = ITEMS.owner_of(n * 2 / 3);
        let (_, receipt) = home
            .act(MAIN, |tx| tx.put(other, VALUE, vec![Value::Int(9)]))
            .unwrap();
        let pages = home.tree_loads().unwrap() - pages;
        let rows = home.decoded_rows().unwrap() - rows;
        assert_eq!(receipt.derived().evaluated, 1);
        assert_eq!(receipt.derived().loaded_targets, 1);
        assert_eq!(calls.swap(0, Ordering::SeqCst), 1);
        assert_eq!(total(&home, other), 9);
        assert!(pages > 0 && pages <= 32 * u64::from(n.ilog2() + 1));
        assert!(rows > 0 && rows <= 1024);
        for (undo, expected) in [
            (true, (8, 7)),
            (true, (7, 7)),
            (false, (8, 7)),
            (false, (8, 9)),
        ] {
            let moved = if undo {
                home.undo(MAIN, None)
            } else {
                home.redo(MAIN, None)
            }
            .unwrap();
            assert_eq!(moved.derived().evaluated, 0);
            assert_eq!(calls.load(Ordering::SeqCst), 0);
            assert_eq!((total(&home, id), total(&home, other)), expected);
        }
        let (_, next) = home
            .act(MAIN, |tx| tx.put(id, VALUE, vec![Value::Int(10)]))
            .unwrap();
        assert_eq!(
            (next.derived().evaluated, next.derived().loaded_targets),
            (1, 1)
        );
        assert_eq!(total(&home, id), 10);
    }

    #[test]
    fn one_edit_loads_one_of_thousand() {
        isolated(1_000);
    }
    #[test]
    fn one_edit_loads_one_of_four_thousand() {
        isolated(4_000);
    }
    #[test]
    fn one_edit_loads_one_of_sixteen_thousand() {
        isolated(16_000);
    }
    #[test]
    fn one_edit_loads_one_of_sixty_four_thousand() {
        isolated(64_000);
    }
}

#[test]
fn crash_recovers_a_cutoff_switch_and_empty_predicates() {
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let schema = schema(&calls);
    let clock = clock();
    let home = open(&disk, schema.clone(), &clock);
    seed(&home, 100);
    let id = ITEMS.owner_of(37);
    home.act(MAIN, |tx| tx.put(id, OTHER, vec![Value::Int(7)]))
        .unwrap();
    home.checkpoint().unwrap();
    let (_, switched) = home
        .act(MAIN, |tx| tx.put(id, PICK, vec![Value::Bool(true)]))
        .unwrap();
    assert_eq!(switched.derived().cut_off, 1);
    disk.crash();
    drop(home);
    calls.store(0, Ordering::SeqCst);
    let home = open(&disk, schema, &clock);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let (_, old) = home
        .act(MAIN, |tx| tx.put(id, VALUE, vec![Value::Int(21)]))
        .unwrap();
    assert_eq!(
        (old.derived().evaluated, old.derived().loaded_targets),
        (0, 0)
    );
    let (_, new) = home
        .act(MAIN, |tx| tx.put(id, OTHER, vec![Value::Int(11)]))
        .unwrap();
    assert_eq!(
        (new.derived().evaluated, new.derived().loaded_targets),
        (1, 1)
    );
    assert_eq!(total(&home, id), 11);
    // Move back to the branch that actually observes the cluster. A
    // cluster summary includes writes to every aspect, even VALUE.
    home.act(MAIN, |tx| {
        tx.remove(id, PICK)?;
        tx.put(id, VALUE, vec![Value::Int(11)])
    })
    .unwrap();
    home.checkpoint().unwrap();
    let (item, added) = home
        .act(MAIN, |tx| {
            let item = ITEMS.create(tx, 37, SCOPE)?;
            tx.put(item, LIMITS, vec![Value::Int(3), Value::Int(9)])?;
            Ok(item)
        })
        .unwrap();
    assert_eq!(added.derived().loaded_targets, 1);
    assert_eq!(total(&home, id), 16);
    home.act(MAIN, |tx| {
        tx.put(item, LIMITS, vec![Value::Int(3), Value::Int(4)])
    })
    .unwrap();
    assert_eq!(total(&home, id), 15);
}

#[test]
fn changed_layout_and_corrupted_target_leaf_are_refused() {
    corrupt_derived_page(1);
}

#[test]
fn corrupted_reverse_postings_refuse_the_edit() {
    corrupt_derived_page(3);
}

// Manifest links end with the reverse index, producer index and records.
fn corrupt_derived_page(from_end: usize) {
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let schema = schema(&calls);
    let clock = clock();
    let home = open(&disk, schema.clone(), &clock);
    seed(&home, 20);
    home.close().unwrap();
    drop(home);
    let wrong = Schema::builder().table(ITEMS.owner).build().unwrap();
    assert!(matches!(
        Home::open(RamMedia::new(&disk), wrong, config(&clock)),
        Err(Error::Schema(_))
    ));
    let cfg = worth_store::StoreConfig::new(worth_id::HomeId::from_bytes([9; 16]));
    let (store, recovery) = worth_store::Store::open(RamMedia::new(&disk), cfg).unwrap();
    let root = recovery.roots()[0];
    let pages = store.pages();
    let body = pages.read(root).unwrap();
    let mut links = pages.children(root).unwrap();
    let at = links.len() - from_end;
    links[at] = pages.write(&[0, 1, 2], &[]).unwrap();
    let damaged = pages.write(&body, &links).unwrap();
    store.checkpoint(&[damaged], store.last_lsn()).unwrap();
    drop(store);
    let home = open(&disk, schema, &clock);
    let before = home.branch(MAIN).unwrap().head();
    let edit = home.act(MAIN, |tx| {
        tx.put(ITEMS.owner_of(1), VALUE, vec![Value::Int(17)])
    });
    assert!(matches!(edit, Err(Error::Corrupt(_))), "{edit:?}");
    assert_eq!(home.branch(MAIN).unwrap().head(), before);
}

#[test]
fn a_new_upstream_survives_cutoff_crash_and_forked_history() {
    use worth_home::ForkNote;
    use worth_relational::DurabilityPolicy;
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    let builder = Schema::builder()
        .table(ITEMS.owner)
        .table(ITEMS.child)
        .policy(ITEMS.inherited(RebacPolicy::new()));
    let mut builder = ITEMS.declare(builder);
    for field in [VALUE, PICK, TOTAL] {
        builder = builder.aspect(AspectDecl::field(field, ITEMS.child, FieldPolicy::Open));
    }
    let schema = builder
        .derived(DerivedDecl::tracked(TOTAL, move |r, id| {
            observed.fetch_add(1, Ordering::SeqCst);
            let cell = match r.follow(id, PICK, 0)? {
                Some(other) => r.get(other, TOTAL)?,
                None => r.get(id, VALUE)?,
            };
            Ok(cell.map_or(DerivedOutput::Absent, |v| DerivedOutput::Inline(v.to_vec())))
        }))
        .build()
        .unwrap();
    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, schema.clone(), &clock);
    let ((old, new, reader), _) = home
        .act(MAIN, |tx| {
            let old = ITEMS.create(tx, 1, SCOPE)?;
            let new = ITEMS.create(tx, 1, SCOPE)?;
            let reader = ITEMS.create(tx, 1, SCOPE)?;
            for item in [old, new] {
                tx.put(item, VALUE, vec![Value::Int(3)])?;
            }
            for _ in 0..10 {
                ITEMS.create(tx, 1, SCOPE)?;
            }
            tx.put(reader, PICK, vec![Value::Entity(old)])?;
            Ok((old, new, reader))
        })
        .unwrap();
    home.checkpoint().unwrap();
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let (_, switched) = home
        .act(MAIN, |tx| tx.put(reader, PICK, vec![Value::Entity(new)]))
        .unwrap();
    assert_eq!(switched.derived().loaded_targets, 3);
    assert!(switched.derived().cut_off > 0);
    disk.crash();
    drop(home);
    calls.store(0, Ordering::SeqCst);
    let home = open(&disk, schema.clone(), &clock);
    home.undo(MAIN, None).unwrap();
    home.close().unwrap();
    drop(home);
    let home = open(&disk, schema, &clock);
    home.redo(MAIN, None).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    for (branch, source, expected) in [
        (MAIN, old, 1),
        (fork, new, 1),
        (MAIN, new, 2),
        (fork, old, 2),
    ] {
        let (_, result) = home
            .act(branch, |tx| tx.put(source, VALUE, vec![Value::Int(5)]))
            .unwrap();
        assert_eq!(result.derived().evaluated, expected);
        let shown = home
            .begin(branch, None)
            .unwrap()
            .get(reader, TOTAL)
            .unwrap()
            .unwrap();
        assert_eq!(shown, vec![Value::Int(if expected == 1 { 3 } else { 5 })]);
    }
}

#[test]
fn heads_with_row_postings_retain_their_original_checkpoint_layout() {
    use worth_relational::HeadWire;
    use worth_value::{decode_admitted, encode_column, DecodeBudget, WorthBinaryValue};

    // The B3 header precedes exactly two posting trees (no row reads,
    // nine output owners), followed immediately by the target tree.
    let owners = Some((9_u64, 9_u64));
    let targets = Some((9_u64, ((0_u128, 0_u128), (0_u64, false))));
    for flags in [1_u8, 3, 4, 6] {
        let header = (1_u64, ([7_u8; 32], (worth_id::Stamp::ZERO, flags)));
        let trees = ((None::<u64>, owners), targets);
        let mut bytes = encode_column(&(header, trees)).unwrap().into_vec();
        bytes[..8].copy_from_slice(&HeadWire::FINGERPRINT.wire_tag().to_le_bytes());
        let head = decode_admitted::<HeadWire>(&bytes, DecodeBudget::STORED);
        if flags & 4 == 0 {
            assert_eq!(encode_column(&head.unwrap()).unwrap().as_bytes(), bytes);
        } else {
            // A watch tree cannot occur on an inline head.
            assert!(matches!(head, Err(worth_value::Error::OutOfRange { .. })));
        }
    }
}
