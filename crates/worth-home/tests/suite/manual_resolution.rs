//! Who may resolve a manual escalation, and which operations escalate at
//! all. Resolving needs the ability each escalated field names, on the row wherever the target holds it and wherever the source
//! does — a row the source inserted, or moved to another partition, is
//! judged where the source holds it. Only a branch merge escalates: a
//! revert or a cherry-pick of a commit changing a manual field is its
//! actor's own write and lands like any other.

use worth_authz::{Ability, Error as AuthzError, GrantTarget};
use worth_home::{Home, MergeOptions, ReplayActor};
use worth_id::{BranchId, EntityId};
use worth_relational::{BranchPolicyDecl, Error, ManualField, Resolutions, Side, Tx, MAIN};
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{principal, SCOPE};
use super::governed::{
    fork, grant, home, item, schema, schema_with, ALICE, DISCOUNT, HIDDEN, NAME, OVERRIDE, POLICY,
    PRICE, PRICING, TERMS,
};

const FEATURE: BranchId = BranchId::new(1);
const MERGER: &[Ability] = &[Ability::Merge, Ability::Enter, Ability::Commit];
const ROWS: &[Ability] = &[Ability::Read, Ability::Write];

fn policy() -> BranchPolicyDecl {
    BranchPolicyDecl::new(POLICY)
}

/// Alice merges into `MAIN` and reads and writes the suite's partition,
/// holding no domain ability on it.
fn merger(home: &Home) {
    grant(home, ALICE, MERGER, GrantTarget::Branch(MAIN));
    grant(home, ALICE, ROWS, GrantTarget::Scope(SCOPE));
}

/// Merges `FEATURE` as Alice, taking the source's side of every conflict.
fn merge_taking_source(home: &Home) -> Result<(), Error> {
    let preview = home
        .preview_merge(MAIN, FEATURE, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert!(!preview.conflicts.is_empty(), "the merge escalates");
    let mut resolutions = Resolutions::new();
    for conflict in &preview.conflicts {
        resolutions.choose(conflict, Side::Source);
    }
    let options = MergeOptions {
        resolutions,
        actor: Some(principal(ALICE)),
        ..MergeOptions::default()
    };
    home.merge_branch(MAIN, FEATURE, &options, None).map(drop)
}

fn needs(result: Result<(), Error>, ability: worth_authz::AbilityId) {
    assert!(
        matches!(
            &result,
            Err(Error::Authz(AuthzError::RowsOutOfReach { ability: Ability::Custom(a), .. }))
                if *a == ability
        ),
        "{result:?}"
    );
}

fn read(home: &Home, node: EntityId, aspect: worth_id::SchemaAspectId) -> Option<Vec<Value>> {
    home.begin(MAIN, None).unwrap().get(node, aspect).unwrap()
}

#[test]
fn resolving_a_row_the_source_inserted_needs_the_ability_where_the_source_holds_it() {
    let home = home(schema(
        policy(),
        Some(ManualField::new().resolved_by(PRICING)),
    ));
    merger(&home);
    assert_eq!(fork(&home), FEATURE);
    let node = home.act(FEATURE, |tx| item(tx, "new", 5)).unwrap().0;
    needs(merge_taking_source(&home), PRICING);
    let pricer = [Ability::Read, Ability::Write, Ability::Custom(PRICING)];
    grant(&home, ALICE, &pricer, GrantTarget::Scope(SCOPE));
    merge_taking_source(&home).unwrap();
    assert_eq!(read(&home, node, PRICE), Some(vec![Value::Int(5)]));
}

#[test]
fn resolving_a_row_the_source_moved_needs_the_ability_in_its_new_partition_too() {
    let home = home(schema(
        policy(),
        Some(ManualField::new().resolved_by(PRICING)),
    ));
    merger(&home);
    let pricer = [Ability::Read, Ability::Write, Ability::Custom(PRICING)];
    grant(&home, ALICE, &pricer, GrantTarget::Scope(SCOPE));
    grant(&home, ALICE, ROWS, GrantTarget::Scope(HIDDEN));
    let node = home.act(MAIN, |tx| item(tx, "moved", 10)).unwrap().0;
    assert_eq!(fork(&home), FEATURE);
    home.act(FEATURE, |tx| {
        tx.delete(node)?;
        tx.insert(node, 0, HIDDEN)?;
        tx.put(node, NAME, vec![Value::text("moved")])?;
        tx.put(node, PRICE, vec![Value::Int(12)])
    })
    .unwrap();
    needs(merge_taking_source(&home), PRICING);
    grant(&home, ALICE, &pricer, GrantTarget::Scope(HIDDEN));
    merge_taking_source(&home).unwrap();
    assert_eq!(read(&home, node, PRICE), Some(vec![Value::Int(12)]));
}

#[test]
fn resolving_a_merge_needs_the_ability_each_escalated_field_names() {
    let net = ManualField::new().resolved_by(PRICING);
    let discount = ManualField::new().resolved_by(OVERRIDE);
    let home = home(schema_with(policy(), None, &[net, discount]));
    merger(&home);
    let node = home.act(MAIN, |tx| item(tx, "termed", 10)).unwrap().0;
    let terms = |tx: &mut Tx, net, discount| {
        tx.put(node, TERMS, vec![Value::Int(net)])?;
        tx.put(node, DISCOUNT, vec![Value::Int(discount)])
    };
    home.act(MAIN, |tx| terms(tx, 10, 0)).unwrap();
    assert_eq!(fork(&home), FEATURE);
    home.act(FEATURE, |tx| terms(tx, 12, 1)).unwrap();
    let pricer = [Ability::Read, Ability::Write, Ability::Custom(PRICING)];
    grant(&home, ALICE, &pricer, GrantTarget::Scope(SCOPE));
    needs(merge_taking_source(&home), OVERRIDE);
    let both = [pricer.as_slice(), &[Ability::Custom(OVERRIDE)]].concat();
    grant(&home, ALICE, &both, GrantTarget::Scope(SCOPE));
    merge_taking_source(&home).unwrap();
    assert_eq!(read(&home, node, TERMS), Some(vec![Value::Int(12)]));
    assert_eq!(read(&home, node, DISCOUNT), Some(vec![Value::Int(1)]));
}

#[test]
fn reverting_a_commit_that_changed_a_manual_field_escalates_nothing() {
    let home = home(schema(policy(), Some(ManualField::new())));
    let node = home.act(MAIN, |tx| item(tx, "kept", 10)).unwrap().0;
    let (_, repriced) = home
        .act(MAIN, |tx| tx.put(node, PRICE, vec![Value::Int(12)]))
        .unwrap();
    let commit = repriced.commit().expect("the reprice committed");
    home.revert_commit(MAIN, commit, ReplayActor::System, None)
        .unwrap();
    assert_eq!(read(&home, node, PRICE), Some(vec![Value::Int(10)]));
}

#[test]
fn cherry_picking_a_commit_that_changed_a_manual_field_escalates_nothing() {
    let home = home(schema(policy(), Some(ManualField::new())));
    let node = home.act(MAIN, |tx| item(tx, "kept", 10)).unwrap().0;
    assert_eq!(fork(&home), FEATURE);
    let (_, repriced) = home
        .act(FEATURE, |tx| tx.put(node, PRICE, vec![Value::Int(12)]))
        .unwrap();
    let commit = repriced.commit().expect("the reprice committed");
    home.cherry_pick(MAIN, commit, ReplayActor::System, None)
        .unwrap();
    assert_eq!(read(&home, node, PRICE), Some(vec![Value::Int(12)]));
}
