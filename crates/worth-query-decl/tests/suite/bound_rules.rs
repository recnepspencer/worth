//! A host-bound rule declares what it reads and how it scopes; only the
//! closure a home binds decides it, and only for the declaration it was
//! made for. Its refusals read exactly as a declared rule's do.

use worth_query_decl::{
    worth_program, BranchAuthorization, ChangedKey, EntityId, Error, KeyChange, RebacPolicy,
    RuleBinding, RuleDecl, Scope, ScopeKey, ScopeRows, ScopeSelect, StoredRow, Value, Violation,
    Watch, WorthBoundChangeRule, WorthBoundInvariant, WorthEntity, WorthInvariant, WorthProgram,
    WorthRule, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "dock.bay")]
pub struct Bay {
    pub code: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "dock.slot", owned_by = Bay, key = position)]
pub struct Slot {
    pub position: u32,
    pub load: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "dock.loose")]
pub struct Loose {
    pub load: u32,
}

const LIMIT: &str = "bay over its limit";

/// The slots of one bay carry at most a limit each home configures.
pub struct BoundLoad;

impl WorthBoundInvariant for BoundLoad {
    const NAME: &'static str = "dock.load";
    type Entity = Slot;

    fn prepare_scope(changed: ChangedKey<'_, Slot>) -> Scope<Slot> {
        Scope::children_of(changed.parent())
    }
}

impl WorthRule for BoundLoad {
    const RULE: RuleDecl = RuleDecl::bound_invariant::<BoundLoad>();
}

/// The same rule with its limit of 10 declared.
pub struct DeclaredLoad;

impl WorthInvariant for DeclaredLoad {
    const NAME: &'static str = "dock.load";
    type Entity = Slot;

    fn prepare_scope(changed: ChangedKey<'_, Slot>) -> Scope<Slot> {
        Scope::children_of(changed.parent())
    }

    fn check(_: &Scope<Slot>, rows: ScopeRows<'_, Slot>) -> Result<(), Violation> {
        over(rows, 10)
    }
}

/// Another bound invariant over the same rows, scoped by row.
pub struct BoundSingle;

impl WorthBoundInvariant for BoundSingle {
    const NAME: &'static str = "dock.single";
    type Entity = Slot;

    fn prepare_scope(changed: ChangedKey<'_, Slot>) -> Scope<Slot> {
        Scope::row(changed.entity())
    }
}

pub struct BoundSlots;

impl WorthBoundChangeRule for BoundSlots {
    const NAME: &'static str = "dock.slots";
    const WATCH: &'static [Watch] = &[Watch::rows::<Slot>()];
}

impl WorthRule for BoundSlots {
    const RULE: RuleDecl = RuleDecl::bound_changes::<BoundSlots>();
}

/// Watches rows the program below does not declare.
pub struct BoundLoose;

impl WorthBoundChangeRule for BoundLoose {
    const NAME: &'static str = "dock.loose_rows";
    const WATCH: &'static [Watch] = &[Watch::rows::<Loose>()];
}

impl WorthRule for BoundLoose {
    const RULE: RuleDecl = RuleDecl::bound_changes::<BoundLoose>();
}

worth_program! {
    pub struct Docks;
    name: "dock.program",
    entities: [Bay, Slot],
    rules: [BoundLoad, BoundSlots],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Strays;
    name: "dock.strays",
    entities: [Bay, Slot],
    rules: [BoundLoose],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn over(rows: ScopeRows<'_, Slot>, limit: u32) -> Result<(), Violation> {
    let mut total = 0;
    for row in rows.iter() {
        total += row.get(Slot::LOAD)?;
    }
    match total > limit {
        true => Err(Violation::new(LIMIT).witness(Slot::LOAD)),
        false => Ok(()),
    }
}

fn loads(limit: u32) -> RuleBinding {
    RuleBinding::invariant::<BoundLoad>(move |_, rows| over(rows, limit))
}

const PARTITION: ScopeKey = ScopeKey::new(1);

fn bay(id: u64) -> EntityId {
    EntityId::new(Bay::ENTITY.table(), id, 0)
}

fn slot(id: u64, load: u32) -> StoredRow {
    let id_row = EntityId::new(Slot::ENTITY.table(), id, 0);
    let values = vec![Some(Value::UInt(id)), Some(Value::UInt(u64::from(load)))];
    StoredRow::new(id_row, PARTITION, values)
}

fn binding_refused(outcome: Result<impl Sized, Error>, rule: &str) {
    match outcome {
        Err(Error::RuleBinding { rule: by, .. }) => assert_eq!(by, rule),
        Err(other) => panic!("expected `{rule}`'s binding to refuse, got {other}"),
        Ok(_) => panic!("expected `{rule}`'s binding to refuse"),
    }
}

#[test]
fn a_bound_invariant_scopes_like_a_declared_one_and_refuses_identically() {
    let change = KeyChange::new(slot(4, 0).entity(), PARTITION).with_parent(bay(2));
    let bound = RuleDecl::of::<BoundLoad>();
    let declared = RuleDecl::of::<DeclaredLoad>();
    assert_eq!(bound.prepare(&change), declared.prepare(&change));
    assert_eq!(bound.prepare(&change), Ok(ScopeSelect::ChildrenOf(bay(2))));
    let scope = ScopeSelect::ChildrenOf(bay(2));
    let heavy = [slot(1, 6), slot(2, 6)];
    let strict = bound.decided_by(Some(loads(10))).unwrap();
    let refused = strict.check(scope, &heavy);
    assert_eq!(refused, declared.check(scope, &heavy));
    assert_eq!(
        refused,
        Err(Error::RuleViolated {
            rule: "dock.load",
            message: format!("{LIMIT} (witnesses: dock.slot.load)"),
        })
    );
    let lenient = bound.decided_by(Some(loads(20))).unwrap();
    assert_eq!(lenient.check(scope, &heavy), Ok(()));
    // Rows are admitted before the binding sees them, as for a declared rule.
    let foreign = [StoredRow::new(bay(9), PARTITION, vec![None])];
    assert_eq!(
        lenient.check(scope, &foreign),
        declared.check(scope, &foreign)
    );
    assert!(lenient.check(scope, &foreign).is_err());
}

#[test]
fn a_host_bound_rule_never_decides_without_its_binding() {
    let bound = RuleDecl::of::<BoundLoad>();
    let scope = ScopeSelect::ChildrenOf(bay(2));
    binding_refused(bound.check(scope, &[slot(1, 1)]), "dock.load");
    binding_refused(bound.decided_by(None), "dock.load");
    binding_refused(RuleDecl::of::<BoundSlots>().decided_by(None), "dock.slots");
}

#[test]
fn a_binding_decides_only_the_declaration_it_was_made_for() {
    let declared = RuleDecl::of::<DeclaredLoad>();
    binding_refused(declared.decided_by(Some(loads(10))), "dock.load");
    assert!(declared.decided_by(None).is_ok());
    let single = RuleDecl::bound_invariant::<BoundSingle>();
    binding_refused(single.decided_by(Some(loads(10))), "dock.single");
    let changes = RuleBinding::changes::<BoundSlots>(|_| Ok(()));
    binding_refused(
        RuleDecl::of::<BoundLoad>().decided_by(Some(changes.clone())),
        "dock.load",
    );
    binding_refused(
        RuleDecl::of::<BoundSlots>().decided_by(Some(loads(10))),
        "dock.slots",
    );
    assert!(RuleDecl::of::<BoundSlots>()
        .decided_by(Some(changes))
        .is_ok());
}

#[test]
fn a_bound_changed_row_rule_decides_net_edits_through_declared_reads_only() {
    let rule = RuleDecl::of::<BoundSlots>();
    let refusing = RuleBinding::changes::<BoundSlots>(|changes| {
        for delta in changes.changed::<Slot>()? {
            if delta.after.is_some_and(|slot| slot.load > 5) {
                return Err(Violation::new("slot too heavy"));
            }
        }
        Ok(())
    });
    let check = rule.decided_by(Some(refusing)).unwrap();
    let lookup = |_| Ok(None);
    let adjacent = |_, _, _| Ok(Vec::new());
    let edit = |load| [(None, Some(slot(1, load)))];
    assert_eq!(
        check.check_changes(&edit(3), &[], &lookup, &adjacent),
        Ok(())
    );
    assert_eq!(
        check.check_changes(&edit(6), &[], &lookup, &adjacent),
        Err(Error::RuleViolated {
            rule: "dock.slots",
            message: "slot too heavy".into(),
        })
    );
    // A discarded read the rule does not declare still refuses the edit.
    let sneaky = RuleBinding::changes::<BoundSlots>(|changes| {
        drop(changes.changed::<Bay>());
        Ok(())
    });
    let check = rule.decided_by(Some(sneaky)).unwrap();
    assert!(matches!(
        check.check_changes(&edit(1), &[], &lookup, &adjacent),
        Err(Error::InvalidDeclaration { item, .. }) if item == "dock.bay"
    ));
}

#[test]
fn a_program_admits_bound_rules_only_over_its_declared_rows() {
    let program = Docks::declaration().unwrap();
    let names: Vec<_> = program.parts().rules.iter().map(RuleDecl::name).collect();
    assert_eq!(names, ["dock.load", "dock.slots"]);
    assert_eq!(program.parts().rules[0].follows(), Vec::new());
    assert!(matches!(
        Strays::declaration(),
        Err(Error::Undeclared { by, missing, .. }) if by == "dock.loose_rows" && missing == "dock.loose"
    ));
}
