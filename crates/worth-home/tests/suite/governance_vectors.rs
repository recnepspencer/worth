//! The governance Lean model's conformance vectors, replayed against
//! production. One home stands for each cell: every route that moves
//! `MAIN`, under a protection recorded open or closed to direct writes,
//! carrying a change its approval rule looks for or not, with each standing
//! of who approved. What each movement answered, and what its commit
//! recorded, is what `Governance.lean` says.

use worth_authz::{Ability, Bypass, Error as AuthzError, GrantTarget};
use worth_home::{Home, Receipt, ReplayActor, ReplayAs};
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{ApprovalDecl, ApprovalTouch, BranchPolicyDecl, Error, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::field_merge_vectors::lean_vector;
use super::fixture::{clock, open, principal, NODE, SCOPE};
use super::governed::{
    act_as, as_principal, distinct, fork, govern, govern_merges, grant, item, newest, no_bad, plan,
    schema, ALICE, BOB, CAROL, DAVE, NAME, OVERRIDE, POLICY, PRICE, REVIEW,
};

mod transitions;

const LEAN: &str = include_str!("../../../../proofs/lean/HostSoundness/Governance.lean");
/// Approves, then may no longer read what it approved.
const ERIN: u64 = 5;
/// Approves, then leaves.
const FRANK: u64 = 6;
/// Holds every right: brings what a route needs to be there already.
const GRACE: u64 = 7;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Route {
    Commit,
    CherryPick,
    Revert,
    Reapply,
    Adopt,
    Rewind,
    Merge,
    FastForward,
}

/// Every route, as the model's `moves` orders them.
const ROUTES: [Route; 8] = [
    Route::Commit,
    Route::CherryPick,
    Route::Revert,
    Route::Reapply,
    Route::Adopt,
    Route::Rewind,
    Route::Merge,
    Route::FastForward,
];

/// Who approved the reviewed branch, who wrote it, and what changed since.
#[derive(Clone, Copy, Debug)]
struct Standing {
    approvers: &'static [u64],
    /// No one when the home itself wrote the branch.
    authors: &'static [u64],
    overrides: bool,
    later: Later,
}

#[derive(Clone, Copy, Debug)]
enum Later {
    Nothing,
    CarolMayNotApprove,
}

const fn approved(approvers: &'static [u64]) -> Standing {
    Standing {
        approvers,
        authors: &[ALICE, DAVE],
        overrides: false,
        later: Later::Nothing,
    }
}

/// Every standing, as the model's `standings` orders them.
const STANDINGS: [Standing; 10] = [
    approved(&[]),
    approved(&[BOB]),
    approved(&[BOB, CAROL]),
    Standing {
        authors: &[DAVE],
        ..approved(&[BOB, ALICE])
    },
    approved(&[BOB, DAVE]),
    approved(&[BOB, ERIN]),
    approved(&[BOB, FRANK]),
    Standing {
        later: Later::CarolMayNotApprove,
        ..approved(&[BOB, CAROL])
    },
    Standing {
        authors: &[],
        overrides: true,
        ..approved(&[BOB, CAROL])
    },
    Standing {
        overrides: true,
        ..approved(&[BOB])
    },
];

/// What a movement leaves on the one row every route changes.
#[derive(Clone, Copy, Debug)]
enum Change {
    Name(&'static str),
    Price(i64),
}

impl Change {
    /// The same change, with a value no movement under judgment leaves.
    fn elsewhere(self) -> Self {
        match self {
            Self::Name(_) => Self::Name("elsewhere"),
            Self::Price(_) => Self::Price(70),
        }
    }
}

fn change(
    home: &Home,
    (branch, by): (BranchId, Option<u64>),
    row: EntityId,
    change: Change,
) -> Result<Receipt, Error> {
    let mut tx = home.begin(branch, by.map(|who| principal(who).into()))?;
    match change {
        Change::Name(name) => tx.put(row, NAME, vec![Value::text(name)])?,
        Change::Price(price) => tx.put(row, PRICE, vec![Value::Int(price)])?,
    }
    home.commit(tx).into_result()
}

/// A cell before its route is tried.
struct Cell {
    row: EntityId,
    /// The branch under review, its head changed as the cell says.
    source: BranchId,
    picked: CommitId,
    /// On `MAIN`: the commit that made the change, the one that took it
    /// away, and the merge that brought it and was undone.
    made: Option<CommitId>,
    removed: Option<CommitId>,
    undone: Option<CommitId>,
}

/// Grants every principal what its part needs, writes the reviewed branch,
/// governs `MAIN` as `closed` says and leaves it where `route` starts.
fn prepared(
    home: &Home,
    (route, leaves, standing): (Route, Change, Standing),
    closed: bool,
) -> Cell {
    let mut lander = vec![Ability::Enter, Ability::Commit, Ability::Merge];
    lander.push(Ability::Approve);
    if standing.overrides {
        lander.push(Ability::Custom(OVERRIDE));
    }
    grant(home, ALICE, &lander, GrantTarget::Branch(MAIN));
    let reviewer = [Ability::Enter, Ability::Commit, Ability::Approve];
    for who in [BOB, CAROL, DAVE, ERIN, FRANK] {
        grant(home, who, &reviewer, GrantTarget::Branch(MAIN));
        grant(home, who, &[Ability::Read], GrantTarget::Scope(SCOPE));
    }
    for who in [ALICE, DAVE] {
        let rows = [Ability::Read, Ability::Write];
        grant(home, who, &rows, GrantTarget::Scope(SCOPE));
    }
    let every = [&Ability::ALL[..], &[Ability::Custom(OVERRIDE)]].concat();
    grant(home, GRACE, &every, GrantTarget::Branch(MAIN));
    grant(home, GRACE, &Ability::ALL, GrantTarget::Scope(SCOPE));
    let row = home.act(MAIN, |tx| item(tx, "base", 1)).unwrap().0;
    let mut cell = Cell {
        row,
        source: MAIN,
        picked: home.branch(MAIN).unwrap().head(),
        made: None,
        removed: None,
        undone: None,
    };
    let on_main = |change_: Change| {
        let receipt = change(home, (MAIN, None), row, change_).unwrap();
        receipt.commit().expect("the home's change commits")
    };
    match route {
        Route::Revert | Route::Rewind => {
            cell.made = Some(on_main(leaves));
            cell.removed = Some(on_main(leaves.elsewhere()));
        }
        _ => {}
    }
    cell.source = fork(home);
    let enter = [Ability::Enter, Ability::Commit];
    for who in [ALICE, BOB, CAROL, DAVE, ERIN, FRANK] {
        grant(home, who, &enter, GrantTarget::Branch(cell.source));
    }
    match standing.authors {
        [] => drop(change(home, (cell.source, None), row, leaves).unwrap()),
        [authors @ .., last] => {
            for &author in authors {
                act_as(home, (cell.source, author), |tx| {
                    let beside = tx.create(NODE, 0, SCOPE)?;
                    tx.put(beside, NAME, vec![Value::text("beside")])
                })
                .unwrap();
            }
            change(home, (cell.source, Some(*last)), row, leaves).unwrap();
        }
    }
    cell.picked = home.branch(cell.source).unwrap().head();
    if route == Route::Merge {
        home.act(MAIN, |tx| item(tx, "diverged", 1)).unwrap();
    }
    let side = (route == Route::Reapply).then(|| fork(home));
    match closed {
        true => govern_merges(home, MAIN),
        false => govern(home, MAIN),
    }
    cell.undone = side.and_then(|side| {
        // Governing a branch forgets what was undone on it, so this comes
        // after.
        grant(home, GRACE, &Ability::ALL, GrantTarget::Branch(side));
        change(home, (side, None), row, leaves).unwrap();
        home.act(MAIN, |tx| item(tx, "diverged", 1)).unwrap();
        let merged = home.merge_branch(MAIN, side, &as_principal(GRACE), None);
        home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
        merged.unwrap().commit()
    });
    cell
}

/// Records each approval of merging the reviewed branch, then changes what
/// the standing says changed since.
fn reviewed(home: &Home, source: BranchId, standing: Standing) {
    for &who in standing.approvers {
        let approval = plan(home, MAIN, source);
        home.record_approval(principal(who), &approval).unwrap();
    }
    grant(home, ERIN, &[Ability::Fork], GrantTarget::Scope(SCOPE));
    home.act(MAIN, |tx| tx.set_principal(principal(FRANK), false))
        .unwrap();
    match standing.later {
        Later::Nothing => {}
        Later::CarolMayNotApprove => {
            let keeps = [Ability::Enter, Ability::Commit];
            grant(home, CAROL, &keeps, GrantTarget::Branch(MAIN));
        }
    }
}

/// `ALICE` moves `MAIN` by `route`.
fn moved(
    home: &Home,
    (route, leaves): (Route, Change),
    cell: &Cell,
    gesture: Option<BranchId>,
) -> Result<Receipt, Error> {
    let replaying = |source| {
        let actor = principal(ALICE);
        ReplayActor::Principal(ReplayAs {
            actor: actor.into(),
            source,
        })
    };
    match route {
        Route::Commit => change(home, (MAIN, Some(ALICE)), cell.row, leaves),
        Route::CherryPick => home.cherry_pick(MAIN, cell.picked, replaying(cell.source), None),
        Route::Revert => {
            let removed = cell.removed.expect("a commit to revert");
            home.revert_commit(MAIN, removed, replaying(MAIN), None)
        }
        Route::Reapply => {
            let undone = cell.undone.expect("an undone merge");
            home.reapply_undone_merge(MAIN, undone, replaying(MAIN), None)
        }
        Route::Adopt => {
            let by = ReplayActor::Principal(principal(ALICE).into());
            home.adopt_gesture(gesture.expect("a gesture"), by, None)
        }
        Route::Rewind => home.undo(&home.expected_head(MAIN).unwrap(), Some(principal(ALICE))),
        Route::Merge | Route::FastForward => {
            home.merge_branch(MAIN, cell.source, &as_principal(ALICE), None)
        }
    }
}

/// The model's code for what a movement answered and recorded.
fn code(home: &Home, cell: &Cell, outcome: Result<Receipt, Error>) -> u64 {
    let receipt = match outcome {
        Ok(receipt) => receipt,
        Err(Error::Authz(AuthzError::DirectWriteForbidden { branch: MAIN })) => return 0,
        Err(Error::Authz(AuthzError::QuorumUnmet { branch: MAIN, rule })) if rule == REVIEW => {
            return 1
        }
        Err(Error::Authz(AuthzError::AuthorsUnknown { branch: MAIN })) => return 2,
        Err(Error::GateRefused { .. }) => return 3,
        Err(other) => panic!("no route answers {other:?}"),
    };
    let head = home.branch(MAIN).unwrap().head();
    assert_eq!(receipt.commit(), Some(head));
    if [Some(cell.picked), cell.made].contains(&Some(head)) {
        return 200;
    }
    let account = newest(home, MAIN);
    assert_eq!(account.commit, head, "the landing's own account");
    let recorded = 10 * account.approvers.len() + account.bypassed.len();
    100 + u64::try_from(recorded).unwrap()
}

/// Tries `route` on a prepared, governed home and says what it answered; a
/// refusal leaves the head where it stood.
fn answered(home: &Home, (route, leaves): (Route, Change), cell: &Cell) -> u64 {
    let gesture = (route == Route::Adopt).then(|| {
        let gesture = home.begin_gesture(MAIN, None).unwrap();
        // The gate stands over a gesture too: only one who may waive it, on
        // the commit of a merge, leaves there what it refuses.
        let left = match leaves {
            Change::Name("bad") => {
                change(home, (gesture, None), cell.row, Change::Price(3)).unwrap();
                home.merge_branch(gesture, cell.source, &as_principal(GRACE), None)
            }
            _ => change(home, (gesture, None), cell.row, leaves),
        };
        assert!(left.unwrap().changed());
        gesture
    });
    let before = home.branch(MAIN).unwrap().head();
    let outcome = moved(home, (route, leaves), cell, gesture);
    let refused = outcome.is_err();
    let code = code(home, cell, outcome);
    if refused {
        assert_eq!(home.branch(MAIN).unwrap().head(), before);
    }
    code
}

/// Asks two reviewers apart from the authors whenever a merge changes a price.
fn price_review() -> ApprovalDecl {
    ApprovalDecl::new(REVIEW, ApprovalTouch::Aspect(PRICE), distinct(2))
        .bypassable_by(Bypass::By(OVERRIDE))
}

#[test]
fn every_route_answers_to_an_approval_rule_as_the_lean_model_says() {
    let mut expected = lean_vector(LEAN, "approvalVector").into_iter();
    for route in ROUTES {
        for closed in [false, true] {
            for leaves in [Change::Name("good"), Change::Price(2)] {
                for standing in STANDINGS {
                    let disk = RamDisk::new();
                    // Only a program that asked for no approvals could have
                    // recorded a branch it governs as open.
                    let before = schema(BranchPolicyDecl::new(POLICY), None);
                    let home = open(&disk, before, &clock());
                    let cell = prepared(&home, (route, leaves, standing), closed);
                    drop(home);
                    let reviewing = BranchPolicyDecl::new(POLICY).approval(price_review());
                    let home = open(&disk, schema(reviewing, None), &clock());
                    reviewed(&home, cell.source, standing);
                    let code = answered(&home, (route, leaves), &cell);
                    let cell = (route, closed, leaves, standing);
                    assert_eq!(Some(code), expected.next(), "{cell:?}");
                }
            }
        }
    }
    assert_eq!(expected.next(), None, "every cell was replayed");
}

#[test]
fn every_route_answers_to_a_gate_as_the_lean_model_says() {
    let mut expected = lean_vector(LEAN, "gateVector").into_iter();
    let gate = || BranchPolicyDecl::new(POLICY).gate(no_bad(Bypass::By(OVERRIDE)));
    for route in ROUTES {
        for closed in [false, true] {
            for leaves in [Change::Name("good"), Change::Name("bad")] {
                for overrides in [false, true] {
                    let home = open(&RamDisk::new(), schema(gate(), None), &clock());
                    let standing = Standing {
                        overrides,
                        ..approved(&[])
                    };
                    let cell = prepared(&home, (route, leaves, standing), closed);
                    let code = answered(&home, (route, leaves), &cell);
                    let cell = (route, closed, leaves, overrides);
                    assert_eq!(Some(code), expected.next(), "{cell:?}");
                }
            }
        }
    }
    assert_eq!(expected.next(), None, "every cell was replayed");
}
