//! A principal's authority posture names exactly what decides what it may
//! see on a branch: the authorization rows that reach it, its branch's
//! protection, the grant window boundaries its instant reached and, under
//! the suite's policy (which inherits through `OWNS`), the relation epoch
//! of the branch head. It is the spine's own function of the root, so a
//! view's posture is the one it was disclosed under, and a replay or a
//! checkpoint reopen reaches the same posture.

use std::sync::Arc;
use std::time::Duration;

use worth_authz::{
    Ability, BranchProtection, Comparison, FieldRef, Grant, GrantTarget, Hop, HopPredicate,
    PathRule, RebacPolicy, RelationKind, Rights,
};
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{AuthorityPosture, Sharing, MAIN};
use worth_store::RamDisk;
use worth_value::{Clock, ManualClock, Timestamp, Value};

use super::fixture::{
    admit, clock, labelled, open, principal, schema, schema_under, LABEL, LINK, OWNS, SCOPE,
};

const VIEWER: u64 = 1;

fn grant_id(slot: u64) -> EntityId {
    EntityId::new(TableId::new(94), slot, 0)
}

fn posture(home: &Home) -> AuthorityPosture {
    home.posture(MAIN, principal(VIEWER)).unwrap()
}

fn read_grant(slot: u64, to: EntityId) -> Grant {
    let rights = Rights::of(&[Ability::Read]);
    Grant::allow(grant_id(slot), to, rights, GrantTarget::Scope(SCOPE))
}

#[test]
fn a_posture_moves_with_what_decides_its_disclosure_and_nothing_else() {
    let home = super::fixture::home();
    admit(&home, principal(VIEWER), SCOPE, &[Ability::Read]);
    let (parent, child) = (labelled(&home, "parent", 1), labelled(&home, "child", 2));
    let (other, group) = (principal(2), principal(3));
    let changes: [(&str, bool, Box<dyn Fn(&Home)>); 9] = [
        (
            "a grant to another principal",
            false,
            Box::new(move |home| {
                home.act(MAIN, |tx| tx.grant(&read_grant(1, other)))
                    .unwrap();
            }),
        ),
        (
            "a row edit",
            false,
            Box::new(move |home| {
                let fields = vec![Value::text("renamed"), Value::Int(3)];
                home.act(MAIN, |tx| tx.put(child, LABEL, fields)).unwrap();
            }),
        ),
        (
            "a new entity",
            false,
            Box::new(|home| {
                labelled(home, "new", 4);
            }),
        ),
        (
            "a memo entry",
            false,
            Box::new(|home| {
                let fields = Some(vec![Value::Int(1)]);
                home.memo_put(grant_id(70), SchemaAspectId::new(1), fields)
                    .unwrap();
            }),
        ),
        (
            "the viewer joining a group",
            true,
            Box::new(move |home| {
                home.act(MAIN, |tx| tx.add_member(principal(VIEWER), group))
                    .unwrap();
            }),
        ),
        (
            "a grant to the viewer's group",
            true,
            Box::new(move |home| {
                home.act(MAIN, |tx| tx.grant(&read_grant(2, group)))
                    .unwrap();
            }),
        ),
        (
            "an edge the policy inherits through",
            true,
            Box::new(move |home| {
                home.act(MAIN, |tx| tx.relate(OWNS, child, parent)).unwrap();
            }),
        ),
        (
            "the branch's protection",
            true,
            Box::new(|home| {
                let protection = Sharing::Shared(BranchProtection::open().forbid_delete());
                home.set_sharing(MAIN, protection, None).unwrap();
            }),
        ),
        (
            "the viewer's grant revoked",
            true,
            Box::new(|home| {
                home.act(MAIN, |tx| tx.revoke(GrantTarget::Scope(SCOPE), grant_id(2)))
                    .unwrap();
            }),
        ),
    ];
    for (what, decides, change) in changes {
        let before = posture(&home);
        change(&home);
        assert_eq!(
            posture(&home) != before,
            decides,
            "{what} moves the posture exactly when it decides"
        );
    }
}

#[test]
fn a_view_keeps_the_posture_it_was_disclosed_under() {
    let home = super::fixture::home();
    admit(&home, principal(VIEWER), SCOPE, &[Ability::Read]);
    let view = home.view(MAIN, principal(VIEWER), None).unwrap();
    assert_eq!(view.posture().unwrap(), posture(&home));
    home.act(MAIN, |tx| tx.grant(&read_grant(3, principal(VIEWER))))
        .unwrap();
    assert_ne!(
        view.posture().unwrap(),
        posture(&home),
        "the view's root predates the grant"
    );
    let fresh = home.view(MAIN, principal(VIEWER), None).unwrap();
    assert_eq!(fresh.posture().unwrap(), posture(&home));
}

#[test]
fn a_grant_window_moves_the_posture_once_per_boundary_reached() {
    let clock: Arc<ManualClock> = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    let start = clock.wall().unwrap().unix_micros();
    let lapse = Timestamp::from_unix_micros(start + 10_000_000);
    let expiring = read_grant(4, principal(VIEWER)).expiring_at(lapse);
    home.act(MAIN, |tx| tx.grant(&expiring)).unwrap();
    let live = posture(&home);
    clock.advance(Duration::from_secs(5)).unwrap();
    assert_eq!(posture(&home), live, "no boundary reached yet");
    clock.advance(Duration::from_secs(5)).unwrap();
    let lapsed = posture(&home);
    assert_ne!(lapsed, live, "the grant lapsed");
    clock.advance(Duration::from_secs(60)).unwrap();
    assert_eq!(posture(&home), lapsed, "no further boundary");
}

#[test]
fn postures_survive_replay_and_checkpoint_reopen() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    admit(&home, principal(VIEWER), SCOPE, &[Ability::Read]);
    let (parent, child) = (labelled(&home, "parent", 1), labelled(&home, "child", 2));
    home.act(MAIN, |tx| tx.relate(OWNS, child, parent)).unwrap();
    let before = posture(&home);
    drop(home);
    let replayed = open(&disk, schema(), &clock);
    assert_eq!(
        posture(&replayed),
        before,
        "a replay reaches the same posture"
    );
    replayed.checkpoint().unwrap();
    drop(replayed);
    let reopened = open(&disk, schema(), &clock);
    assert_eq!(
        posture(&reopened),
        before,
        "a checkpoint reopen reaches the same posture"
    );
}

#[test]
fn the_posture_watch_is_told_of_authority_and_edge_moves_only() {
    let home = super::fixture::home();
    let (parent, child) = (labelled(&home, "parent", 1), labelled(&home, "child", 2));
    let watch = home.watch_posture();
    labelled(&home, "data", 3);
    assert!(
        watch.poll().unwrap().0.is_empty(),
        "a data commit moves no posture"
    );
    home.act(MAIN, |tx| tx.grant(&read_grant(5, principal(VIEWER))))
        .unwrap();
    home.act(MAIN, |tx| tx.relate(OWNS, child, parent)).unwrap();
    let (changes, missed) = watch.poll().unwrap();
    assert_eq!(missed, 0);
    let moved: Vec<_> = changes
        .iter()
        .map(|c| (c.authority, c.branches.clone()))
        .collect();
    assert_eq!(moved, vec![(true, vec![]), (false, vec![MAIN])]);
}

#[test]
fn editing_a_field_a_path_rule_compares_moves_the_posture() {
    // A ticket linked to an escalated incident (ranked 5 or more) that its
    // reader is linked to is withheld from that reader.
    let escalated = HopPredicate::new(FieldRef::new(LABEL, 1), Comparison::Ge, Value::Int(5));
    let rule = PathRule::deny(Rights::of(&[Ability::Read]))
        .hop(Hop::out(RelationKind::new(LINK)).when(escalated))
        .hop(Hop::out(RelationKind::new(LINK)));
    let home = open(
        &RamDisk::new(),
        schema_under(RebacPolicy::new().path(rule)),
        &clock(),
    );
    let ticket = labelled(&home, "ticket", 1);
    let incident = labelled(&home, "incident", 1);
    let reader = labelled(&home, "reader", 1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    home.act(MAIN, |tx| {
        tx.relate(LINK, ticket, incident)?;
        tx.relate(LINK, incident, reader)
    })
    .unwrap();
    let visible = |home: &Home| {
        let view = home.view(MAIN, reader, None).unwrap();
        view.get(ticket, LABEL).unwrap().is_some()
    };
    assert!(visible(&home));
    let before = home.posture(MAIN, reader).unwrap();
    let fields = vec![Value::text("incident"), Value::Int(9)];
    home.act(MAIN, |tx| tx.put(incident, LABEL, fields))
        .unwrap();
    assert!(
        !visible(&home),
        "the escalated incident withholds the ticket"
    );
    assert_ne!(
        home.posture(MAIN, reader).unwrap(),
        before,
        "the compared field decides disclosure"
    );
}

#[test]
fn a_path_rule_comparing_a_field_not_open_to_every_reader_is_refused() {
    use worth_authz::FieldPolicy;
    use worth_relational::{AspectDecl, Schema};
    let fields = [
        FieldPolicy::Open,
        FieldPolicy::Sensitive,
        FieldPolicy::Secret,
    ];
    let built = |index| {
        let compared =
            HopPredicate::new(FieldRef::new(LABEL, index), Comparison::Ge, Value::Int(5));
        let rule = PathRule::deny(Rights::of(&[Ability::Read]))
            .hop(Hop::out(RelationKind::new(LINK)).when(compared));
        Schema::builder()
            .table(super::fixture::NODE)
            .aspect(AspectDecl::fields(LABEL, super::fixture::NODE, &fields))
            .policy(RebacPolicy::new().path(rule))
            .build()
    };
    assert!(built(0).is_ok(), "an open field may decide a path");
    for index in [1, 2] {
        // Whether the rule holds would tell every reader it decides what
        // the field holds.
        assert!(matches!(
            built(index),
            Err(worth_relational::Error::Schema(_))
        ));
    }
}
