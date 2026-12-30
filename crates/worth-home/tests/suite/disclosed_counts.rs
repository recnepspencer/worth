//! A reader's disclosed row count moves only with what it observes: a row
//! of an aspect whose every field it may not read counts no more than the
//! row's absence, so setting a sensitive field it never sees (an optional
//! field stored as its own aspect) leaves the count, like the answer, as
//! it was. A reader who reads the field is counted the row.

use worth_authz::{Ability, FieldPolicy};
use worth_id::SchemaAspectId;
use worth_relational::{AspectDecl, IndexDecl, Schema, Stop, MAIN};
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

#[test]
fn an_ordered_scan_charges_and_discloses_only_the_rows_it_shows() {
    use std::num::NonZeroU64;
    use std::ops::Bound::Included;
    use worth_exec::{
        issue_root_work, uncancellable_token, ChargedBytes, ExecutionBudget,
        ExecutionRequestPolicy, ExecutionStop,
    };

    use worth_relational::OrderedScan;
    use worth_value::KeyRange;

    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LEVEL, NODE, &[FieldPolicy::Open]))
        .index(IndexDecl::Ordered {
            aspect: LEVEL,
            field: 0,
        })
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    let reader = principal(3);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    home.act(MAIN, |tx| {
        for scope in [SCOPE, worth_id::ScopeKey::__from_raw_storage(2)] {
            let node = tx.create(NODE, 0, scope)?;
            tx.put(node, LEVEL, vec![Value::Int(7)])?;
        }
        Ok(())
    })
    .unwrap();
    let range = (Included(Value::Int(7)), Included(Value::Int(7)));
    let view = home.view(MAIN, reader, None).unwrap();
    let ids = view.ordered(LEVEL, 0, range.clone()).unwrap();
    assert_eq!(
        (ids.len(), view.rows_projected(), view.rows_disclosed()),
        (1, 2, 1)
    );

    let batch = home.view(MAIN, reader, None).unwrap();
    let bytes = ChargedBytes::new(16);
    let budget = ExecutionBudget::bounded(NonZeroU64::MIN, NonZeroU64::new(16).unwrap());
    let work = issue_root_work(
        ExecutionRequestPolicy::Serial,
        budget,
        uncancellable_token(),
    );
    let scan = OrderedScan {
        index: LEVEL,
        ranges: &[KeyRange::of(&range).unwrap()],
        reverse: false,
        after: None,
        limit: None,
        aspects: &[LEVEL],
        bytes,
    };
    let rows = batch
        .scan_ordered(&scan, &work)
        .unwrap()
        .unwrap()
        .into_rows();
    assert_eq!(work.ledger().work_units(), 1);
    assert_eq!(work.ledger().charged_bytes(), bytes);
    let refused = batch
        .scan_fields(NODE, None, &[LEVEL], Some((&work, bytes)))
        .unwrap_err();
    assert_eq!(
        refused.interruption(),
        Some(Stop::Execution(ExecutionStop::BudgetExceeded))
    );
    assert_eq!(
        (rows.len(), batch.rows_projected(), batch.rows_disclosed()),
        (1, 2, 1)
    );
    assert_eq!(rows[0].0.entity(), ids[0]);
}

#[test]
fn a_probe_can_match_an_open_key_without_returning_a_withheld_column() {
    use worth_authz::DisclosedOptional;
    use worth_relational::KeyProbe;
    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(
            LEVEL,
            NODE,
            &[FieldPolicy::Open, FieldPolicy::Sensitive],
        ))
        .index(IndexDecl::Multikey { aspect: LEVEL })
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    let reader = principal(3);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    home.act(MAIN, |tx| {
        for scope in [SCOPE, worth_id::ScopeKey::__from_raw_storage(2)] {
            let node = tx.create(NODE, 0, scope)?;
            tx.put(node, LEVEL, vec![Value::Int(7), Value::Int(9)])?;
        }
        tx.create(NODE, 0, SCOPE)?;
        Ok(())
    })
    .unwrap();
    let view = home.view(MAIN, reader, None).unwrap();
    let rows = view
        .probe_fields(LEVEL, KeyProbe::Exact(&Value::Int(7)), &[LEVEL])
        .unwrap();
    assert_eq!(
        (rows.len(), view.rows_projected(), view.rows_disclosed()),
        (1, 2, 1)
    );
    assert_eq!(rows[0].1, [DisclosedOptional::Withheld]);
    assert!(view
        .probe_fields(LEVEL, KeyProbe::Exact(&Value::Int(9)), &[LEVEL])
        .unwrap()
        .is_empty());
}
