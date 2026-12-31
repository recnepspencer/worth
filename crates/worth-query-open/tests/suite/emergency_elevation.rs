//! Break glass through the front door: a responder holding break-glass on
//! `MAIN` elevates itself for a bounded time with a reason. Every handle it
//! holds (a pinned snapshot, a memoized reading, a live fold, a live page,
//! the posture watch) moves with the elevation and again when it lapses on the home
//! clock with no commit; setting the clock back never restores it, no
//! revert takes back the commit that audits it, and it never follows its
//! holder onto another branch.

use crate::suite::one_job::AskOnce;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use worth_query_ops::BreakGlassReason;

use worth_query_decl::{Ability, Rights, ScopeKey, Timestamp};
use worth_query_host::{
    Acted, GrantTarget, LivePage, Pace, PinnedSnapshot, Run, SnapshotRead, MAIN,
};
use worth_query_open::{Clock, RamDisk, RamMedia};
use worth_query_ops::BreakGlassRequest;
use worth_value::MonotonicInstant;

use super::fixture::{
    grant, open_on, principal, Cad, Count, Held, Part, PartCount, PartsByName, EDITOR, SCOPE,
    VIEWER,
};

/// The partition only the editor is granted.
const SEALED: ScopeKey = ScopeKey::__from_raw_storage(1);

/// A wall clock a test sets anywhere, backwards included.
struct SetClock(AtomicI64);

impl SetClock {
    fn shift(&self, by: Duration, forward: bool) {
        let micros = i64::try_from(by.as_micros()).unwrap();
        self.0
            .fetch_add(if forward { micros } else { -micros }, Ordering::SeqCst);
    }
}

impl Clock for SetClock {
    fn monotonic(&self) -> MonotonicInstant {
        MonotonicInstant::from_nanos(0)
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        Ok(Timestamp::from_unix_micros(self.0.load(Ordering::SeqCst)))
    }
}

/// How many parts the fold counts as of a poll now.
fn count(fold: &mut LivePage<Cad, PartsByName>) -> u64 {
    fold.poll().unwrap();
    fold.folded().unwrap().count
}

/// A memoized count of the parts the snapshot's reader may see.
fn counted(snapshot: &PinnedSnapshot<Cad>) -> u64 {
    snapshot.once::<PartCount>(Count::Page).unwrap()
}

#[test]
fn an_elevation_moves_every_handle_and_lapses_for_good_with_no_commit() {
    let clock = Arc::new(SetClock(AtomicI64::new(1_000_000)));
    let config = super::fixture::config_at(clock.clone());
    let home = open_on(RamMedia::new(&RamDisk::new()), config);
    let editor = principal(&home, "editor", EDITOR);
    grant(
        &home,
        ("editor sealed", editor),
        EDITOR,
        GrantTarget::Scope(SEALED),
    );
    let editor = home.session(editor).unwrap();
    let responder = principal(&home, "responder", VIEWER);
    grant(
        &home,
        ("responder breaks glass", responder),
        &[Ability::BreakGlass],
        GrantTarget::Branch(MAIN),
    );
    editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("public"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let (sealed, _) = editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: Some((SEALED).get()),
            name: crate::suite::fixture::text("incident"),
            x: 2,
            y: 2,
        }))
        .and_then(Acted::executed)
        .unwrap();

    let session = home.session(responder).unwrap();
    let pinned = session.pin().unwrap();
    let live = session.live(PartsByName, Pace::immediate()).unwrap();
    let mut aggregate = live.with_fold(Part::X);
    let mut watch = Held::new(session.live(PartsByName, Pace::immediate()).unwrap());
    let postures = worth_query_ops::OpsHome::new(&home)
        .governance()
        .watch_postures()
        .unwrap();
    assert_eq!(watch.delivered(), Some(1));
    assert!(!pinned.exists(sealed).unwrap());
    assert_eq!(counted(&pinned), 1);

    let request = BreakGlassRequest {
        principal: responder,
        branch: MAIN,
        target: GrantTarget::Scope(SEALED),
        rights: Rights::of(&[Ability::Read]),
        purpose: None,
        ttl: Duration::from_secs(60),
        reason: BreakGlassReason::new("incident 7: on-call needs the sealed part").unwrap(),
    };
    let elevation = worth_query_ops::OpsHome::new(&home)
        .governance()
        .activate_break_glass(&request)
        .unwrap();
    assert!(
        !postures.poll().unwrap().0.is_empty(),
        "the posture watch is told"
    );
    assert!(
        pinned.exists(sealed).unwrap(),
        "the pinned snapshot is refenced"
    );
    assert_eq!(counted(&pinned), 2, "the memo is re-decided");
    assert_eq!(count(&mut aggregate), 2);
    assert_eq!(watch.delivered(), Some(2));
    let audits = worth_query_ops::OpsHome::new(&home)
        .governance()
        .break_glass_audits()
        .unwrap();
    assert_eq!(audits.len(), 1);
    assert_eq!(audits[0].principal, responder);
    assert_eq!(
        audits[0].reason,
        "incident 7: on-call needs the sealed part"
    );

    clock.shift(Duration::from_secs(61), true);
    let head = editor.pin().unwrap().commit();
    assert!(!pinned.exists(sealed).unwrap(), "lapsed with no commit");
    assert_eq!(counted(&pinned), 1);
    assert!(!session.pin().unwrap().exists(sealed).unwrap());
    assert_eq!(count(&mut aggregate), 1);
    assert_eq!(watch.delivered(), Some(1));

    clock.shift(Duration::from_secs(30), false);
    assert!(
        !session.pin().unwrap().exists(sealed).unwrap(),
        "never restored"
    );
    assert_eq!(count(&mut aggregate), 1);

    let audit_commit = elevation.receipt.commit().unwrap();
    let reverted = editor.branches().revert_commit(audit_commit);
    assert!(
        matches!(reverted, Err(ref e) if e.code().starts_with("REL_")),
        "{reverted:?}"
    );
    assert_eq!(editor.pin().unwrap().commit(), head);
}

#[test]
fn breaking_glass_needs_the_ability_on_the_branch() {
    let home = super::fixture::ram_home();
    let viewer = principal(&home, "viewer", VIEWER);
    let request = BreakGlassRequest {
        principal: viewer,
        branch: MAIN,
        target: GrantTarget::Scope(SEALED),
        rights: Rights::of(&[Ability::Read]),
        purpose: None,
        ttl: Duration::from_secs(60),
        reason: BreakGlassReason::new("curiosity").unwrap(),
    };
    let refused = worth_query_ops::OpsHome::new(&home)
        .governance()
        .activate_break_glass(&request);
    assert!(
        matches!(refused, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{refused:?}"
    );
    assert!(worth_query_ops::OpsHome::new(&home)
        .governance()
        .break_glass_audits()
        .unwrap()
        .is_empty());
}

#[test]
fn an_elevation_on_one_branch_never_follows_its_holder_onto_another() {
    let home = super::fixture::ram_home();
    let editor = principal(&home, "editor", EDITOR);
    let sealed = ("editor sealed", editor);
    grant(&home, sealed, EDITOR, GrantTarget::Scope(SEALED));
    let editor = home.session(editor).unwrap();
    for scope in [SCOPE, SEALED] {
        editor
            .act(Run::fresh(crate::suite::fixture::InsertPart {
                scope: Some((scope).get()),
                name: crate::suite::fixture::text("part"),
                x: 1,
                y: 1,
            }))
            .and_then(Acted::executed)
            .unwrap();
    }
    let feature = editor.branches().create("feature").unwrap();
    let responder = principal(&home, "responder", VIEWER);
    let glass = ("responder breaks glass", responder);
    grant(
        &home,
        glass,
        &[Ability::BreakGlass],
        GrantTarget::Branch(MAIN),
    );
    let on_feature = ("responder@feature", responder);
    grant(&home, on_feature, VIEWER, GrantTarget::Branch(feature));
    let session = home.session(responder).unwrap();
    let mut aggregate = session
        .live(PartsByName, Pace::immediate())
        .unwrap()
        .with_fold(Part::X);
    let request = BreakGlassRequest {
        principal: responder,
        branch: MAIN,
        target: GrantTarget::Scope(SEALED),
        rights: Rights::of(&[Ability::Read]),
        purpose: None,
        ttl: Duration::from_secs(60),
        reason: BreakGlassReason::new("incident 8: on-call needs the sealed part").unwrap(),
    };
    grant(
        &home,
        ("feature emergency", responder),
        &[Ability::BreakGlass],
        GrantTarget::Branch(feature),
    );
    let preview = BreakGlassRequest {
        branch: feature,
        ..request.clone()
    };
    assert!(worth_query_ops::OpsHome::new(&home)
        .governance()
        .activate_break_glass(&preview)
        .is_err());
    assert!(worth_query_ops::OpsHome::new(&home)
        .governance()
        .break_glass_audits()
        .unwrap()
        .is_empty());
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .activate_break_glass(&request)
        .unwrap();
    assert_eq!(count(&mut aggregate), 2, "elevated on MAIN");
    session.branches().switch(feature).unwrap();
    assert_eq!(
        count(&mut aggregate),
        1,
        "the sealed part both branches hold alike is sealed again on the feature branch"
    );
}
