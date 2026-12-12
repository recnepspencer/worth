//! An output follows its entity across clusters: moving an entity
//! re-declares its producers at the entity's new placement, so an output
//! read from another entity of its class is read from its producer there,
//! in the same pass, even when no row of the output had been materialized
//! yet.

use worth_authz::{FieldPolicy, RebacPolicy};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, Home, Schema, MAIN};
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
        .derived(DerivedDecl::tracked(COPIED, |reads, entity| {
            let Some(source) = reads.follow(entity, SOURCE, 0)? else {
                return Ok(DerivedOutput::Absent);
            };
            Ok(match reads.get(source, DOUBLED)? {
                Some(fields) => DerivedOutput::Inline(fields.to_vec()),
                None => DerivedOutput::Absent,
            })
        }))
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
    use worth_relational::{CommitOutcome, ConflictReason, Error};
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
        home.commit(switch, None),
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
    ));
    assert_eq!(shown(&home, next, DOUBLED), Some(int(16)));
    for reader in readers {
        assert_eq!(shown(&home, reader, COPIED), Some(int(6)));
    }
}
