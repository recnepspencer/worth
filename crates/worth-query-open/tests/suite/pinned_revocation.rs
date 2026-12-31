//! A revocation reaches snapshots pinned before it, and the disclosure
//! fingerprint names only authority: a pinned snapshot drops revoked rows
//! and sensitive fields at its next read, unrelated commits leave every
//! fingerprint byte-identical, and a grant, a revocation or a lapsing
//! window moves it.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;
use worth_query_ops::OpsSessionExt;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_decl::lowering::Disclosed;
use worth_query_decl::{Ability, EntityRef, Rights, Timestamp};
use worth_query_host::{Acted, Error, Grant, GrantTarget, Home, Run, Session, SnapshotRead};
use worth_query_open::ManualClock;

use super::fixture::{
    editor_home, grant, open_on, principal, text, Cad, CadOp, CadOps, DeletePart, EditCad, Part,
    EDITOR, SCOPE, VIEWER,
};

/// An editor's parts and an analyst who reads them, sensitive cost
/// included, through a separate sensitive grant.
fn analyst_world(parts: usize) -> (Home<Cad>, Session<Cad>, Session<Cad>, Vec<EntityRef<Part>>) {
    let (home, editor) = editor_home();
    let ops = (0..parts)
        .map(|i| CadOp::InsertPart {
            scope: None,
            name: text(&format!("p{i}")),
            x: i as i64,
            y: 1,
            cost: None,
            notes: None,
        })
        .collect();
    let (res, _) = editor
        .act(Run::fresh(EditCad {
            batch: CadOps { ops },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let ids = res.parts;
    let analyst = principal(&home, "analyst", VIEWER);
    let sensitive = &[Ability::ReadSensitive];
    grant(
        &home,
        ("analyst-sensitive", analyst),
        sensitive,
        GrantTarget::Scope(SCOPE),
    );
    let analyst = home.session(analyst).unwrap();
    (home, editor, analyst, ids)
}

fn revoke(home: &Home<Cad>, label: &str) {
    revoke_on(home, label, GrantTarget::Scope(SCOPE));
}

fn revoke_on(home: &Home<Cad>, label: &str, target: GrantTarget) {
    let id = worth_query_host::grant_named(label.as_bytes());
    home.govern(|tx| tx.revoke(target, id)).unwrap();
}

#[test]
fn a_snapshot_pinned_before_a_revocation_withholds_every_revoked_sensitive_field_at_once() {
    let (home, _editor, analyst, ids) = analyst_world(180);
    let pinned = analyst.pin().unwrap();
    let visible = |ids: &[EntityRef<Part>]| {
        ids.iter()
            .filter(|id| {
                let row = pinned.view(**id).unwrap();
                matches!(row.cost, Disclosed::Present(_))
            })
            .count()
    };
    assert_eq!(visible(&ids), 180);
    revoke(&home, "analyst-sensitive");
    assert_eq!(
        visible(&ids),
        0,
        "the pinned snapshot still disclosed revoked fields"
    );
    // The open fields stay readable: the revocation narrowed, it did not
    // close the snapshot.
    assert_eq!(pinned.view(ids[0]).unwrap().x, 0);
}

#[test]
fn a_snapshot_pinned_before_a_revocation_answers_a_revoked_row_exactly_as_an_absent_one() {
    let (home, editor, analyst, ids) = analyst_world(1);
    let (ghost, _) = editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("ghost"),
            x: 9,
            y: 9,
        }))
        .and_then(Acted::executed)
        .unwrap();
    editor
        .act(Run::fresh(DeletePart { part: ghost }))
        .and_then(Acted::executed)
        .unwrap();
    let pinned = analyst.pin().unwrap();
    assert!(pinned.exists(ids[0]).unwrap());
    // The analyst's row grant goes; its branch grant, which discloses no
    // row, still lets it enter, so the snapshot keeps answering.
    revoke(&home, "analyst");
    let revoked = pinned.view(ids[0]).map(|_| ());
    let absent = pinned.view(ghost).map(|_| ());
    assert!(
        matches!(revoked, Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound),
        "{revoked:?}"
    );
    assert_eq!(
        format!("{:?}", revoked.unwrap_err().spec()),
        format!("{:?}", absent.unwrap_err().spec()),
        "a revoked row refuses exactly as an absent one"
    );
    assert!(!pinned.exists(ids[0]).unwrap());
    assert!(pinned
        .query(super::fixture::PartsByName)
        .unwrap()
        .rows()
        .is_empty());
}

#[test]
fn unrelated_commits_leave_the_disclosure_fingerprint_byte_identical() {
    let (_home, editor, analyst, _ids) = analyst_world(3);
    let pinned = analyst.pin().unwrap();
    let before = pinned.disclosure_fingerprint().unwrap();
    for i in 0..5 {
        editor
            .act(Run::fresh(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text(&format!("late{i}")),
                x: i,
                y: i,
            }))
            .and_then(Acted::executed)
            .unwrap();
    }
    let later = analyst.pin().unwrap();
    assert_ne!(later.commit(), pinned.commit());
    assert_eq!(
        later.disclosure_fingerprint().unwrap().bytes(),
        before.bytes()
    );
    assert_eq!(
        pinned.disclosure_fingerprint().unwrap().bytes(),
        before.bytes()
    );
    assert_ne!(
        editor.pin().unwrap().disclosure_fingerprint().unwrap(),
        before,
        "another principal's posture is its own"
    );
}

#[test]
fn a_grant_or_a_revocation_moves_the_disclosure_fingerprint_at_once() {
    let (home, _editor, analyst, _ids) = analyst_world(1);
    let pinned = analyst.pin().unwrap();
    let initial = pinned.disclosure_fingerprint().unwrap();
    revoke(&home, "analyst-sensitive");
    let revoked = pinned.disclosure_fingerprint().unwrap();
    assert_ne!(
        revoked, initial,
        "a revocation moves even a pinned snapshot's posture"
    );
    grant(
        &home,
        ("analyst-sensitive", analyst.principal()),
        &[Ability::ReadSensitive],
        GrantTarget::Scope(SCOPE),
    );
    let regranted = analyst.pin().unwrap().disclosure_fingerprint().unwrap();
    assert_ne!(regranted, revoked);
    assert_ne!(
        regranted, initial,
        "an epoch never repeats, even for equal authority"
    );
}

#[test]
fn a_lapsing_grant_window_moves_the_fingerprint_and_reaches_a_pinned_snapshot() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    let config = super::fixture::config_at(clock.clone());
    let home = open_on(
        worth_query_open::RamMedia::new(&worth_query_open::RamDisk::new()),
        config,
    );
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let (bolt, _) = editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let temp = home.govern(|tx| tx.set_principal(b"temp", true)).unwrap().0;
    let lapse = Timestamp::from_unix_micros(11_000_000);
    let id = worth_query_host::grant_named(b"temp");
    let rights = Rights::of(&[Ability::Read]);
    let window = Grant::allow(id, temp, rights, GrantTarget::Scope(SCOPE)).expiring_at(lapse);
    home.govern(|tx| tx.grant(&window)).unwrap();
    grant(
        &home,
        ("temp@main", temp),
        &[],
        GrantTarget::Branch(worth_query_host::MAIN),
    );
    let temp = home.session(temp).unwrap();
    let pinned = temp.pin().unwrap();
    let before = pinned.disclosure_fingerprint().unwrap();
    assert!(pinned.exists(bolt).unwrap());
    clock.advance(Duration::from_secs(5)).unwrap();
    assert_eq!(
        pinned.disclosure_fingerprint().unwrap(),
        before,
        "the window is still open"
    );
    clock.advance(Duration::from_secs(6)).unwrap();
    assert_ne!(pinned.disclosure_fingerprint().unwrap(), before);
    assert!(
        !pinned.exists(bolt).unwrap(),
        "a lapsed window still disclosed a pinned row"
    );
}

#[test]
fn revoking_enter_closes_snapshots_and_change_streams_already_open() {
    let (home, editor, analyst, ids) = analyst_world(1);
    let pinned = analyst.pin().unwrap();
    let mut stream = analyst.changes().unwrap();
    assert!(pinned.exists(ids[0]).unwrap());
    // Its row grant stays; only entering main goes.
    revoke_on(
        &home,
        "analyst@main",
        GrantTarget::Branch(worth_query_host::MAIN),
    );
    editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("late"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert!(barred(pinned.view(ids[0]).map(drop)));
    assert!(barred(stream.poll().map(drop)));
}

fn barred(refused: Result<(), Error>) -> bool {
    matches!(refused.as_ref().map_err(worth_query_runtime::error_inner), Err(worth_query_runtime::ErrorInner::Authz(denied))
        if matches!(**denied, worth_authz::Error::MissingRight { ability: Ability::Enter, .. }))
}

#[test]
fn revoking_enter_refuses_a_poll_with_nothing_new_to_deliver() {
    let (home, _editor, analyst, _ids) = analyst_world(1);
    let mut stream = analyst.changes().unwrap();
    // The revocation is the only commit, and it discloses nothing to the
    // analyst: the stream has no commit to deliver.
    revoke_on(
        &home,
        "analyst@main",
        GrantTarget::Branch(worth_query_host::MAIN),
    );
    let polled = stream.poll();
    let shown = format!("{polled:?}");
    assert!(barred(polled.map(drop)), "{shown}");
}

#[test]
fn revoking_enter_refuses_a_poll_of_a_stream_that_lagged() {
    let home = open_on(
        worth_query_open::RamMedia::new(&worth_query_open::RamDisk::new()),
        super::fixture::config().delivery(worth_query_open::DeliveryPolicy {
            live_capacity: NonZeroUsize::MIN,
            ..Default::default()
        }),
    );
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let analyst = home.session(principal(&home, "analyst", VIEWER)).unwrap();
    let mut stream = analyst.changes().unwrap();
    for name in ["bolt", "nut"] {
        editor
            .act(Run::fresh(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text(name),
                x: 1,
                y: 1,
            }))
            .and_then(Acted::executed)
            .unwrap();
    }
    revoke_on(
        &home,
        "analyst@main",
        GrantTarget::Branch(worth_query_host::MAIN),
    );
    let polled = stream.poll();
    let shown = format!("{polled:?}");
    assert!(barred(polled.map(drop)), "{shown}");
}
