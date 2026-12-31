//! A principal revokes through its own session a grant on a target it
//! protects, or one it delegated itself; revoking a parent withdraws every
//! grant delegated below it and moves the live views those disclosed to
//! at once. A deny is no principal's delegation, whatever grant it hangs
//! under. A caller that may not revoke learns nothing: a hidden grant
//! and one never written refuse identically. A principal protecting a
//! group's row manages its members, through the spine's one membership.

use worth_query_decl::{Ability, Rights};
use worth_query_host::{Grant, GrantTarget, Pace, RefusalKind, Session};

use super::delegated_grants::{child, reads, refused_on, teams, Teams};
use super::fixture::org::{organize, owner_grant, staff, Expenses, Org, Team, TEAM_A};
use super::fixture::{text, Held, Seen};

/// Ada delegates team A's reads to Bob; Bob's live list of expenses shows
/// team A's one.
fn delegated() -> (Teams, Grant, Held<Org, Expenses>) {
    let teams = teams();
    let a = GrantTarget::Scope(TEAM_A);
    let read = child(
        &teams.ada,
        "bob@a",
        (teams.bob.principal(), &[Ability::Read]),
        (teams.parent.id(), a),
    );
    teams.ada.governance().grant(&read).unwrap();
    let mut live = Held::new(teams.bob.live(Expenses, Pace::immediate()).unwrap());
    assert_eq!(live.poll(), Seen::Rows(1));
    (teams, read, live)
}

/// A principal holding the protect right on team A's rows, and its session.
fn protector(teams: &Teams, name: &str) -> Session<Org> {
    let who = staff(&teams.home, name, &[]);
    owner_grant(
        &teams.home,
        &format!("{name}@a"),
        who,
        &[Ability::Protect],
        GrantTarget::Scope(TEAM_A),
    );
    teams.home.session(who).unwrap()
}

#[test]
fn revoking_the_parent_withdraws_the_delegated_grant_and_wakes_its_holder() {
    let (teams, _, mut live) = delegated();
    let carol = protector(&teams, "carol");
    carol
        .governance()
        .revoke(GrantTarget::Scope(TEAM_A), teams.parent.id())
        .unwrap();
    assert_eq!(
        live.poll(),
        Seen::Rows(0),
        "the child's holder moved at once"
    );
    assert!(!reads(&teams.bob, teams.expense_a));
    assert!(
        reads(&teams.ada, teams.expense_a),
        "Ada keeps her own plain read"
    );
}

#[test]
fn a_grantor_revokes_what_it_delegated_and_its_holder_cannot() {
    let (teams, read, mut live) = delegated();
    let a = GrantTarget::Scope(TEAM_A);
    refused_on(teams.bob.governance().revoke(a, read.id()), &teams.bob, a);
    assert_eq!(live.poll(), Seen::Quiet);
    teams.ada.governance().revoke(a, read.id()).unwrap();
    assert_eq!(live.poll(), Seen::Rows(0));
    // The parent itself is the owner's to revoke, never its holder's.
    refused_on(
        teams.ada.governance().revoke(a, teams.parent.id()),
        &teams.ada,
        a,
    );
    assert!(reads(&teams.ada, teams.expense_a));
}

#[test]
fn a_deny_the_owner_hangs_under_a_grant_is_never_its_holders_to_revoke() {
    let (teams, _, _) = delegated();
    let a = GrantTarget::Scope(TEAM_A);
    let id = teams.home.governance().grant_id(b"bob@a-denied");
    let bob = teams.bob.principal();
    let deny = Grant::deny(id, bob, Rights::of(&[Ability::Read]), a);
    let deny = deny.delegated_from(teams.parent.id());
    teams.home.governance().grant(&deny).unwrap();
    assert!(!reads(&teams.bob, teams.expense_a));
    refused_on(teams.ada.governance().revoke(a, id), &teams.ada, a);
    assert!(!reads(&teams.bob, teams.expense_a), "the deny stands");
}

#[test]
fn an_unauthorized_revoke_of_a_hidden_grant_answers_as_of_a_grant_never_written() {
    let (teams, read, mut live) = delegated();
    let a = GrantTarget::Scope(TEAM_A);
    let eve = teams.home.session(staff(&teams.home, "eve", &[])).unwrap();
    let never = eve.governance().grant_id(b"never written");
    let refusals: Vec<_> = [teams.parent.id(), read.id(), never]
        .into_iter()
        .map(|grant| eve.governance().revoke(a, grant).unwrap_err())
        .collect();
    for refusal in &refusals {
        assert_eq!(refusal.kind(), RefusalKind::Authz);
    }
    let normalized = |error: &worth_query_host::Error| {
        let worth_query_host::Error::Authz(refusal) = error else {
            panic!("{error:?}");
        };
        (**refusal).clone()
    };
    let first = normalized(&refusals[0]);
    assert!(refusals.iter().all(|refusal| normalized(refusal) == first));
    assert_eq!(
        refusals[0].to_string(),
        refusals[2].to_string(),
        "the hidden and the absent grant are told alike"
    );
    assert_eq!(live.poll(), Seen::Quiet, "nothing was revoked");
    assert!(reads(&teams.bob, teams.expense_a));
}

#[test]
fn a_protector_of_a_groups_row_manages_its_members() {
    let teams = teams();
    let hr = teams
        .home
        .session(staff(&teams.home, "hr2", &[Ability::Read, Ability::Write]))
        .unwrap();
    let ops = organize(&hr, |w| w.insert(Team { name: text("ops") })).unwrap();
    let team = GrantTarget::Entity(ops.id());
    let carol = teams
        .home
        .session(staff(&teams.home, "carol", &[]))
        .unwrap();
    owner_grant(
        &teams.home,
        "carol@ops",
        carol.principal(),
        &[Ability::Read, Ability::Protect],
        team,
    );
    let reads_a = Rights::of(&[Ability::Read]);
    let id = teams.home.governance().grant_id(b"ops@a");
    let group_grant = Grant::allow(id, ops.id(), reads_a, GrantTarget::Scope(TEAM_A));
    teams.home.governance().grant(&group_grant).unwrap();
    let bob = teams.bob.principal();
    refused_on(
        teams.ada.governance().add_member(bob, ops.id()),
        &teams.ada,
        team,
    );
    assert!(!reads(&teams.bob, teams.expense_a));
    carol.governance().add_member(bob, ops.id()).unwrap();
    assert!(
        reads(&teams.bob, teams.expense_a),
        "the group's grant reaches its member"
    );
    refused_on(
        teams.ada.governance().remove_member(bob, ops.id()),
        &teams.ada,
        team,
    );
    carol.governance().remove_member(bob, ops.id()).unwrap();
    assert!(!reads(&teams.bob, teams.expense_a));
}
