//! What a merge records as standing behind it, and who may stand there.
//! A bypassed quorum records no approver; a named approver is recorded
//! only after reading what the merge carries at both branches; a counted
//! approver reads it at the source too, entering it; and a replayed merge
//! commit keeps every author of what it brought in.

use worth_authz::{
    Ability, BranchProtection, Bypass, DisclosedField, Error as AuthzError, GateId, Grant,
    GrantTarget, Rights,
};
use worth_home::{Home, MergeOptions, ReplayActor, ReplayAs};
use worth_id::{BranchId, EntityId, TableId};
use worth_relational::{BranchPolicyDecl, Error, Sharing, MAIN};
use worth_value::Value;

use super::fixture::{principal, SCOPE};
use super::governed::{
    act_as, as_principal, distinct, fork, govern_merges, grant, home, item, newest, plan, review,
    schema, ALICE, BOB, CAROL, DAVE, OVERRIDE, POLICY, REVIEW,
};

const FEATURE: BranchId = BranchId::new(1);
const ROWS: &[Ability] = &[Ability::Read, Ability::Write];
const WRITER: &[Ability] = &[Ability::Enter, Ability::Commit];
const MERGER: &[Ability] = &[Ability::Enter, Ability::Commit, Ability::Merge];

/// Alice writes `FEATURE` and merges it into `MAIN`; Bob, Carol and Dave
/// read the partition and approve on `MAIN`. Who enters `FEATURE` is each
/// test's own.
fn world(home: &Home) {
    grant(home, ALICE, MERGER, GrantTarget::Branch(MAIN));
    grant(home, ALICE, ROWS, GrantTarget::Scope(SCOPE));
    for approver in [BOB, CAROL, DAVE] {
        grant(
            home,
            approver,
            &[Ability::Approve],
            GrantTarget::Branch(MAIN),
        );
        grant(home, approver, &[Ability::Read], GrantTarget::Scope(SCOPE));
    }
    assert_eq!(fork(home), FEATURE);
    act_as(home, (FEATURE, ALICE), |tx| item(tx, "good", 1).map(drop)).unwrap();
}

/// A home whose `MAIN` demands two approvers, bypassable as `bypass` says,
/// and `forks` branches of it taken before it was governed.
fn reviewed_with(bypass: Bypass, forks: usize) -> (Home, Vec<BranchId>) {
    let rule = review(distinct(2)).bypassable_by(bypass);
    let home = home(schema(BranchPolicyDecl::new(POLICY).approval(rule), None));
    world(&home);
    let forks = (0..forks).map(|_| fork(&home)).collect();
    govern_merges(&home, MAIN);
    (home, forks)
}

fn reviewed(bypass: Bypass) -> Home {
    reviewed_with(bypass, 0).0
}

fn enter(home: &Home, who: u64, branch: BranchId) -> EntityId {
    grant(home, who, &[Ability::Enter], GrantTarget::Branch(branch))
}

fn approve(home: &Home, source: BranchId, who: u64) -> Result<(), Error> {
    let approval = plan(home, MAIN, source);
    home.record_approval(principal(who), &approval).map(drop)
}

fn merge(home: &Home, source: BranchId) -> Result<(), Error> {
    home.merge_branch(MAIN, source, &as_principal(ALICE), None)
        .map(drop)
}

fn quorum_unmet(result: Result<(), Error>) {
    assert!(
        matches!(&result, Err(Error::Authz(AuthzError::QuorumUnmet { rule, .. })) if *rule == REVIEW),
        "{result:?}"
    );
}

fn refused(result: Result<(), Error>) {
    assert!(
        matches!(
            &result,
            Err(Error::Authz(
                AuthzError::MissingRight { .. } | AuthzError::RowsOutOfReach { .. }
            ))
        ),
        "{result:?}"
    );
}

fn shown(slots: &[u64]) -> Vec<DisclosedField> {
    let shown = |slot: &u64| DisclosedField::Value(Value::Entity(principal(*slot)));
    slots.iter().map(shown).collect()
}

/// Denies `who` reading anything on `branch`.
fn deny_read(home: &Home, who: u64, branch: BranchId) {
    let id = EntityId::new(TableId::new(93), 900_000 + who, 0);
    let deny = Grant::deny(
        id,
        principal(who),
        Rights::of(&[Ability::Read]),
        GrantTarget::Branch(branch),
    );
    home.act(MAIN, |tx| tx.grant(&deny)).unwrap();
}

#[test]
fn a_bypassed_quorum_records_no_approver_only_the_bypass() {
    let home = reviewed(Bypass::By(OVERRIDE));
    enter(&home, BOB, FEATURE);
    approve(&home, FEATURE, BOB).unwrap();
    quorum_unmet(merge(&home, FEATURE));
    let holder = [
        Ability::Enter,
        Ability::Commit,
        Ability::Merge,
        Ability::Custom(OVERRIDE),
    ];
    grant(&home, ALICE, &holder, GrantTarget::Branch(MAIN));
    merge(&home, FEATURE).unwrap();
    let account = newest(&home, MAIN);
    // Bob's approval stood behind no quorum the merge was held to.
    assert_eq!(account.approvers, vec![]);
    assert_eq!(account.bypassed, vec![GateId::new(REVIEW.get())]);
}

#[test]
fn an_approver_who_cannot_enter_the_source_cannot_approve_nor_count() {
    let home = reviewed(Bypass::Never);
    refused(approve(&home, FEATURE, BOB));
    for approver in [BOB, CAROL, DAVE] {
        enter(&home, approver, FEATURE);
    }
    approve(&home, FEATURE, BOB).unwrap();
    approve(&home, FEATURE, CAROL).unwrap();
    // Carol loses the source after approving: her approval stops counting.
    let entered = enter(&home, CAROL, FEATURE);
    home.act(MAIN, |tx| tx.revoke(GrantTarget::Branch(FEATURE), entered))
        .unwrap();
    quorum_unmet(merge(&home, FEATURE));
    approve(&home, FEATURE, DAVE).unwrap();
    merge(&home, FEATURE).unwrap();
    assert_eq!(newest(&home, MAIN).approvers, shown(&[BOB, DAVE]));
}

#[test]
fn an_approver_the_source_denies_reading_cannot_approve_nor_count() {
    let home = reviewed(Bypass::Never);
    for approver in [BOB, CAROL, DAVE] {
        enter(&home, approver, FEATURE);
    }
    deny_read(&home, DAVE, FEATURE);
    refused(approve(&home, FEATURE, DAVE));
    approve(&home, FEATURE, BOB).unwrap();
    approve(&home, FEATURE, CAROL).unwrap();
    deny_read(&home, CAROL, FEATURE);
    quorum_unmet(merge(&home, FEATURE));
}

#[test]
fn a_named_approver_reads_what_the_merge_carries_at_both_branches_and_is_recorded() {
    let home = home(schema(BranchPolicyDecl::new(POLICY), None));
    world(&home);
    // `MAIN` moved on: the merge makes a commit to record its approver on.
    act_as(&home, (MAIN, ALICE), |tx| item(tx, "main", 3).map(drop)).unwrap();
    let distinct = BranchProtection::open().require_distinct_approver();
    home.set_sharing(MAIN, Sharing::Shared(distinct), None)
        .unwrap();
    let named = |approver: u64| MergeOptions {
        actor: Some(principal(ALICE)),
        approver: Some(principal(approver)),
        ..MergeOptions::default()
    };
    let merge_by = |approver| {
        home.merge_branch(MAIN, FEATURE, &named(approver), None)
            .map(drop)
    };
    // Bob approves on `MAIN` and reads there, but never enters `FEATURE`.
    refused(merge_by(BOB));
    // Carol enters `FEATURE` but is denied reading there.
    enter(&home, CAROL, FEATURE);
    deny_read(&home, CAROL, FEATURE);
    refused(merge_by(CAROL));
    enter(&home, DAVE, FEATURE);
    assert!(merge_by(DAVE).is_err());
    approve(&home, FEATURE, DAVE).unwrap();
    merge_by(DAVE).unwrap();
    assert_eq!(newest(&home, MAIN).approvers, shown(&[DAVE]));
}

#[test]
fn cherry_picking_a_merge_commit_keeps_the_authors_it_merged_in() {
    let (home, forks) = reviewed_with(Bypass::Never, 2);
    let (merged, picked) = (forks[0], forks[1]);
    grant(&home, BOB, MERGER, GrantTarget::Branch(merged));
    grant(&home, BOB, ROWS, GrantTarget::Scope(SCOPE));
    enter(&home, BOB, FEATURE);
    grant(&home, CAROL, WRITER, GrantTarget::Branch(picked));
    grant(&home, CAROL, ROWS, GrantTarget::Scope(SCOPE));
    enter(&home, CAROL, merged);
    act_as(&home, (merged, BOB), |tx| item(tx, "own", 2).map(drop)).unwrap();
    let options = as_principal(BOB);
    home.merge_branch(merged, FEATURE, &options, None).unwrap();
    let merge_commit = home.branch(merged).unwrap().head();
    let by = ReplayAs {
        actor: principal(CAROL).into(),
        source: merged,
    };
    home.cherry_pick(picked, merge_commit, ReplayActor::Principal(by), None)
        .unwrap();
    let late = 5;
    grant(&home, late, &[Ability::Approve], GrantTarget::Branch(MAIN));
    grant(&home, late, &[Ability::Read], GrantTarget::Scope(SCOPE));
    for approver in [ALICE, DAVE, late] {
        enter(&home, approver, picked);
    }
    // Bob lands it; Alice only approves.
    grant(&home, BOB, MERGER, GrantTarget::Branch(MAIN));
    enter(&home, BOB, picked);
    grant(&home, ALICE, &[Ability::Approve], GrantTarget::Branch(MAIN));
    let land = || {
        let options = as_principal(BOB);
        home.merge_branch(MAIN, picked, &options, None).map(drop)
    };
    // Alice wrote what the picked merge brought in: she authored it too.
    approve(&home, picked, ALICE).unwrap();
    approve(&home, picked, DAVE).unwrap();
    quorum_unmet(land());
    approve(&home, picked, late).unwrap();
    land().unwrap();
    assert_eq!(newest(&home, MAIN).approvers, shown(&[DAVE, late]));
}
