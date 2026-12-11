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

fn int_of(fields: Option<&[Value]>) -> i64 {
    match fields.and_then(|fields| fields.first()) {
        Some(Value::Int(value)) => *value,
        _ => 0,
    }
}

/// The item schema, with its two outputs declared when `derived`.
fn items(derived: bool) -> Schema {
    let open_field = [FieldPolicy::Open];
    let mut builder = (Schema::builder().table(ITEM).table(ITEMS.owner))
        .policy(ITEMS.inherited(RebacPolicy::new()));
    builder = ITEMS.declare(builder);
    for aspect in [VALUE, SOURCE, DOUBLED, COPIED] {
        builder = builder.aspect(AspectDecl::fields(aspect, ITEM, &open_field));
    }
    if derived {
        builder = builder
            .derived(DerivedDecl::tracked(DOUBLED, |reads, entity| {
                let value = int_of(reads.get(entity, VALUE)?.as_deref());
                Ok(DerivedOutput::Inline(int(value * 2)))
            }))
            .derived(DerivedDecl::tracked(COPIED, |reads, entity| {
                let copied = match reads.follow(entity, SOURCE, 0)? {
                    Some(source) => int_of(reads.get(source, DOUBLED)?.as_deref()),
                    None => 0,
                };
                Ok(DerivedOutput::Inline(int(copied)))
            }));
    }
    builder.build().expect("the item schema is valid")
}

fn shown(home: &Home, entity: EntityId, aspect: SchemaAspectId) -> i64 {
    home.act(MAIN, |tx| tx.get(entity, aspect))
        .expect("reads")
        .0
        .map_or(0, |fields| int_of(Some(&fields)))
}

#[test]
fn an_entity_moved_before_its_output_was_materialized_is_produced_at_its_new_cluster() {
    let disk = RamDisk::new();
    let clock = clock();
    // The items exist before their outputs are declared, so no output row
    // has been materialized when the first of them moves.
    let (moved, reader) = open(&disk, items(false), &clock)
        .act(MAIN, |tx| {
            let moved = ITEMS.create(tx, 0, SCOPE)?;
            tx.put(moved, VALUE, int(3))?;
            let reader = ITEMS.create(tx, 0, SCOPE)?;
            tx.put(reader, SOURCE, vec![Value::Entity(moved)])?;
            Ok((moved, reader))
        })
        .expect("the items commit")
        .0;

    // The class moves whole: its owner and both its items.
    let home = open(&disk, items(true), &clock);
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
    assert_eq!(shown(&home, moved, DOUBLED), 8);
    assert_eq!(
        shown(&home, reader, COPIED),
        8,
        "the reader read the moved output from its producer"
    );

    let (_, edited) = home
        .act(MAIN, |tx| tx.put(moved, VALUE, int(5)))
        .expect("an edit at the new cluster commits");
    assert_eq!(edited.derived().evaluated, 2, "{:?}", edited.derived());
    assert_eq!(shown(&home, reader, COPIED), 10);
}
