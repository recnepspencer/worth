//! Invariants name a scope from typed keys alone and check its rows;
//! malformed keys or rows are refused before a rule sees them.

use super::no_lookups;
use worth_query_decl::lowering::{
    ChangedKey, InvariantScope, RuleDecl, Value, ValueError, WorthEntity, WorthInvariant,
};
use worth_query_decl::{
    lowering::ChangedRow, lowering::StoredRow, BoundedString, EntityId, EntityRef, Error, Scope,
    ScopeKey, ScopeRows, Violation, WorthEntity,
};

#[derive(WorthEntity)]
#[worth(name = "yard.bay")]
pub struct Bay {
    pub code: BoundedString<8>,
}

#[derive(WorthEntity)]
#[worth(name = "yard.slot", owned_by = Bay, key = position)]
pub struct Slot {
    pub position: u32,
    pub load: u32,
}

/// The slots of one bay carry at most 10 units together.
pub struct BayLoad;

impl ::worth_query_decl::__macro::WorthDeclaration for BayLoad {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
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

impl ::worth_query_decl::__macro::WorthDeclaration for DistinctCodes {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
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

const PARTITION: ScopeKey = ScopeKey::__from_raw_storage(1);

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
fn invariant_changes_name_the_scope_they_affect() {
    let rule = RuleDecl::of::<BayLoad>();
    let child = ChangedRow::new(slot(4), PARTITION).with_parent(bay(2));
    let second = EntityRef::<Bay>::new(bay(2)).expect("a bay");
    assert_eq!(
        rule.prepare(&child).expect("an owned key"),
        Scope::<Slot>::children_of(second).select()
    );
    assert_eq!(
        Scope::<Slot>::children_of(second).select(),
        InvariantScope::ChildrenOf(bay(2))
    );
    let scope = rule.prepare(&child).expect("an owned key");
    rule.check(scope, &[slot_row(1, 4), slot_row(2, 6)], no_lookups())
        .expect("the bay carries 10 units");
}

#[test]
fn invariant_violations_name_the_rule_and_its_message() {
    let rule = RuleDecl::of::<BayLoad>();
    let change = ChangedRow::new(slot(1), PARTITION).with_parent(bay(1));
    let scope = rule.prepare(&change).expect("an owned key");
    match rule.check(scope, &[slot_row(1, 7), slot_row(2, 7)], no_lookups()) {
        Err(Error::RuleViolated { rule, message }) => {
            assert_eq!(rule, "yard.bay_load");
            assert_eq!(message, "bay carries 14 units; the limit is 10");
        }
        other => panic!("expected the bay load violation, got {other:?}"),
    }
    let code = |text: &str| Some(Value::text(text.to_owned()));
    let duplicate = [
        StoredRow::new(bay(1), PARTITION, vec![code("north")]),
        StoredRow::new(bay(2), PARTITION, vec![code("north")]),
    ];
    let rule = RuleDecl::of::<DistinctCodes>();
    let scope = rule
        .prepare(&ChangedRow::new(bay(2), PARTITION))
        .expect("an unowned key");
    assert_eq!(scope, InvariantScope::Partition(PARTITION));
    assert!(matches!(
        rule.check(scope, &duplicate, no_lookups()),
        Err(Error::RuleViolated {
            rule: "yard.distinct_codes",
            ..
        })
    ));
}

#[test]
fn invariant_changed_keys_refuse_a_missing_misplaced_or_foreign_parent() {
    let rule = RuleDecl::of::<BayLoad>();
    let orphan = ChangedRow::new(slot(1), PARTITION);
    assert!(
        matches!(rule.prepare(&orphan), Err(Error::InvalidDeclaration { item, .. }) if item == "yard.slot")
    );
    let foreign_parent = ChangedRow::new(slot(1), PARTITION).with_parent(slot(2));
    assert!(matches!(
        rule.prepare(&foreign_parent),
        Err(Error::InvalidDeclaration { .. })
    ));
    let foreign_row = ChangedRow::new(bay(1), PARTITION).with_parent(bay(2));
    assert!(matches!(
        rule.prepare(&foreign_row),
        Err(Error::WrongTable {
            entity: "yard.slot",
            ..
        })
    ));
    let parented = ChangedRow::new(bay(1), PARTITION).with_parent(bay(2));
    assert!(
        matches!(RuleDecl::of::<DistinctCodes>().prepare(&parented), Err(Error::InvalidDeclaration { item, .. }) if item == "yard.bay")
    );
}

#[test]
fn invariant_scope_rows_refuse_foreign_or_misshapen_rows_and_name_bad_fields() {
    let rule = RuleDecl::of::<BayLoad>();
    let scope = InvariantScope::ChildrenOf(bay(1));
    let foreign = [StoredRow::new(bay(1), PARTITION, vec![None, None])];
    assert!(matches!(
        rule.check(scope, &foreign, no_lookups()),
        Err(Error::WrongTable { .. })
    ));
    let short = [StoredRow::new(
        slot(1),
        PARTITION,
        vec![Some(Value::UInt(1))],
    )];
    assert!(matches!(
        rule.check(scope, &short, no_lookups()),
        Err(Error::Value(ValueError::SchemaMismatch { .. }))
    ));
    let mistyped = [StoredRow::new(
        slot(1),
        PARTITION,
        vec![Some(Value::UInt(1)), Some(Value::Bool(true))],
    )];
    match rule.check(scope, &mistyped, no_lookups()) {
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
        rule.check(InvariantScope::Row(bay(1)), &rows, no_lookups()),
        Err(Error::WrongTable { .. })
    ));
    let foreign_parent = rule.check(InvariantScope::ChildrenOf(slot(2)), &rows, no_lookups());
    assert!(
        matches!(foreign_parent, Err(Error::InvalidDeclaration { item, .. }) if item == "yard.slot")
    );
    let unowned = RuleDecl::of::<DistinctCodes>().check(
        InvariantScope::ChildrenOf(bay(1)),
        &[],
        no_lookups(),
    );
    assert!(matches!(unowned, Err(Error::InvalidDeclaration { item, .. }) if item == "yard.bay"));
    assert!(rule
        .check(InvariantScope::Row(slot(1)), &rows, no_lookups())
        .is_ok());
    assert!(rule
        .check(InvariantScope::ChildrenOf(bay(1)), &rows, no_lookups())
        .is_ok());
}
