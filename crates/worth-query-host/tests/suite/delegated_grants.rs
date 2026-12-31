//! A principal delegates through its own session only what it holds: a
//! grant delegated from a live, delegable allow it is the subject of,
//! which narrows it in every respect. Every widening refuses alike, as
//! a missing protect right on the target named, and lands nothing.

use worth_query_decl::{Ability, EntityId, EntityRef, Rights};
use worth_query_host::{
    DurabilityPolicy, Error, ForkGrantCeiling, Grant, GrantTarget, Home, Session, MAIN,
    MAX_DELEGATION_DEPTH,
};

use super::fixture::org::{
    org_home, organize, owner_grant, staff, Expense, Org, APPROVE, TEAM_A, TEAM_B,
};

/// Ada holds a delegable read and write on team A's rows and a plain
/// read there; Bob holds nothing on any row; each team has one expense.
pub struct Teams {
    pub home: Home<Org>,
    pub ada: Session<Org>,
    pub bob: Session<Org>,
    /// Ada's delegable grant on team A.
    pub parent: Grant,
    pub expense_a: EntityRef<Expense>,
}

pub fn teams() -> Teams {
    let home = org_home();
    let hr = home.session(staff(&home, "hr", &[])).unwrap();
    let edits = &[Ability::Read, Ability::Write];
    for (label, team) in [("hr@a", TEAM_A), ("hr@b", TEAM_B)] {
        owner_grant(
            &home,
            label,
            hr.principal(),
            edits,
            GrantTarget::Scope(team),
        );
    }
    let expense = |amount| Expense {
        amount,
        approved: false,
    };
    let expense_a = organize(&hr, |w| w.in_scope(TEAM_A).insert(expense(1))).unwrap();
    organize(&hr, |w| w.in_scope(TEAM_B).insert(expense(2))).unwrap();
    let (ada, bob) = (staff(&home, "ada", &[]), staff(&home, "bob", &[]));
    let parent = home.governance().grant_id(b"ada@a");
    let parent =
        Grant::allow(parent, ada, Rights::of(edits), GrantTarget::Scope(TEAM_A)).delegable();
    home.governance().grant(&parent).unwrap();
    owner_grant(
        &home,
        "ada@a-plain",
        ada,
        &[Ability::Read],
        GrantTarget::Scope(TEAM_A),
    );
    Teams {
        ada: home.session(ada).unwrap(),
        bob: home.session(bob).unwrap(),
        home,
        parent,
        expense_a,
    }
}

/// The grant `label` giving `subject` `abilities` on `target`, delegated
/// from `parent`.
pub fn child(
    session: &Session<Org>,
    label: &str,
    (subject, abilities): (EntityId, &[Ability]),
    (parent, target): (EntityId, GrantTarget),
) -> Grant {
    let id = session.governance().grant_id(label.as_bytes());
    Grant::allow(id, subject, Rights::of(abilities), target).delegated_from(parent)
}

/// Whether `session` reads team A's expense.
pub fn reads(session: &Session<Org>, expense: EntityRef<Expense>) -> bool {
    session.pin().unwrap().view(expense).is_ok()
}

/// Refuses as the one refusal of delegated governance: a missing protect
/// right of `session`'s principal on `target`.
pub fn refused_on(refused: Result<(), Error>, session: &Session<Org>, target: GrantTarget) {
    match refused {
        Err(Error::Authz(refusal)) => assert_eq!(
            *refusal,
            worth_authz::Error::MissingRight {
                principal: session.principal(),
                ability: Ability::Protect,
                target,
            }
        ),
        other => panic!("expected the delegated-governance refusal, got {other:?}"),
    }
}

#[test]
fn a_subset_delegated_from_a_held_delegable_grant_discloses_to_its_subject() {
    let teams = teams();
    let a = GrantTarget::Scope(TEAM_A);
    assert!(!reads(&teams.bob, teams.expense_a));
    let read = child(
        &teams.ada,
        "bob@a",
        (teams.bob.principal(), &[Ability::Read]),
        (teams.parent.id(), a),
    );
    teams.ada.governance().grant(&read).unwrap();
    assert!(reads(&teams.bob, teams.expense_a));
    let listed = teams.home.govern_read(|tx| tx.list_grants(a)).unwrap();
    assert!(listed.contains(&read), "the delegated grant is a home row");
}

#[test]
fn every_widening_of_the_parent_refuses_alike_and_lands_nothing() {
    let teams = teams();
    let (a, b) = (GrantTarget::Scope(TEAM_A), GrantTarget::Scope(TEAM_B));
    let (bob, parent) = (teams.bob.principal(), teams.parent.id());
    let plain = teams.home.governance().grant_id(b"ada@a-plain");
    let foreign = teams.home.governance().grant_id(b"hr@a");
    let widened = [
        child(
            &teams.ada,
            "w1",
            (bob, &[Ability::Read, Ability::Delete]),
            (parent, a),
        ),
        child(
            &teams.ada,
            "w2",
            (bob, &[Ability::Read, Ability::Protect]),
            (parent, a),
        ),
        child(
            &teams.ada,
            "w3",
            (bob, &[Ability::Read, APPROVE]),
            (parent, a),
        ),
        child(&teams.ada, "w4", (bob, &[Ability::Read]), (parent, b)),
        child(&teams.ada, "w5", (bob, &[Ability::Read]), (plain, a)),
        child(&teams.ada, "w6", (bob, &[Ability::Read]), (foreign, a)),
        Grant::allow(
            teams.ada.governance().grant_id(b"w7"),
            bob,
            Rights::of(&[Ability::Read]),
            a,
        ),
        Grant::deny(
            teams.ada.governance().grant_id(b"w8"),
            bob,
            Rights::of(&[Ability::Read]),
            a,
        )
        .delegated_from(parent),
        // Replacing a grant the actor did not delegate: HR's own.
        Grant::allow(foreign, bob, Rights::of(&[Ability::Read]), a).delegated_from(parent),
    ];
    for grant in widened {
        refused_on(
            teams.ada.governance().grant(&grant),
            &teams.ada,
            grant.target(),
        );
    }
    // A subject delegating from a grant it does not hold refuses alike.
    let stolen = child(&teams.bob, "w9", (bob, &[Ability::Read]), (parent, a));
    refused_on(teams.bob.governance().grant(&stolen), &teams.bob, a);
    assert!(!reads(&teams.bob, teams.expense_a), "nothing landed");
    let held = teams.home.govern_read(|tx| tx.list_grants(a)).unwrap();
    assert!(held.iter().all(|grant| grant.subject() != bob));
}

#[test]
fn a_revoked_or_lapsed_parent_delegates_nothing() {
    let teams = teams();
    let a = GrantTarget::Scope(TEAM_A);
    let read = child(
        &teams.ada,
        "bob@a",
        (teams.bob.principal(), &[Ability::Read]),
        (teams.parent.id(), a),
    );
    let governance = teams.home.governance();
    let now = teams.home.clock().unwrap();
    governance.grant(&teams.parent.expiring_at(now)).unwrap();
    refused_on(teams.ada.governance().grant(&read), &teams.ada, a);
    governance.revoke(a, teams.parent.id()).unwrap();
    refused_on(teams.ada.governance().grant(&read), &teams.ada, a);
    assert!(!reads(&teams.bob, teams.expense_a));
}

#[test]
fn a_chain_deeper_than_the_delegation_bound_refuses_its_last_link() {
    let teams = teams();
    let a = GrantTarget::Scope(TEAM_A);
    let read = &[Ability::Read];
    let (mut holder, mut parent) = (teams.ada, teams.parent.id());
    for depth in 1..=MAX_DELEGATION_DEPTH + 1 {
        let next = staff(&teams.home, &format!("delegate-{depth}"), &[]);
        let link = child(&holder, &format!("link-{depth}"), (next, read), (parent, a)).delegable();
        let delegated = holder.governance().grant(&link);
        if depth <= MAX_DELEGATION_DEPTH {
            delegated.unwrap();
            assert!(
                reads(&teams.home.session(next).unwrap(), teams.expense_a),
                "{depth}"
            );
        } else {
            refused_on(delegated, &holder, a);
        }
        (holder, parent) = (teams.home.session(next).unwrap(), link.id());
    }
}

#[test]
fn a_fork_clamped_by_its_ceiling_delegates_only_what_the_clamp_left() {
    let teams = teams();
    let governance = teams.home.governance();
    let main = GrantTarget::Branch(MAIN);
    let lifecycle = Rights::of(&[Ability::Enter, Ability::Commit, Ability::Fork]);
    let on_main = governance.grant_id(b"ada@main");
    let ada = teams.ada.principal();
    governance
        .grant(&Grant::allow(on_main, ada, lifecycle, main).delegable())
        .unwrap();
    let ceiling = ForkGrantCeiling::at_most(Rights::of(&[Ability::Enter]));
    let draft = (teams.ada.branches())
        .fork("draft", DurabilityPolicy::PowerLossDurable, ceiling)
        .unwrap();
    teams.ada.branches().switch(draft).unwrap();
    assert!(teams
        .ada
        .governance()
        .revoke(GrantTarget::Branch(draft), on_main)
        .is_err());
    teams.ada.branches().switch(MAIN).unwrap();
    let on_draft = GrantTarget::Branch(draft);
    let bob = teams.bob.principal();
    let commit = child(
        &teams.ada,
        "bob@draft",
        (bob, &[Ability::Enter, Ability::Commit]),
        (on_main, on_draft),
    );
    refused_on(teams.ada.governance().grant(&commit), &teams.ada, on_draft);
    assert!(!teams.bob.can(Ability::Commit, on_draft).unwrap());
    let enter = child(
        &teams.ada,
        "bob@draft",
        (bob, &[Ability::Enter]),
        (on_main, on_draft),
    );
    teams.ada.governance().grant(&enter).unwrap();
    assert!(teams
        .home
        .govern_read(|tx| tx.list_grants(on_draft))
        .unwrap()
        .contains(&enter));
    assert!(!teams.bob.can(Ability::Commit, on_draft).unwrap());
}
