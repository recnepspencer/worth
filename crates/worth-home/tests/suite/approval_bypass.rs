//! A policy asking for approvals binds merges, so a branch it governs
//! admits nothing else: a principal holding every right there is refused
//! every other way to move the branch, and no recorded protection can pair
//! such a policy with a branch left open to direct writes.

use worth_authz::{Ability, BranchProtection, Error as AuthzError, GrantTarget};
use worth_home::{ForkNote, ForkPlan, ForkProtection, Home, Receipt, ReplayActor, ReplayAs};
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{BranchPolicyDecl, DurabilityPolicy, Error, Schema, Sharing, MAIN};
use worth_store::RamDisk;

use super::fixture::{clock, open, principal, SCOPE};
use super::governed::{
    as_principal, distinct, fork, govern, govern_merges, grant, item, plan, review, schema, ALICE,
    BOB, POLICY,
};

const ACTOR: Option<EntityId> = Some(principal(ALICE));

/// Opens `disk`'s home under `schema`, where `ACTOR` holds every right on
/// `MAIN` and so on its forks.
fn opened(disk: &RamDisk, schema: Schema) -> Home {
    let home = open(disk, schema, &clock());
    grant(&home, ALICE, &Ability::ALL, GrantTarget::Branch(MAIN));
    grant(&home, ALICE, &Ability::ALL, GrantTarget::Scope(SCOPE));
    grant(
        &home,
        BOB,
        &[Ability::Enter, Ability::Approve],
        GrantTarget::Branch(MAIN),
    );
    grant(&home, BOB, &[Ability::Read], GrantTarget::Scope(SCOPE));
    home
}

fn replaying(source: BranchId) -> ReplayActor {
    ReplayActor::Principal(ReplayAs {
        actor: principal(ALICE).into(),
        source,
    })
}

fn reviewed() -> Schema {
    schema(
        BranchPolicyDecl::new(POLICY).approval(review(distinct(1))),
        None,
    )
}

fn write(
    home: &Home,
    (branch, by): (BranchId, Option<EntityId>),
    name: &str,
) -> Result<Receipt, Error> {
    let mut tx = home.begin(branch, by.map(Into::into))?;
    item(&mut tx, name, 1)?;
    home.commit(tx).into_result()
}

/// A commit the home itself makes on `branch`, protected or not.
fn written(home: &Home, branch: BranchId, name: &str) -> CommitId {
    let commit = write(home, (branch, None), name).unwrap().commit();
    commit.expect("the write commits")
}

/// `POLICY`, and no direct writes to skip its approvals.
fn closed_to_writes() -> BranchProtection {
    BranchProtection::open()
        .governed_by(POLICY)
        .forbid_direct_writes()
}

fn closed(outcome: Result<Receipt, Error>) {
    assert!(
        matches!(
            outcome,
            Err(Error::Authz(AuthzError::DirectWriteForbidden {
                branch: MAIN
            }))
        ),
        "{outcome:?}"
    );
}

/// Runs `ACTOR`'s `change` against what the home itself did in `prepare`:
/// it lands on an open `MAIN`, and is refused, moving nothing, on one
/// asking for approvals.
fn only_lands_ungoverned<T>(
    prepare: impl Fn(&Home) -> T,
    change: impl Fn(&Home, &T) -> Result<Receipt, Error>,
) {
    for governed in [false, true] {
        let home = opened(&RamDisk::new(), reviewed());
        written(&home, MAIN, "base");
        if governed {
            govern_merges(&home, MAIN);
        }
        let prepared = prepare(&home);
        let before = home.branch(MAIN).unwrap();
        let outcome = change(&home, &prepared);
        if governed {
            closed(outcome);
            assert_eq!(home.branch(MAIN).unwrap().head(), before.head());
        } else {
            assert!(outcome.unwrap().changed());
        }
    }
}

#[test]
fn a_direct_commit_cannot_skip_the_approvals() {
    only_lands_ungoverned(|_| (), |home, ()| write(home, (MAIN, ACTOR), "direct"));
}

#[test]
fn a_cherry_pick_cannot_skip_the_approvals() {
    let prepare = |home: &Home| {
        let source = fork(home);
        (source, written(home, source, "picked"))
    };
    only_lands_ungoverned(prepare, |home, (source, picked)| {
        home.cherry_pick(MAIN, *picked, replaying(*source), None)
    });
}

#[test]
fn a_revert_cannot_skip_the_approvals() {
    let prepare = |home: &Home| written(home, MAIN, "reverted");
    only_lands_ungoverned(prepare, |home, reverted| {
        home.revert_commit(MAIN, *reverted, replaying(MAIN), None)
    });
}

#[test]
fn reapplying_an_undone_merge_cannot_skip_the_approvals() {
    let prepare = |home: &Home| {
        let source = fork(home);
        let open = Sharing::Shared(BranchProtection::open());
        home.set_sharing(source, open, None).unwrap();
        // A quorum counts approvers apart from the authors it knows.
        write(home, (source, ACTOR), "merged").unwrap();
        written(home, MAIN, "diverged");
        let approval = plan(home, MAIN, source);
        home.record_approval(principal(BOB), &approval).unwrap();
        let merged = home.merge_branch(MAIN, source, &as_principal(ALICE), None);
        let merge = merged.unwrap().commit().expect("a merge commit");
        home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
        merge
    };
    only_lands_ungoverned(prepare, |home, merge| {
        home.reapply_undone_merge(MAIN, *merge, replaying(MAIN), None)
    });
}

#[test]
fn adopting_a_gesture_cannot_skip_the_approvals() {
    let prepare = |home: &Home| {
        let gesture = home.begin_gesture(MAIN, None).unwrap();
        written(home, gesture, "gestured");
        gesture
    };
    only_lands_ungoverned(prepare, |home, gesture| {
        home.adopt_gesture(
            *gesture,
            ReplayActor::Principal(principal(ALICE).into()),
            None,
        )
    });
}

#[test]
fn undo_and_redo_cannot_skip_the_approvals() {
    let edit = |home: &Home| written(home, MAIN, "undone");
    only_lands_ungoverned(edit, |home, _| {
        home.undo(&home.expected_head(MAIN).unwrap(), ACTOR)
    });
    only_lands_ungoverned(edit, |home, _| {
        home.undo_keeping(&home.expected_head(MAIN).unwrap(), ACTOR.map(Into::into))
            .map(|(receipt, _)| receipt)
    });
    let undone = |home: &Home| {
        written(home, MAIN, "redone");
        home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    };
    only_lands_ungoverned(undone, |home, ()| {
        home.expected_head(MAIN)
            .and_then(|head| home.redo(&head, &head, ACTOR.map(Into::into)))
    });
}

#[test]
fn a_policy_asking_for_approvals_never_governs_a_branch_open_to_direct_writes() {
    let home = opened(&RamDisk::new(), reviewed());
    let unsafe_pair = BranchProtection::open().governed_by(POLICY);
    let shared = home.set_sharing(MAIN, Sharing::Shared(unsafe_pair), None);
    assert!(
        matches!(shared, Err(Error::ApprovalsBypassed(POLICY))),
        "{shared:?}"
    );
    let plan = |protection| ForkPlan {
        protection: ForkProtection::Set(protection),
        ..DurabilityPolicy::PowerLossDurable.into()
    };
    let forked = home.fork(MAIN, plan(unsafe_pair), ForkNote::None);
    assert!(
        matches!(forked, Err(Error::ApprovalsBypassed(POLICY))),
        "{forked:?}"
    );
    assert_eq!(home.protection(MAIN).unwrap(), BranchProtection::open());
    home.fork(MAIN, plan(closed_to_writes()), ForkNote::None)
        .unwrap();
    home.set_sharing(MAIN, Sharing::Shared(closed_to_writes()), None)
        .unwrap();
}

#[test]
fn a_branch_recorded_open_closes_once_its_policy_asks_for_approvals() {
    let disk = RamDisk::new();
    let gates_only = schema(BranchPolicyDecl::new(POLICY), None);
    let home = opened(&disk, gates_only);
    govern(&home, MAIN);
    let source = fork(&home);
    let undoable = written(&home, MAIN, "open");
    assert!(!home.protection(MAIN).unwrap().forbids_direct_writes());
    drop(home);
    // The home's record still admits direct writes; its policy no longer
    // does, and the policy is what the branch's protection answers.
    let home = open(&disk, reviewed(), &clock());
    assert!(home.protection(MAIN).unwrap().forbids_direct_writes());
    closed(write(&home, (MAIN, ACTOR), "direct"));
    closed(home.undo(&home.expected_head(MAIN).unwrap(), ACTOR));
    closed(home.revert_commit(MAIN, undoable, replaying(MAIN), None));
    merging_still_waits_for_approval(&home, source);
}

/// Merging a change on `source` still asks for the approval.
fn merging_still_waits_for_approval(home: &Home, source: BranchId) {
    written(home, source, "reviewed");
    plan(home, MAIN, source);
    let merged = home.merge_branch(MAIN, source, &as_principal(ALICE), None);
    assert!(
        matches!(merged, Err(Error::Authz(AuthzError::QuorumUnmet { .. }))),
        "{merged:?}"
    );
}
