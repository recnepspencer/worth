//! Self-service governance changes home rows every branch shares, so a
//! row's protection is decided on `MAIN`'s head alone, by a principal able
//! to enter it: an edge or placement a fork holds protects no home row,
//! and a principal barred from `MAIN` is refused alike whether the row it
//! named exists or not. A principal is no group a protector may join or
//! leave, for its members would hold its every grant.

use worth_query_decl::{Ability, EntityId};
use worth_query_host::{GrantTarget, MAIN};
use worth_query_ops::OpsSessionExt;

use super::delegated_grants::{reads, refused_on, teams};
use super::fixture::org::{chart, organize, owner_grant, staff, OrgOp, Organize, STAFF, TEAM_A};
use super::fixture::text;

#[test]
fn a_manager_edge_on_a_fork_protects_no_home_row() {
    let chart = chart();
    let expense = GrantTarget::Entity(chart.expense.id());
    let bob = chart.bob.id();
    let read = owner_grant(&chart.home, "bob@expense", bob, &[Ability::Read], expense);
    let reorg = chart.fork("reorg");
    chart.manages(reorg, true);
    let hr = chart.hr.principal();
    {
        let ada = chart.on(chart.ada.id(), MAIN);
        let governance = &ada;
        refused_on(governance.revoke(expense, read.id()), &ada, expense);
        refused_on(governance.add_member(hr, chart.expense.id()), &ada, expense);
    }
    assert!(chart
        .home
        .govern_read(|tx| tx.list_grants(expense))
        .unwrap()
        .contains(&read));
    // Production authority can only be exercised from production.
    chart.manages(MAIN, true);
    let ada = chart.on(chart.ada.id(), reorg);
    assert!(ada.add_member(hr, chart.expense.id()).is_err());
    ada.branches().switch(MAIN).unwrap();
    ada.add_member(hr, chart.expense.id()).unwrap();
    ada.revoke(expense, read.id()).unwrap();
    assert!(!chart
        .home
        .govern_read(|tx| tx.list_grants(expense))
        .unwrap()
        .contains(&read));
}

#[test]
fn a_protector_barred_from_main_is_refused_alike_for_a_present_and_an_absent_row() {
    let teams = teams();
    let outsider = teams
        .home
        .govern(|tx| tx.set_principal(b"outsider", true))
        .unwrap()
        .0;
    let a = GrantTarget::Scope(TEAM_A);
    owner_grant(
        &teams.home,
        "outsider@a",
        outsider,
        &[Ability::Read, Ability::Protect],
        a,
    );
    let session = teams.home.session(outsider).unwrap();
    let bob = teams.bob.principal();
    let present = GrantTarget::Entity(teams.expense_a.id());
    let absent = GrantTarget::Entity(EntityId::new(teams.expense_a.id().table(), u64::MAX, 0));
    let mut grants = Vec::new();
    for (label, target) in [("bob@present", present), ("bob@absent", absent)] {
        let grant = owner_grant(&teams.home, label, bob, &[Ability::Read], target);
        refused_on(session.revoke(target, grant.id()), &session, target);
        grants.push(grant);
    }
    assert!(reads(&teams.bob, teams.expense_a), "nothing was revoked");
    // Entering main by right, the same protector revokes the present one.
    owner_grant(
        &teams.home,
        "outsider@main",
        outsider,
        &[Ability::Enter],
        GrantTarget::Branch(MAIN),
    );
    session.revoke(present, grants[0].id()).unwrap();
    assert!(!reads(&teams.bob, teams.expense_a));
}

#[test]
fn a_principal_is_no_group_a_protector_may_join() {
    let teams = teams();
    let hr = staff(&teams.home, "hr2", &[Ability::Read, Ability::Write]);
    let hr = teams.home.session(hr).unwrap();
    let ceo = staff(&teams.home, "ceo", &[]);
    let a = GrantTarget::Scope(TEAM_A);
    owner_grant(&teams.home, "ceo@a", ceo, &[Ability::Read], a);
    let ops = organize(
        &hr,
        Organize::ops(vec![
            OrgOp::PlaceEmployee {
                scope: None,
                who_bytes: ceo.to_le_bytes(),
                name: text("ceo"),
            },
            OrgOp::InsertTeam {
                scope: None,
                name: text("ops"),
            },
        ]),
    )
    .unwrap()
    .teams[0];
    let bob = teams.bob.principal();
    let staff_rows = GrantTarget::Scope(STAFF);
    owner_grant(
        &teams.home,
        "bob@staff",
        bob,
        &[Ability::Read, Ability::Protect],
        staff_rows,
    );
    let governance = &teams.bob;
    let as_ceo = GrantTarget::Entity(ceo);
    refused_on(governance.add_member(bob, ceo), &teams.bob, as_ceo);
    refused_on(governance.remove_member(bob, ceo), &teams.bob, as_ceo);
    assert!(
        !reads(&teams.bob, teams.expense_a),
        "Bob holds none of the CEO's grants"
    );
    // A group row Bob protects in the same scope, he may join.
    governance.add_member(bob, ops.id()).unwrap();
}
