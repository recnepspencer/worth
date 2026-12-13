//! An approval rule of a branch policy admits a merge only once enough
//! principals recorded an approval of exactly the plan it lands: each
//! counted approver holds approve on the target and reads what the merge
//! carries, none of them an author of it — authorship followed through
//! every replay, so a cherry-pick never launders an author into an
//! approver. Approvals are home rows: they survive a reopen, count for
//! nothing once the plan moves, and stop counting once revoked.

use worth_authz::{Ability, BranchProtection, GrantTarget};
use worth_authz::{DisclosedField, Error as AuthzError};
use worth_home::{ApprovalProgress, Home, ReplayActor, ReplayAs};
use worth_id::BranchId;
use worth_relational::{BranchPolicyDecl, Error, Resolutions, Sharing, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::fixture::{clock, open, principal, SCOPE};
use super::governed::{
    act_as, as_principal, distinct, fork, govern_merges, grant, item, newest, plan, review, schema,
    ALICE, BOB, CAROL, DAVE, POLICY, REVIEW,
};

const FEATURE: BranchId = BranchId::new(1);

/// Alice writes `FEATURE`; Bob, Carol and Dave may approve merges of it
/// into `MAIN`, which needs two approvers who did not author the merge.
fn world(home: &Home) {
    let main = [
        Ability::Enter,
        Ability::Commit,
        Ability::Merge,
        Ability::Approve,
    ];
    grant(home, ALICE, &main, GrantTarget::Branch(MAIN));
    grant(
        home,
        ALICE,
        &[Ability::Read, Ability::Write],
        GrantTarget::Scope(SCOPE),
    );
    assert_eq!(fork(home), FEATURE);
    for approver in [BOB, CAROL, DAVE] {
        grant(
            home,
            approver,
            &[Ability::Approve],
            GrantTarget::Branch(MAIN),
        );
        grant(home, approver, &[Ability::Read], GrantTarget::Scope(SCOPE));
        // An approver takes the rows out of the source as a merge does.
        let source = GrantTarget::Branch(FEATURE);
        grant(home, approver, &[Ability::Enter], source);
    }
    act_as(home, (FEATURE, ALICE), |tx| item(tx, "good", 1).map(drop)).unwrap();
    govern_merges(home, MAIN);
}

fn reviewed() -> worth_relational::Schema {
    schema(
        BranchPolicyDecl::new(POLICY).approval(review(distinct(2))),
        None,
    )
}

fn governed() -> Home {
    let home = super::governed::home(reviewed());
    world(&home);
    home
}

fn approve(home: &Home, source: BranchId, who: u64) -> Result<(), Error> {
    let digest = plan(home, MAIN, source);
    let approval = (&Resolutions::new(), digest);
    home.record_approval((MAIN, source), principal(who), approval)
        .map(drop)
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

fn approvers(home: &Home) -> Vec<DisclosedField> {
    newest(home, MAIN).approvers
}

fn shown(slots: &[u64]) -> Vec<DisclosedField> {
    let shown = |slot: &u64| DisclosedField::Value(Value::Entity(principal(*slot)));
    slots.iter().map(shown).collect()
}

#[test]
fn a_merge_needs_two_approvals_from_principals_who_did_not_author_it() {
    let home = governed();
    quorum_unmet(merge(&home, FEATURE));
    approve(&home, FEATURE, BOB).unwrap();
    quorum_unmet(merge(&home, FEATURE));
    // Alice authored the merge: her approval is recorded but not counted.
    approve(&home, FEATURE, ALICE).unwrap();
    quorum_unmet(merge(&home, FEATURE));
    approve(&home, FEATURE, CAROL).unwrap();
    merge(&home, FEATURE).unwrap();
    assert_eq!(approvers(&home), shown(&[BOB, CAROL]));
}

#[test]
fn readiness_reports_each_rules_progress_disclosing_approvers_as_actors() {
    let home = governed();
    let auditor = 98;
    let sensitive = [Ability::Read, Ability::ReadSensitive];
    grant(&home, auditor, &sensitive, GrantTarget::Scope(SCOPE));
    let branch = [Ability::Enter, Ability::Read, Ability::ReadSensitive];
    grant(&home, auditor, &branch, GrantTarget::Branch(MAIN));
    grant(
        &home,
        auditor,
        &[Ability::Enter],
        GrantTarget::Branch(FEATURE),
    );
    let ready = |who: u64| {
        let review = home.review_merge(
            (MAIN, FEATURE),
            &Resolutions::new(),
            (principal(who).into(), principal(who)),
        );
        review.unwrap().1.approvals
    };
    let progress = |met, approvers| {
        let discarded = Vec::new();
        vec![(
            REVIEW,
            ApprovalProgress {
                met,
                approvers,
                discarded,
            },
        )]
    };
    assert_eq!(ready(ALICE), progress(false, vec![]));
    approve(&home, FEATURE, BOB).unwrap();
    // Alice reads no sensitive field: who approved is withheld from her.
    assert_eq!(
        ready(ALICE),
        progress(false, vec![DisclosedField::Withheld])
    );
    approve(&home, FEATURE, CAROL).unwrap();
    let withheld = vec![DisclosedField::Withheld; 2];
    assert_eq!(ready(ALICE), progress(true, withheld));
    assert_eq!(ready(auditor), progress(true, shown(&[BOB, CAROL])));
}

#[test]
fn recorded_approvals_survive_a_reopen() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, reviewed(), &clock);
    world(&home);
    approve(&home, FEATURE, BOB).unwrap();
    approve(&home, FEATURE, CAROL).unwrap();
    drop(home);
    let reopened = open(&disk, reviewed(), &clock);
    merge(&reopened, FEATURE).unwrap();
    assert_eq!(approvers(&reopened), shown(&[BOB, CAROL]));
}

#[test]
fn an_approval_of_a_plan_the_source_has_since_moved_past_counts_for_nothing() {
    let home = governed();
    let stale = plan(&home, MAIN, FEATURE);
    approve(&home, FEATURE, BOB).unwrap();
    approve(&home, FEATURE, CAROL).unwrap();
    act_as(&home, (FEATURE, ALICE), |tx| item(tx, "later", 2).map(drop)).unwrap();
    quorum_unmet(merge(&home, FEATURE));
    let approval = (&Resolutions::new(), stale);
    let refused = home.record_approval((MAIN, FEATURE), principal(DAVE), approval);
    assert!(
        matches!(refused, Err(Error::MergePlanChanged)),
        "{refused:?}"
    );
}

#[test]
fn an_approver_who_cannot_read_what_the_merge_carries_cannot_approve() {
    let home = governed();
    let blind = 5;
    grant(&home, blind, &[Ability::Approve], GrantTarget::Branch(MAIN));
    let refused = approve(&home, FEATURE, blind);
    assert!(matches!(refused, Err(Error::Authz(_))), "{refused:?}");
    // Nor can one who reads but holds no approve.
    grant(&home, blind, &[Ability::Read], GrantTarget::Scope(SCOPE));
    grant(&home, blind, &[Ability::Enter], GrantTarget::Branch(MAIN));
    let refused = approve(&home, FEATURE, blind);
    assert!(matches!(refused, Err(Error::Authz(_))), "{refused:?}");
}

#[test]
fn a_revoked_approver_no_longer_counts() {
    let home = governed();
    approve(&home, FEATURE, BOB).unwrap();
    approve(&home, FEATURE, CAROL).unwrap();
    let before = plan(&home, MAIN, FEATURE);
    grant(&home, CAROL, &[Ability::Enter], GrantTarget::Branch(MAIN));
    assert_eq!(plan(&home, MAIN, FEATURE), before, "the plan did not move");
    quorum_unmet(merge(&home, FEATURE));
    approve(&home, FEATURE, DAVE).unwrap();
    merge(&home, FEATURE).unwrap();
    assert_eq!(approvers(&home), shown(&[BOB, DAVE]));
}

#[test]
fn a_cherry_pick_never_launders_its_original_author_into_an_approver() {
    let home = governed();
    let replay = fork(&home);
    // The fork is born closed, as main is; the pick needs it open.
    let open = Sharing::Shared(BranchProtection::open());
    home.set_sharing(replay, open, None).unwrap();
    grant(
        &home,
        BOB,
        &[Ability::Enter, Ability::Commit],
        GrantTarget::Branch(replay),
    );
    grant(
        &home,
        BOB,
        &[Ability::Read, Ability::Write],
        GrantTarget::Scope(SCOPE),
    );
    for approver in [ALICE, CAROL, DAVE] {
        grant(
            &home,
            approver,
            &[Ability::Enter],
            GrantTarget::Branch(replay),
        );
    }
    let written = home.branch(FEATURE).unwrap().head();
    let by = ReplayAs {
        actor: principal(BOB),
        source: FEATURE,
    };
    home.cherry_pick(replay, written, ReplayActor::Principal(by), None)
        .unwrap();
    // Bob replayed Alice's commit: both are its authors.
    approve(&home, replay, ALICE).unwrap();
    approve(&home, replay, CAROL).unwrap();
    quorum_unmet(merge(&home, replay));
    approve(&home, replay, DAVE).unwrap();
    merge(&home, replay).unwrap();
    assert_eq!(approvers(&home), shown(&[CAROL, DAVE]));
}
