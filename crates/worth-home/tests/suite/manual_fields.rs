//! A manual field never merges itself: any change the source brings to it
//! — or only those its predicate names — is a conflict even where the
//! target left the field alone, landed only by an explicit resolution,
//! and by one whose actor holds the field's resolving ability when the
//! schema names one. A branch's own gesture adopts with no escalation.

use worth_authz::{Ability, Error as AuthzError, GrantTarget};
use worth_home::{Home, MergeOptions, ReplayActor};
use worth_id::{BranchId, EntityId};
use worth_relational::{
    BranchPolicyDecl, ConflictKind, Error, ManualField, ManualSides, Resolutions, Side, MAIN,
};
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{principal, SCOPE};
use super::governed::{fork, grant, home, item, schema, ALICE, NAME, POLICY, PRICE, PRICING};

const FEATURE: BranchId = BranchId::new(1);

/// A home whose price merges as `price` says, with one label priced 10 on
/// `MAIN` and a fork `FEATURE` repricing it to `repriced`.
fn repriced(price: ManualField, repriced: i64) -> (Home, EntityId) {
    let home = home(schema(BranchPolicyDecl::new(POLICY), Some(price)));
    let merger = [Ability::Merge, Ability::Enter, Ability::Commit];
    grant(&home, ALICE, &merger, GrantTarget::Branch(MAIN));
    grant(
        &home,
        ALICE,
        &[Ability::Read, Ability::Write],
        GrantTarget::Scope(SCOPE),
    );
    let node = home.act(MAIN, |tx| item(tx, "kept", 10)).unwrap().0;
    assert_eq!(fork(&home), FEATURE);
    reprice(&home, FEATURE, node, repriced);
    (home, node)
}

fn reprice(home: &Home, branch: BranchId, node: EntityId, price: i64) {
    home.act(branch, |tx| tx.put(node, PRICE, vec![Value::Int(price)]))
        .unwrap();
}

fn price(home: &Home, node: EntityId) -> Option<Vec<Value>> {
    home.begin(MAIN, None).unwrap().get(node, PRICE).unwrap()
}

fn conflicts(home: &Home) -> Vec<ConflictKind> {
    let preview = home
        .preview_merge(MAIN, FEATURE, &Resolutions::new(), &unbounded_work())
        .unwrap();
    preview.conflicts.iter().map(|c| c.kind()).collect()
}

/// Merging as Alice, choosing `side` of every previewed conflict.
fn merge_choosing(home: &Home, side: Side) -> Result<(), Error> {
    let preview = home
        .preview_merge(MAIN, FEATURE, &Resolutions::new(), &unbounded_work())
        .unwrap();
    let mut resolutions = Resolutions::new();
    for conflict in &preview.conflicts {
        resolutions.choose(conflict, side);
    }
    let options = MergeOptions {
        resolutions,
        actor: Some(principal(ALICE)),
        ..MergeOptions::default()
    };
    home.merge_branch(MAIN, FEATURE, &options, None).map(drop)
}

/// Escalates only a price cut.
fn cuts() -> ManualField {
    let cut = |sides: ManualSides<'_>| match (sides.ours, sides.theirs) {
        (Some(Value::Int(ours)), Some(Value::Int(theirs))) => theirs < ours,
        _ => true,
    };
    ManualField::new().when(cut)
}

#[test]
fn a_source_change_of_a_manual_field_conflicts_though_the_target_left_it_alone() {
    let (home, node) = repriced(ManualField::new(), 12);
    assert_eq!(conflicts(&home), vec![ConflictKind::Manual]);
    let refused = home.merge_branch(MAIN, FEATURE, &MergeOptions::default(), None);
    assert!(
        matches!(refused, Err(Error::MergeConflicts { conflicts: 1 })),
        "{refused:?}"
    );
    merge_choosing(&home, Side::Source).unwrap();
    assert_eq!(price(&home, node), Some(vec![Value::Int(12)]));
}

#[test]
fn a_manual_escalation_resolved_to_the_target_keeps_the_target_value() {
    let (home, node) = repriced(ManualField::new(), 12);
    merge_choosing(&home, Side::Target).unwrap();
    assert_eq!(price(&home, node), Some(vec![Value::Int(10)]));
}

#[test]
fn a_merge_carrying_a_manual_field_lands_as_a_commit_never_a_fast_forward() {
    let (home, _) = repriced(ManualField::new(), 12);
    let preview = home
        .preview_merge(MAIN, FEATURE, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert!(!preview.fast_forward);
}

#[test]
fn a_change_to_another_field_of_the_row_merges_itself() {
    let (home, node) = repriced(ManualField::new(), 10);
    home.act(FEATURE, |tx| {
        tx.put(node, NAME, vec![Value::text("renamed")])
    })
    .unwrap();
    assert_eq!(conflicts(&home), vec![]);
    home.merge_branch(MAIN, FEATURE, &MergeOptions::default(), None)
        .unwrap();
}

#[test]
fn a_predicate_escalates_only_the_changes_it_names() {
    let (home, node) = repriced(cuts(), 12);
    assert_eq!(conflicts(&home), vec![], "a raise merges itself");
    reprice(&home, FEATURE, node, 8);
    assert_eq!(
        conflicts(&home),
        vec![ConflictKind::Manual],
        "a cut escalates"
    );
    merge_choosing(&home, Side::Source).unwrap();
    assert_eq!(price(&home, node), Some(vec![Value::Int(8)]));
}

#[test]
fn resolving_a_field_naming_an_ability_needs_it_on_the_row() {
    let (home, node) = repriced(ManualField::new().resolved_by(PRICING), 12);
    let refused = merge_choosing(&home, Side::Source);
    assert!(
        matches!(
            &refused,
            Err(Error::Authz(AuthzError::RowsOutOfReach { ability: Ability::Custom(a), .. })) if *a == PRICING
        ),
        "{refused:?}"
    );
    let pricer = [Ability::Read, Ability::Write, Ability::Custom(PRICING)];
    grant(&home, ALICE, &pricer, GrantTarget::Scope(SCOPE));
    merge_choosing(&home, Side::Source).unwrap();
    assert_eq!(price(&home, node), Some(vec![Value::Int(12)]));
}

#[test]
fn adopting_a_branchs_own_gesture_escalates_no_manual_field() {
    let home = home(schema(
        BranchPolicyDecl::new(POLICY),
        Some(ManualField::new()),
    ));
    let node = home.act(MAIN, |tx| item(tx, "kept", 10)).unwrap().0;
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    reprice(&home, gesture, node, 12);
    home.adopt_gesture(gesture, ReplayActor::System, None)
        .unwrap();
    assert_eq!(price(&home, node), Some(vec![Value::Int(12)]));
}
