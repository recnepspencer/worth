//! Invariants name a scope from typed keys alone; each distinct scope is
//! loaded once and checked, and malformed keys or rows are refused before
//! a rule sees them.

use std::cell::RefCell;

use worth_query_decl::{
    BoundedString, ChangedKey, EntityId, EntityRef, Error, KeyChange, RuleDecl, Scope, ScopeKey,
    ScopeRows, ScopeSelect, StoredRow, Value, ValueError, Violation, WorthEntity, WorthInvariant,
    WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "yard.bay")]
pub struct Bay {
    pub code: BoundedString<8>,
}

#[derive(WorthSchema)]
#[worth(entity = "yard.slot", owned_by = Bay, key = position)]
pub struct Slot {
    pub position: u32,
    pub load: u32,
}

/// The slots of one bay carry at most 10 units together.
pub struct BayLoad;

impl WorthInvariant for BayLoad {
    const NAME: &'static str = "yard.bay_load";
    type Entity = Slot;

    fn prepare_scope(changed: ChangedKey<'_, Slot>) -> Scope<Slot> {
        Scope::children_of(changed.parent())
    }

    fn check(_: &Scope<Slot>, rows: ScopeRows<'_, Slot>) -> Result<(), Violation> {
        let mut total = 0;
        for row in rows.iter() {
            total += row.get(Slot::LOAD)?;
        }
        if total > 10 {
            return Err(Violation::new(format!(
                "bay carries {total} units; the limit is 10"
            )));
        }
        Ok(())
    }
}

/// Bay codes are distinct within a partition.
pub struct DistinctCodes;

impl WorthInvariant for DistinctCodes {
    const NAME: &'static str = "yard.distinct_codes";
    type Entity = Bay;

    fn prepare_scope(changed: ChangedKey<'_, Bay>) -> Scope<Bay> {
        Scope::partition(changed.scope_key())
    }

    fn check(_: &Scope<Bay>, rows: ScopeRows<'_, Bay>) -> Result<(), Violation> {
        let mut codes = rows
            .iter()
            .map(|row| row.get(Bay::CODE))
            .collect::<Result<Vec<_>, _>>()?;
        codes.sort();
        let before = codes.len();
        codes.dedup();
        if codes.len() != before {
            return Err(Violation::new("two bays share a code"));
        }
        Ok(())
    }
}

const PARTITION: ScopeKey = ScopeKey::new(1);

fn bay(slot: u64) -> EntityId {
    EntityId::new(Bay::ENTITY.table(), slot, 0)
}

fn slot(slot: u64) -> EntityId {
    EntityId::new(Slot::ENTITY.table(), slot, 0)
}

fn slot_row(id: u64, load: u32) -> StoredRow {
    StoredRow::new(
        slot(id),
        PARTITION,
        vec![Some(Value::UInt(id)), Some(Value::UInt(u64::from(load)))],
    )
}

#[test]
fn invariant_check_changes_loads_each_distinct_scope_once() {
    let changes: Vec<_> = [(1, 1), (2, 1), (3, 2), (4, 1), (5, 2)]
        .into_iter()
        .map(|(child, parent)| KeyChange::new(slot(child), PARTITION).with_parent(bay(parent)))
        .collect();
    let loads = RefCell::new(Vec::new());
    RuleDecl::of::<BayLoad>()
        .check_changes(&changes, |scope| {
            loads.borrow_mut().push(scope);
            Ok::<_, worth_query_decl::Error>(vec![slot_row(1, 4), slot_row(2, 6)])
        })
        .expect("both bays carry 10 units");
    let first = EntityRef::<Bay>::new(bay(1)).expect("a bay");
    let second = EntityRef::<Bay>::new(bay(2)).expect("a bay");
    let expected = [
        Scope::<Slot>::children_of(first).select(),
        Scope::<Slot>::children_of(second).select(),
    ];
    assert_eq!(loads.into_inner(), expected);
    assert_eq!(expected[0], ScopeSelect::ChildrenOf(bay(1)));
}

#[test]
fn invariant_violations_name_the_rule_and_its_message() {
    let changes = [KeyChange::new(slot(1), PARTITION).with_parent(bay(1))];
    let outcome = RuleDecl::of::<BayLoad>()
        .check_changes(&changes, |_| Ok(vec![slot_row(1, 7), slot_row(2, 7)]));
    match outcome {
        Err(Error::RuleViolated { rule, message }) => {
            assert_eq!(rule, "yard.bay_load");
            assert_eq!(message, "bay carries 14 units; the limit is 10");
        }
        other => panic!("expected the bay load violation, got {other:?}"),
    }
    let code = |text: &str| Some(Value::Text(text.to_owned()));
    let duplicate = vec![
        StoredRow::new(bay(1), PARTITION, vec![code("north")]),
        StoredRow::new(bay(2), PARTITION, vec![code("north")]),
    ];
    let changes = [KeyChange::new(bay(2), PARTITION)];
    let rule = RuleDecl::of::<DistinctCodes>();
    assert_eq!(
        rule.prepare(&changes[0]).expect("an unowned key"),
        ScopeSelect::Partition(PARTITION)
    );
    assert!(matches!(
        rule.check_changes(&changes, |_| Ok(duplicate.clone())),
        Err(Error::RuleViolated {
            rule: "yard.distinct_codes",
            ..
        })
    ));
}

#[test]
fn invariant_changed_keys_refuse_a_missing_misplaced_or_foreign_parent() {
    let rule = RuleDecl::of::<BayLoad>();
    let orphan = KeyChange::new(slot(1), PARTITION);
    assert!(
        matches!(rule.prepare(&orphan), Err(Error::InvalidDeclaration { item, .. }) if item == "yard.slot")
    );
    let foreign_parent = KeyChange::new(slot(1), PARTITION).with_parent(slot(2));
    assert!(matches!(
        rule.prepare(&foreign_parent),
        Err(Error::InvalidDeclaration { .. })
    ));
    let foreign_row = KeyChange::new(bay(1), PARTITION).with_parent(bay(2));
    assert!(matches!(
        rule.prepare(&foreign_row),
        Err(Error::WrongTable {
            entity: "yard.slot",
            ..
        })
    ));
    let parented = KeyChange::new(bay(1), PARTITION).with_parent(bay(2));
    assert!(
        matches!(RuleDecl::of::<DistinctCodes>().prepare(&parented), Err(Error::InvalidDeclaration { item, .. }) if item == "yard.bay")
    );
}

#[test]
fn invariant_scope_rows_refuse_foreign_or_misshapen_rows_and_name_bad_fields() {
    let rule = RuleDecl::of::<BayLoad>();
    let scope = ScopeSelect::ChildrenOf(bay(1));
    let foreign = [StoredRow::new(bay(1), PARTITION, vec![None, None])];
    assert!(matches!(
        rule.check(scope, &foreign),
        Err(Error::WrongTable { .. })
    ));
    let short = [StoredRow::new(
        slot(1),
        PARTITION,
        vec![Some(Value::UInt(1))],
    )];
    assert!(matches!(
        rule.check(scope, &short),
        Err(Error::Value(ValueError::SchemaMismatch { .. }))
    ));
    let mistyped = [StoredRow::new(
        slot(1),
        PARTITION,
        vec![Some(Value::UInt(1)), Some(Value::Bool(true))],
    )];
    match rule.check(scope, &mistyped) {
        Err(Error::RuleViolated { message, .. }) => {
            assert!(message.contains("`load`"), "{message}")
        }
        other => panic!("expected the mistyped `load` field to be named, got {other:?}"),
    }
}

#[test]
fn invariant_checks_refuse_scopes_outside_the_rules_entity() {
    let rule = RuleDecl::of::<BayLoad>();
    let rows = [slot_row(1, 2)];
    assert!(matches!(
        rule.check(ScopeSelect::Row(bay(1)), &rows),
        Err(Error::WrongTable { .. })
    ));
    let foreign_parent = rule.check(ScopeSelect::ChildrenOf(slot(2)), &rows);
    assert!(
        matches!(foreign_parent, Err(Error::InvalidDeclaration { item, .. }) if item == "yard.slot")
    );
    let unowned = RuleDecl::of::<DistinctCodes>().check(ScopeSelect::ChildrenOf(bay(1)), &[]);
    assert!(matches!(unowned, Err(Error::InvalidDeclaration { item, .. }) if item == "yard.bay"));
    assert!(rule.check(ScopeSelect::Row(slot(1)), &rows).is_ok());
    assert!(rule.check(ScopeSelect::ChildrenOf(bay(1)), &rows).is_ok());
}
