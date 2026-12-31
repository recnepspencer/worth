//! A program declaring a principal entity mints each principal as a row id
//! of it: an action places the principal on a branch under that very id,
//! and relations between placed principals decide path rules on that
//! branch alone. The principal's standing is the home's and never rewinds:
//! deleting or undoing its row takes only the placement and its edges.

use worth_query_decl::lowering::WorthEntity;
use worth_query_decl::{Ability, EntityRef};
use worth_query_host::{
    GrantTarget, Pace, PrincipalStatus, RefusalKind, Session, SnapshotRead, MAIN,
};
use worth_query_ops::OpsReadExt;

use super::fixture::org::{
    chart, organize, owner_grant, staff, Employee, Expenses, Manages, Org, OrgOp, Organize,
    SubmittedBy, TEAM_B,
};
use super::fixture::{text, Held, Seen};

fn expenses(session: &Session<Org>) -> Held<Org, Expenses> {
    let mut live = Held::new(session.live(Expenses, Pace::immediate()).unwrap());
    assert_eq!(live.poll(), Seen::Rows(0), "nothing reaches the reader yet");
    live
}

#[test]
fn a_registered_principal_is_minted_as_a_row_id_of_the_principal_entity() {
    let chart = chart();
    let found = worth_query_ops::OpsHome::new(&chart.home)
        .governance()
        .find_principal(b"ada")
        .unwrap();
    assert_eq!(found, (chart.ada.id(), PrincipalStatus::Active));
    assert_eq!(chart.ada.id().table(), Employee::ENTITY.table());
    let pin = chart.hr.pin().unwrap();
    assert_eq!(pin.view(chart.ada).unwrap().name, text("ada"));
    assert!(pin.edge::<SubmittedBy>(chart.expense, chart.bob).unwrap());
}

#[test]
fn a_principal_row_is_only_placed_under_a_registered_principal() {
    let chart = chart();
    let inserted = organize(
        &chart.hr,
        Organize::one(OrgOp::InsertEmployeeRaw {
            scope: None,
            name: text("eve"),
        }),
    );
    assert!(
        matches!(inserted, Err(ref e) if e.code() == "HOST_UNSUPPORTED"),
        "{inserted:?}"
    );
    let stranger = worth_query_ops::OpsHome::new(&chart.home)
        .governance()
        .find_principal(b"eve")
        .unwrap()
        .0;
    let placed = organize(
        &chart.hr,
        Organize::one(OrgOp::PlaceEmployee {
            scope: None,
            who_bytes: stranger.to_le_bytes(),
            name: text("eve"),
        }),
    );
    assert!(
        matches!(placed, Err(ref __e) if __e.not_found() == Some(stranger)),
        "{placed:?}"
    );
    let twice = organize(
        &chart.hr,
        Organize::one(OrgOp::PlaceEmployee {
            scope: None,
            who_bytes: chart.ada.id().to_le_bytes(),
            name: text("ada"),
        }),
    );
    assert!(
        twice.is_err(),
        "a placed principal is placed once: {twice:?}"
    );
}

#[test]
fn a_principal_placed_out_of_sight_refuses_as_one_never_registered() {
    let chart = chart();
    let ops = staff(&chart.home, "ops", &[]);
    let edits = &[Ability::Read, Ability::Write];
    owner_grant(&chart.home, "ops@b", ops, edits, GrantTarget::Scope(TEAM_B));
    let ops = chart.home.session(ops).unwrap();
    let ceo = staff(&chart.home, "ceo", &[]);
    organize(
        &ops,
        Organize::one(OrgOp::PlaceEmployee {
            scope: Some(TEAM_B.get()),
            who_bytes: ceo.to_le_bytes(),
            name: text("ceo"),
        }),
    )
    .unwrap();
    let stranger = worth_query_ops::OpsHome::new(&chart.home)
        .governance()
        .find_principal(b"nobody")
        .unwrap()
        .0;
    // HR sees nothing in team B: the placed principal and the one never
    // registered refuse alike, each naming only the id HR named.
    for named in [ceo, stranger] {
        let placed = organize(
            &chart.hr,
            Organize::one(OrgOp::PlaceEmployee {
                scope: None,
                who_bytes: named.to_le_bytes(),
                name: text("ceo"),
            }),
        );
        assert!(
            matches!(placed, Err(ref __e) if __e.not_found() == Some(named)),
            "{placed:?}"
        );
    }
    // A writer who sees the row is told it is placed already.
    let twice = organize(
        &ops,
        Organize::one(OrgOp::PlaceEmployee {
            scope: Some(TEAM_B.get()),
            who_bytes: ceo.to_le_bytes(),
            name: text("ceo"),
        }),
    );
    assert!(
        matches!(twice, Err(ref error) if !matches!(error, e if e.category() == worth_query_host::ErrorKind::NotFound)),
        "{twice:?}"
    );
}

#[test]
fn a_manager_edge_on_a_fork_grants_approval_there_alone() {
    let chart = chart();
    let reorg = chart.fork("reorg");
    chart.manages(reorg, true);
    let (on_reorg, on_main) = (
        chart.on(chart.ada.id(), reorg),
        chart.on(chart.ada.id(), MAIN),
    );
    let hr_on_reorg = chart.on(chart.hr.principal(), reorg);
    assert!(hr_on_reorg
        .pin()
        .unwrap()
        .edge::<Manages>(chart.ada, chart.bob)
        .unwrap());
    assert!(!chart
        .hr
        .pin()
        .unwrap()
        .edge::<Manages>(chart.ada, chart.bob)
        .unwrap());
    let refused = chart.approve(&on_main);
    assert_eq!(refused.map_err(|e| e.kind()), Err(RefusalKind::Authz));
    chart.approve(&on_reorg).unwrap();
    assert!(
        on_reorg
            .pin()
            .unwrap()
            .view(chart.expense)
            .unwrap()
            .approved
    );
    assert!(matches!(
        on_main.pin().unwrap().view(chart.expense),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound));
    chart.manages(reorg, false);
    let revoked = chart.approve(&on_reorg);
    assert_eq!(revoked.map_err(|e| e.kind()), Err(RefusalKind::Authz));
}

#[test]
fn a_manager_edge_wakes_live_reads_on_its_branch_and_leaves_other_branches_quiet() {
    let chart = chart();
    let reorg = chart.fork("reorg");
    let (on_reorg, on_main) = (
        chart.on(chart.ada.id(), reorg),
        chart.on(chart.ada.id(), MAIN),
    );
    let (mut reorg_live, mut main_live) = (expenses(&on_reorg), expenses(&on_main));
    chart.manages(reorg, true);
    assert_eq!(
        reorg_live.poll(),
        Seen::Rows(1),
        "the new edge discloses Bob's expense"
    );
    assert_eq!(main_live.poll(), Seen::Quiet, "main's edges did not move");
    chart.manages(reorg, false);
    assert_eq!(
        reorg_live.poll(),
        Seen::Rows(0),
        "the removed edge withdraws it"
    );
    assert_eq!(main_live.poll(), Seen::Quiet);
}

#[test]
fn deleting_a_placed_principal_keeps_its_standing_and_drops_its_edges() {
    let chart = chart();
    organize(
        &chart.hr,
        Organize::one(OrgOp::RelateManages {
            manager: chart.ada,
            report: chart.bob,
        }),
    )
    .unwrap();
    let ada = chart.on(chart.ada.id(), MAIN);
    chart.approve(&ada).unwrap();
    organize(
        &chart.hr,
        Organize::one(OrgOp::DeleteEmployee {
            employee: chart.ada,
        }),
    )
    .unwrap();
    let pin = chart.hr.pin().unwrap();
    assert!(
        matches!(pin.view(chart.ada), Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound)
    );
    assert!(pin
        .neighbors_in::<Manages>(chart.bob, 8)
        .unwrap()
        .steps()
        .is_empty());
    let governance = worth_query_ops::OpsHome::new(&chart.home).governance();
    let found = governance.find_principal(b"ada").unwrap();
    assert_eq!(found, (chart.ada.id(), PrincipalStatus::Active));
    // Ada still acts as herself, holding only what her grants say.
    assert!(ada.pin().is_ok());
    let refused = chart.approve(&ada);
    assert_eq!(refused.map_err(|e| e.kind()), Err(RefusalKind::Authz));
    // Placed again under the same id, her standing is the one she kept.
    let again = organize(
        &chart.hr,
        Organize::one(OrgOp::PlaceEmployee {
            scope: None,
            who_bytes: chart.ada.id().to_le_bytes(),
            name: text("ada"),
        }),
    )
    .unwrap()
    .employees[0];
    assert_eq!(again.id(), chart.ada.id());
}

#[test]
fn undoing_a_placement_rewinds_the_row_and_never_the_principal() {
    let chart = chart();
    let carol = staff(&chart.home, "carol", &[]);
    let governance = worth_query_ops::OpsHome::new(&chart.home).governance();
    governance.deactivate_principal(carol).unwrap();
    let carol_ref = EntityRef::<Employee>::new(carol).unwrap();
    organize(
        &chart.hr,
        Organize::ops(vec![
            OrgOp::PlaceEmployee {
                scope: None,
                who_bytes: carol.to_le_bytes(),
                name: text("carol"),
            },
            OrgOp::RelateManages {
                manager: carol_ref,
                report: chart.bob,
            },
        ]),
    )
    .unwrap();
    assert!(chart.hr.pin().unwrap().view(carol_ref).is_ok());
    chart
        .hr
        .history()
        .undo(&chart.hr.branch_head().unwrap())
        .unwrap();
    let pin = chart.hr.pin().unwrap();
    assert!(
        matches!(pin.view(carol_ref), Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound)
    );
    assert!(pin
        .neighbors_in::<Manages>(chart.bob, 8)
        .unwrap()
        .steps()
        .is_empty());
    let found = governance.find_principal(b"carol").unwrap();
    assert_eq!(
        found,
        (carol, PrincipalStatus::Suspended),
        "the suspension stands"
    );
    chart
        .hr
        .history()
        .redo(&chart.hr.branch_head().unwrap())
        .unwrap();
    assert!(chart.hr.pin().unwrap().view(carol_ref).is_ok());
    assert_eq!(
        governance.find_principal(b"carol").unwrap().1,
        PrincipalStatus::Suspended
    );
}

mod ordered;
