//! A reader's disclosed row count moves only with what it observes: a row
//! of an aspect whose every field it may not read counts no more than the
//! row's absence, so setting a sensitive field it never sees (an optional
//! field stored as its own aspect) leaves the count, like the answer, as
//! it was. A reader who reads the field is counted the row.

use worth_authz::{Ability, FieldPolicy};
use worth_id::SchemaAspectId;
use worth_relational::{AspectDecl, IndexDecl, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::fixture::{admit, clock, open, principal, NODE, SCOPE};

/// `[level: Int]`, sensitive, under an ordered index.
const LEVEL: SchemaAspectId = SchemaAspectId::new(1);

/// The entities a reader holding `abilities` finds with a level of at
/// least 5, and the rows it was disclosed finding them, in a world where
/// one node holds a level of 7 when `set`.
fn found(abilities: &[Ability], set: bool) -> (usize, u64) {
    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LEVEL, NODE, &[FieldPolicy::Sensitive]))
        .index(IndexDecl::Ordered {
            aspect: LEVEL,
            field: 0,
        })
        .build()
        .expect("the schema is valid");
    let home = open(&RamDisk::new(), schema, &clock());
    let reader = principal(3);
    admit(&home, reader, SCOPE, abilities);
    home.act(MAIN, |tx| {
        let node = tx.create(NODE, 0, SCOPE)?;
        match set {
            true => tx.put(node, LEVEL, vec![Value::Int(7)]),
            false => Ok(()),
        }
    })
    .unwrap();
    let view = home.view(MAIN, reader, None).unwrap();
    let found = view.ordered(LEVEL, 0, Value::Int(5)..).unwrap();
    (found.len(), view.rows_disclosed())
}

#[test]
fn a_set_field_the_reader_may_not_read_counts_no_disclosed_row() {
    let plain = &[Ability::Read];
    assert_eq!(found(plain, true), found(plain, false));
    assert_eq!(found(plain, true), (0, 0));
    let sensitive = &[Ability::Read, Ability::ReadSensitive];
    assert_eq!(found(sensitive, true), (1, 1), "a reader of the field");
}
