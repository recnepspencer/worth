//! An output follows its entity across clusters: moving an entity
//! re-declares its producers at the entity's new placement, so an output
//! read from another entity of its class is read from its producer there,
//! in the same pass, even when no row of the output had been materialized
//! yet.

use worth_authz::{FieldPolicy, RebacPolicy};
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::classes::Class;
use super::fixture::{clock, open, SCOPE};

const ITEM: TableId = TableId::new(35);
const VALUE: SchemaAspectId = SchemaAspectId::new(1);
/// The item whose `DOUBLED` this one reads.
const SOURCE: SchemaAspectId = SchemaAspectId::new(2);
/// Derived: twice `VALUE`.
const DOUBLED: SchemaAspectId = SchemaAspectId::new(3);
/// Derived: the `DOUBLED` of the `SOURCE` item.
const COPIED: SchemaAspectId = SchemaAspectId::new(4);
/// Items are disclosed with the one owner of their cluster.
const ITEMS: Class = Class {
    child: ITEM,
    owner: TableId::new(38),
    via: 35,
};

fn int(value: i64) -> Vec<Value> {
    vec![Value::Int(value)]
}

fn items() -> Schema {
    let open_field = [FieldPolicy::Open];
    let mut builder = (Schema::builder().table(ITEM).table(ITEMS.owner))
        .policy(ITEMS.inherited(RebacPolicy::new()));
    builder = ITEMS.declare(builder);
    for aspect in [VALUE, SOURCE, DOUBLED, COPIED] {
        builder = builder.aspect(AspectDecl::fields(aspect, ITEM, &open_field));
    }
    builder
        .derived(DerivedDecl::tracked(DOUBLED, |reads, entity| {
            let Some(fields) = reads.get(entity, VALUE)? else {
                return Ok(DerivedOutput::Absent);
            };
            let [Value::Int(value)] = fields.as_ref() else {
                panic!("expected one integer")
            };
            Ok(DerivedOutput::Inline(int(value * 2)))
        }))
        .derived(
            DerivedDecl::tracked(COPIED, |reads, entity| {
                let Some(source) = reads.follow(entity, SOURCE, 0)? else {
                    return Ok(DerivedOutput::Absent);
                };
                Ok(match reads.get(source, DOUBLED)? {
                    Some(fields) => DerivedOutput::Inline(fields.to_vec()),
                    None => DerivedOutput::Absent,
                })
            })
            .observes(
                worth_relational::Observed::Aspect(DOUBLED),
                worth_relational::Reach::Settled,
            ),
        )
        .build()
        .expect("the item schema is valid")
}

fn shown(home: &Home, entity: EntityId, aspect: SchemaAspectId) -> Option<Vec<Value>> {
    home.act(MAIN, |tx| tx.get(entity, aspect))
        .expect("reads")
        .0
        .map(|fields| fields.to_vec())
}

#[test]
fn an_entity_moved_before_its_output_was_materialized_is_produced_at_its_new_cluster() {
    let disk = RamDisk::new();
    let clock = clock();
    // Both producers are installed from genesis. The first VALUE arrives
    // with the move, so neither output has a row at the old placement.
    let (moved, reader) = open(&disk, items(), &clock)
        .act(MAIN, |tx| {
            let moved = ITEMS.create(tx, 0, SCOPE)?;
            let reader = ITEMS.create(tx, 0, SCOPE)?;
            tx.put(reader, SOURCE, vec![Value::Entity(moved)])?;
            Ok((moved, reader))
        })
        .expect("the items commit")
        .0;

    // The class moves whole: its owner and both its items.
    let home = open(&disk, items(), &clock);
    assert_eq!(shown(&home, moved, DOUBLED), None);
    assert_eq!(shown(&home, reader, COPIED), None);
    let owner = ITEMS.owner_of(0);
    let (_, receipt) = home
        .act(MAIN, |tx| {
            for entity in [moved, reader, owner] {
                tx.delete(entity)?;
                tx.insert(entity, 5, SCOPE)?;
            }
            for item in [moved, reader] {
                tx.relate(ITEMS.via, item, owner)?;
            }
            tx.put(reader, SOURCE, vec![Value::Entity(moved)])?;
            tx.put(moved, VALUE, int(4))
        })
        .expect("the move commits");
    assert_eq!(receipt.derived().phases, 1, "{:?}", receipt.derived());
    assert_eq!(shown(&home, moved, DOUBLED), Some(int(8)));
    assert_eq!(
        shown(&home, reader, COPIED),
        Some(int(8)),
        "the reader read the moved output from its producer"
    );

    let (_, edited) = home
        .act(MAIN, |tx| tx.put(moved, VALUE, int(5)))
        .expect("an edit at the new cluster commits");
    assert_eq!(edited.derived().evaluated, 2, "{:?}", edited.derived());
    assert_eq!(shown(&home, reader, COPIED), Some(int(10)));
}

#[test]
fn switching_a_batch_to_another_producer_fences_its_output_even_on_cutoff() {
    use worth_home::CommitOutcome;
    use worth_relational::{ConflictReason, Error};
    let home = open(&RamDisk::new(), items(), &clock());
    let ((next, readers), _) = home
        .act(MAIN, |tx| {
            let prior = ITEMS.create(tx, 0, SCOPE)?;
            let next = ITEMS.create(tx, 0, SCOPE)?;
            for item in [prior, next] {
                tx.put(item, VALUE, int(3))?;
            }
            let readers = [ITEMS.create(tx, 0, SCOPE)?, ITEMS.create(tx, 0, SCOPE)?];
            for reader in readers {
                tx.put(reader, SOURCE, vec![Value::Entity(prior)])?;
            }
            Ok((next, readers))
        })
        .unwrap();
    let mut switch = home.begin(MAIN, None).unwrap();
    for reader in readers {
        switch
            .put(reader, SOURCE, vec![Value::Entity(next)])
            .unwrap();
    }
    // On the old head, switching leaves both values equal. No output
    // writes overlap the winner. Only the new producer read can conflict.
    home.act(MAIN, |tx| tx.put(next, VALUE, int(8))).unwrap();
    assert!(matches!(
        home.commit(switch),
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
    ));
    assert_eq!(shown(&home, next, DOUBLED), Some(int(16)));
    for reader in readers {
        assert_eq!(shown(&home, reader, COPIED), Some(int(6)));
    }
}

#[test]
fn a_cutoff_switch_replaces_the_upstream_edges() {
    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, items(), &clock);
    let ((first, second, reader), _) = home
        .act(MAIN, |tx| {
            let first = ITEMS.create(tx, 0, SCOPE)?;
            let second = ITEMS.create(tx, 0, SCOPE)?;
            let reader = ITEMS.create(tx, 0, SCOPE)?;
            for source in [first, second] {
                tx.put(source, VALUE, int(4))?;
            }
            tx.put(reader, SOURCE, vec![Value::Entity(first)])?;
            Ok((first, second, reader))
        })
        .unwrap();
    let switch =
        |tx: &mut worth_relational::Tx| tx.put(reader, SOURCE, vec![Value::Entity(second)]);
    let (_, receipt) = home.act(MAIN, switch).unwrap();
    assert_eq!(receipt.derived().cut_off, 1);
    let (_, old) = home.act(MAIN, |tx| tx.put(first, VALUE, int(9))).unwrap();
    assert_eq!(old.derived().evaluated, 1);
    assert_eq!(shown(&home, reader, COPIED), Some(int(8)));
    let (_, new) = home.act(MAIN, |tx| tx.put(second, VALUE, int(6))).unwrap();
    assert_eq!(new.derived().evaluated, 2);
    assert_eq!(shown(&home, reader, COPIED), Some(int(12)));
}

const PRICE: SchemaAspectId = SchemaAspectId::new(5);
const COST: SchemaAspectId = SchemaAspectId::new(6);

fn lots() -> Schema {
    let field = [FieldPolicy::Open];
    let builder = Schema::builder()
        .table(ITEM)
        .table(ITEMS.owner)
        .policy(ITEMS.inherited(RebacPolicy::new()));
    ITEMS
        .declare(builder)
        .aspect(AspectDecl::fields(PRICE, ITEMS.owner, &field))
        .aspect(AspectDecl::fields(VALUE, ITEM, &field))
        .aspect(AspectDecl::fields(SOURCE, ITEM, &field))
        .aspect(AspectDecl::fields(COST, ITEM, &field))
        .derived(DerivedDecl::tracked(COST, |reads, lot| {
            let Some(owner) = reads.follow(lot, SOURCE, 0)? else {
                return Ok(DerivedOutput::Absent);
            };
            let price = reads.get(owner, PRICE)?;
            let units = reads.get(lot, VALUE)?;
            match (price.as_deref(), units.as_deref()) {
                (Some([Value::Int(p)]), Some([Value::Int(n)])) if *p >= 0 => {
                    Ok(DerivedOutput::Inline(int(p * n)))
                }
                (Some([Value::Int(_)]), _) => {
                    Err(worth_relational::Unproduced::refused("inactive"))
                }
                _ => Ok(DerivedOutput::Absent),
            }
        }))
        .build()
        .unwrap()
}

fn add_lot(
    tx: &mut worth_relational::Tx,
    cluster: u64,
    units: i64,
) -> Result<EntityId, worth_relational::Error> {
    let lot = ITEMS.create(tx, cluster, SCOPE)?;
    tx.put(lot, SOURCE, vec![Value::Entity(ITEMS.owner_of(cluster))])?;
    tx.put(lot, VALUE, int(units))?;
    Ok(lot)
}

#[test]
fn shared_parent_reads_fence_an_equal_product() {
    use worth_home::CommitOutcome;
    use worth_relational::{ConflictReason, Error};
    let home = open(&RamDisk::new(), lots(), &clock());
    let vendor = ITEMS.owner_of(1);
    let (children, _) = home
        .act(MAIN, |tx| {
            let children = [add_lot(tx, 1, 0)?, add_lot(tx, 1, 0)?];
            tx.put(vendor, PRICE, int(0))?;
            Ok(children)
        })
        .unwrap();
    let mut pending = home.begin(MAIN, None).unwrap();
    for lot in children {
        pending.put(lot, VALUE, int(3)).unwrap();
    }
    // Neither update alone changes any product. Only reading PRICE can
    // reveal that committing both would leave the product stale.
    let (_, winner) = home.act(MAIN, |tx| tx.put(vendor, PRICE, int(7))).unwrap();
    assert_eq!(winner.derived().cut_off, 2);
    assert!(matches!(
        home.commit(pending),
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
    ));
    for lot in children {
        assert_eq!(shown(&home, lot, VALUE), Some(int(0)));
        assert_eq!(shown(&home, lot, COST), Some(int(0)));
    }
}

#[test]
fn reparenting_survives_rollback_replay_checkpoint_and_removal() {
    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, lots(), &clock);
    let first = ITEMS.owner_of(1);
    let second = ITEMS.owner_of(2);
    let (lot, _) = home
        .act(MAIN, |tx| {
            let lot = add_lot(tx, 1, 3)?;
            tx.put(first, PRICE, int(2))?;
            tx.insert(second, 2, SCOPE)?;
            tx.put(second, PRICE, int(-1))?;
            Ok(lot)
        })
        .unwrap();
    let reparent = |tx: &mut worth_relational::Tx| {
        tx.delete(lot)?;
        tx.insert(lot, 2, SCOPE)?;
        ITEMS.adopt(tx, lot, 2, SCOPE)?;
        tx.put(lot, SOURCE, vec![Value::Entity(second)])?;
        tx.put(lot, VALUE, int(3))
    };
    assert!(
        matches!(home.act(MAIN,reparent), Err(worth_relational::Error::Producer(reason)) if reason=="inactive")
    );
    let update = |home: &Home, vendor, price| {
        home.act(MAIN, |tx| tx.put(vendor, PRICE, int(price)))
            .unwrap()
            .1
            .derived()
            .evaluated
    };
    assert_eq!(update(&home, second, 4), 0);
    assert_eq!(update(&home, first, 5), 1);
    assert_eq!(shown(&home, lot, COST), Some(int(15)));
    home.act(MAIN, reparent).unwrap();
    assert_eq!(update(&home, first, 6), 0);
    assert_eq!(shown(&home, lot, COST), Some(int(12)));
    drop(home);

    let home = open(&disk, lots(), &clock);
    assert_eq!(update(&home, second, 7), 1);
    assert_eq!(shown(&home, lot, COST), Some(int(21)));
    let (another, _) = home.act(MAIN, |tx| add_lot(tx, 2, 2)).unwrap();
    for price in 8..=12 {
        assert_eq!(update(&home, second, price), 2);
    }
    home.checkpoint().unwrap();
    drop(home);

    let home = open(&disk, lots(), &clock);
    assert_eq!(update(&home, first, 13), 0);
    assert_eq!(update(&home, second, 14), 2);
    assert_eq!(shown(&home, lot, COST), Some(int(42)));
    assert_eq!(shown(&home, another, COST), Some(int(28)));
    home.act(MAIN, |tx| tx.delete(lot)).unwrap();
    assert_eq!(update(&home, second, 15), 1);
    assert_eq!(shown(&home, another, COST), Some(int(30)));
}
