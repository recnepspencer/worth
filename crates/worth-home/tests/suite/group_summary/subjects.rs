//! A contribution is index state. Its source fields define the action subject.
use super::super::fixture::{admit, clock, open, principal, SCOPE};
use super::super::governed::{distinct, review};
use super::{builder, insert, measure, schema, setup, view, MEMO, PRICE, SHEET, SUM};
use worth_authz::Ability;
use worth_relational::{ActionPlan, DerivedDecl, DerivedOutput, Error, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

#[test]
fn action_approval_digest_depends_on_the_subject_and_not_its_index() {
    let digest = |layout: Schema, cents| {
        let home = open(&RamDisk::new(), layout, &clock());
        admit(&home, principal(1), SCOPE, &[Ability::Read]);
        let owner = home
            .act(MAIN, |tx| tx.create_owner(SHEET, SCOPE))
            .unwrap()
            .0;
        let row = home.act(MAIN, |tx| insert(tx, owner, 7, cents)).unwrap().0;
        let plan = ActionPlan::new("bank.reprice", 1, row, [70; 32], review(distinct(1)));
        let pin = view(&home);
        let price = pin.get(row, PRICE).unwrap().unwrap();
        let value = price.field(0).unwrap().value().cloned();
        let case = pin
            .review_case(
                plan,
                &[],
                ("bank.price", 1, &[]),
                (vec![value], vec![Some("price")]),
                (vec![], vec![], None),
            )
            .unwrap();
        (row, case.digest())
    };
    let plain = digest(builder().build().unwrap(), 100);
    let indexed = digest(schema(), 100);
    assert_eq!(plain, indexed);
    let changed = digest(schema(), 99);
    assert_eq!(indexed.0, changed.0);
    assert_ne!(indexed.1, changed.1);
}

#[test]
fn measured_aspects_cannot_be_probed_through_a_precondition_or_a_read() {
    let disk = RamDisk::new();
    let (home, owner) = setup(&disk);
    let row = home.act(MAIN, |tx| insert(tx, owner, 7, 100)).unwrap().0;
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, schema(), &clock());
    let pin = view(&home);
    let loads = home.tree_loads().unwrap();
    assert!(matches!(pin.get(row, SUM), Err(Error::UnknownAspect(SUM))));
    assert_eq!(home.tree_loads().unwrap(), loads);
    for expected in [
        vec![],
        vec![Value::Entity(owner), Value::Int(7), Value::Int(100)],
    ] {
        let result = home.act(MAIN, |tx| {
            tx.expect_cell(row, SUM, expected.clone());
            tx.put(row, PRICE, vec![Value::Int(70)])
        });
        assert!(matches!(result, Err(Error::UnknownAspect(SUM))));
        assert_eq!(view(&home).commit(), pin.commit());
    }
}

#[test]
fn a_producer_cannot_read_the_reserved_contribution() {
    let copy = DerivedDecl::tracked(MEMO, |reads, row| {
        reads.get(row, SUM)?;
        Ok(DerivedOutput::Inline(vec![Value::Int(1)]))
    });
    let schema = builder()
        .derived(copy)
        .reduction(measure("bank.cent"))
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    let owner = home
        .act(MAIN, |tx| tx.create_owner(SHEET, SCOPE))
        .unwrap()
        .0;
    let result = home.act(MAIN, |tx| insert(tx, owner, 7, 100));
    assert!(matches!(
        result,
        Err(Error::ProducerDefect {
            defect: worth_relational::ProducerDefect::Undeclared,
            ..
        })
    ));
}
