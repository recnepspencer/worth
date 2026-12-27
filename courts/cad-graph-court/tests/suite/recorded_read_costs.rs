//! Every commit keeps what its evaluations read until a checkpoint. A read
//! costs that record its key and stamp: no room for the wider reads it is
//! not, and none left over from collecting it.
use cad_graph_court::{byte_balance, clock, config, Class, SCOPE};
use worth_authz::{FieldPolicy, RebacPolicy};
use worth_home::Home;
use worth_id::{SchemaAspectId, TableId};
use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, Schema, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

const ITEM: TableId = TableId::new(20);
const OWNED: Class = Class {
    child: ITEM,
    owner: TableId::new(21),
    via: 20,
};
const WEIGHT: SchemaAspectId = SchemaAspectId::new(100);
const NEXT: SchemaAspectId = SchemaAspectId::new(101);
/// Derived for the item that heads a list: how long the list is.
const LENGTH: SchemaAspectId = SchemaAspectId::new(102);

fn schema() -> Schema {
    let schema = Schema::builder()
        .table(ITEM)
        .table(OWNED.owner)
        .aspect(AspectDecl::field(WEIGHT, ITEM, FieldPolicy::Open))
        .aspect(AspectDecl::field(NEXT, ITEM, FieldPolicy::Open))
        .aspect(AspectDecl::field(LENGTH, ITEM, FieldPolicy::Open))
        .policy(OWNED.inherited(RebacPolicy::new()));
    let length = DerivedDecl::tracked(LENGTH, |reads, item| {
        let mut length = 0;
        if reads.get(item, WEIGHT)?.is_some() {
            let mut at = Some(item);
            while let Some(item) = at {
                length += 1;
                at = reads.follow(item, NEXT, 0)?;
            }
        }
        Ok(DerivedOutput::Inline(vec![Value::Int(length)]))
    });
    OWNED.declare(schema).derived(length).build().unwrap()
}

/// Bytes a commit keeps that reads a list of `items` again.
fn kept(items: usize) -> i128 {
    let (home, _) = Home::open(RamMedia::new(&RamDisk::new()), schema(), config(&clock())).unwrap();
    let (head, _) = home
        .act(MAIN, |tx| {
            let list = (0..items)
                .map(|_| OWNED.create(tx, 0, SCOPE))
                .collect::<Result<Vec<_>, _>>()?;
            for pair in list.windows(2) {
                tx.put(pair[0], NEXT, vec![Value::Entity(pair[1])])?;
            }
            tx.put(list[0], WEIGHT, vec![Value::Int(0)])?;
            Ok(list[0])
        })
        .unwrap();
    let before = byte_balance();
    for weight in 1..=4 {
        let edit = home.act(MAIN, |tx| tx.put(head, WEIGHT, vec![Value::Int(weight)]));
        assert_eq!(edit.unwrap().1.derived().evaluated, 1);
    }
    (byte_balance() - before) / 4
}

#[test]
fn a_commit_keeps_a_key_and_a_stamp_for_each_row_its_evaluation_read() {
    let (few, many) = (kept(500), kept(1_500));
    // Each item is a few reads, in the settled record and in the log.
    let each = (many - few) / 1_000;
    assert!((1..=1_000).contains(&each), "{each} bytes for each item");
}
