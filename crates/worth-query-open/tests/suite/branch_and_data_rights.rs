//! Through the front door, rights on a branch and rights on its rows are
//! separate families: every right held on `MAIN` itself discloses and
//! admits writing none of its rows, a reader that may enter `MAIN` but
//! holds no row grant reads it empty, a merge lands only rows its actor
//! could write on the target, and a session reading for a purpose sees
//! what grants bound to that purpose disclose: in reads, history, change
//! streams, live queries and merge previews alike.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::{OpsReadExt, OpsSessionExt};

use worth_query_decl::{Ability, EntityId, PurposeId, Rights, ScopeKey};
use worth_query_host::{
    Acted, Error, Frame, Grant, GrantTarget, Home, Pace, Run, SnapshotRead, MAIN,
};

use super::fixture::{
    editor_home, entrant, grant, principal, text, Cad, CadOp, CadOps, EditCad, Held,
};
use super::fixture::{PartsByName, Seen, SCOPE, VIEWER};

/// The confidential partition: the editor of `editor_home` edits it, no
/// other principal is granted it.
const CONFIDENTIAL: ScopeKey = ScopeKey::__from_raw_storage(1);

#[test]
fn every_right_on_main_reads_and_writes_no_ungranted_row() {
    let (home, editor) = editor_home();
    let (secret, _) = editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: Some((CONFIDENTIAL).get()),
            name: crate::suite::fixture::text("secret"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let holder = home
        .govern(|tx| tx.set_principal(b"branch holder", true))
        .unwrap()
        .0;
    let every = Rights::of(&[
        Ability::Read,
        Ability::ReadSensitive,
        Ability::Write,
        Ability::Merge,
    ])
    .union(Rights::BRANCH_LIFECYCLE);
    let id = worth_query_host::grant_named(b"holder@main");
    let on_main = Grant::allow(id, holder, every, GrantTarget::Branch(MAIN));
    home.govern(|tx| tx.grant(&on_main)).unwrap();
    let holder = home.session(holder).unwrap();
    assert!(matches!(
        holder.pin().unwrap().view(secret),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound));
    assert!(holder
        .pin()
        .unwrap()
        .query(PartsByName)
        .unwrap()
        .rows()
        .is_empty());
    let write = holder
        .act(Run::fresh(crate::suite::fixture::SetPartX {
            part: secret,
            x: 9,
        }))
        .and_then(Acted::executed);
    assert!(write.is_err(), "{write:?}");
    assert_eq!(editor.pin().unwrap().view(secret).unwrap().x, 1);
}

#[test]
fn revoking_the_public_partition_hides_its_rows_but_main_still_reads_empty() {
    let (home, editor) = editor_home();
    editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("public"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    assert_eq!(
        viewer
            .pin()
            .unwrap()
            .query(PartsByName)
            .unwrap()
            .rows()
            .len(),
        1
    );
    (home
        .govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(SCOPE),
                worth_query_host::grant_named(b"viewer"),
            )
        })
        .map(|_| ()))
    .unwrap();
    assert!(viewer
        .pin()
        .unwrap()
        .query(PartsByName)
        .unwrap()
        .rows()
        .is_empty());
    assert!(viewer.pin().is_ok(), "entering main is still granted");
}

#[test]
fn a_merge_lands_only_rows_its_actor_may_write_on_the_target() {
    let (home, editor) = editor_home();
    let (secret, _) = editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: Some((CONFIDENTIAL).get()),
            name: crate::suite::fixture::text("secret"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let (public, _) = editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("public"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    // Every right on main, rows of the public partition only; registered
    // before the forks, so each fork carries its branch grant.
    let merging = [Ability::Read, Ability::Write, Ability::Merge];
    let merger = home.session(principal(&home, "merger", &merging)).unwrap();
    let edit_on_fork = |name: &str, row, x| {
        let fork = editor.branches().create(name).unwrap();
        editor.branches().switch(fork).unwrap();
        editor
            .act(Run::fresh(crate::suite::fixture::SetPartX { part: row, x }))
            .and_then(Acted::executed)
            .unwrap();
        editor.branches().switch(MAIN).unwrap();
        fork
    };
    let touches_secret = edit_on_fork("secret edit", secret, 7);
    let head = editor.pin().unwrap().commit();
    let refused = (merger.branches()).merge_branch(touches_secret, None, None);
    assert!(
        matches!(refused, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{refused:?}"
    );
    assert_eq!(editor.pin().unwrap().commit(), head, "nothing landed");
    assert_eq!(editor.pin().unwrap().view(secret).unwrap().x, 1);

    let touches_public = edit_on_fork("public edit", public, 8);
    (merger.branches())
        .merge_branch(touches_public, None, None)
        .unwrap();
    assert_eq!(editor.pin().unwrap().view(public).unwrap().x, 8);
}

#[test]
fn a_session_reading_for_a_purpose_sees_what_grants_for_it_disclose() {
    let (home, editor) = editor_home();
    editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: Some((CONFIDENTIAL).get()),
            name: crate::suite::fixture::text("ledger"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let audit = PurposeId::new(3);
    let auditor = entrant(&home, "auditor");
    let id = worth_query_host::grant_named(b"auditor reads for audit");
    let rights = Rights::of(&[Ability::Read]);
    let bound =
        Grant::allow(id, auditor, rights, GrantTarget::Scope(CONFIDENTIAL)).for_purpose(audit);
    home.govern(|tx| tx.grant(&bound)).unwrap();
    let plain = home.session(auditor).unwrap();
    let auditing = home.session(auditor).unwrap().with_purpose(Some(audit));
    assert!(plain
        .pin()
        .unwrap()
        .query(PartsByName)
        .unwrap()
        .rows()
        .is_empty());
    assert_eq!(
        auditing
            .pin()
            .unwrap()
            .query(PartsByName)
            .unwrap()
            .rows()
            .len(),
        1
    );
    let (plain, auditing) = (plain.pin().unwrap(), auditing.pin().unwrap());
    assert_eq!(auditing.purpose(), Some(audit));
    assert_ne!(
        plain.disclosure_fingerprint().unwrap(),
        auditing.disclosure_fingerprint().unwrap(),
        "a purpose moves the posture a snapshot is fenced by"
    );
}

#[test]
fn every_read_handle_needs_enter_on_the_branch() {
    let (home, editor) = editor_home();
    editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("public"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    // Row grants, and no right on main itself.
    let outsider = home
        .govern(|tx| tx.set_principal(b"outsider", true))
        .unwrap()
        .0;
    let id = worth_query_host::grant_named(b"outsider rows");
    let rows = Grant::allow(id, outsider, Rights::of(VIEWER), GrantTarget::Scope(SCOPE));
    home.govern(|tx| tx.grant(&rows)).unwrap();
    let outsider = home.session(outsider).unwrap();
    let entry = |refused: Result<(), Error>| {
        assert!(
            matches!(refused.as_ref().map_err(worth_query_runtime::error_inner), Err(worth_query_runtime::ErrorInner::Authz(denied))
                if matches!(**denied, worth_authz::Error::MissingRight { ability: Ability::Enter, .. })),
            "{refused:?}"
        );
    };
    entry(outsider.pin().map(drop));
    entry(outsider.changes().map(drop));
    entry(outsider.live(PartsByName, Pace::immediate()).map(drop));
}

#[test]
fn history_reads_follow_the_sessions_purpose() {
    let (home, editor) = editor_home();
    for name in ["first", "second"] {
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
    // The auditor may enter and read main's history only while auditing.
    let audit = PurposeId::new(9);
    let auditor = home
        .govern(|tx| tx.set_principal(b"auditor", true))
        .unwrap()
        .0;
    let id = worth_query_host::grant_named(b"auditor@main");
    let history = Rights::of(&[Ability::Enter, Ability::Read]);
    let bound = Grant::allow(id, auditor, history, GrantTarget::Branch(MAIN)).for_purpose(audit);
    home.govern(|tx| tx.grant(&bound)).unwrap();
    let auditing = home.session(auditor).unwrap().with_purpose(Some(audit));
    let log = auditing.commit_log(None, 8).unwrap();
    let (head, parent) = (log.records()[0].commit(), log.records()[1].commit());
    assert!(auditing.commit_info(head).unwrap().is_some());
    assert!(auditing
        .pin_at(worth_query_host::PinTarget::Commit(head))
        .and_then(|to| to.diff_from(&auditing.pin_at(worth_query_host::PinTarget::Commit(parent))?))
        .is_ok());
    assert!(auditing.branches().switch(MAIN).is_ok());
    let plain = home.session(auditor).unwrap();
    assert!(plain.commit_log(None, 8).unwrap().records().is_empty());
    assert!(plain.commit_info(head).unwrap().is_none());
}

/// Grants `auditor` reading the confidential partition while auditing.
fn reads_confidential_for(home: &Home<Cad>, auditor: EntityId, audit: PurposeId) {
    let id = worth_query_host::grant_named(b"auditor reads for audit");
    let rights = Rights::of(&[Ability::Read]);
    let bound =
        Grant::allow(id, auditor, rights, GrantTarget::Scope(CONFIDENTIAL)).for_purpose(audit);
    home.govern(|tx| tx.grant(&bound)).unwrap();
}

#[test]
fn change_streams_and_live_queries_deliver_what_the_sessions_purpose_discloses() {
    let (home, editor) = editor_home();
    let audit = PurposeId::new(5);
    let auditor = entrant(&home, "auditor");
    reads_confidential_for(&home, auditor, audit);
    let auditing = home.session(auditor).unwrap().with_purpose(Some(audit));
    let mut stream = auditing.changes().unwrap();
    let woken = Arc::new(AtomicUsize::new(0));
    let counter = woken.clone();
    let wake = move || {
        counter.fetch_add(1, Ordering::SeqCst);
    };
    stream.on_dirty(wake).unwrap();
    let mut page = Held::new(auditing.live(PartsByName, Pace::immediate()).unwrap());
    assert_eq!(page.poll(), Seen::Rows(0));
    editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: Some((CONFIDENTIAL).get()),
            name: crate::suite::fixture::text("ledger"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert!(
        woken.load(Ordering::SeqCst) >= 1,
        "the commit woke the stream"
    );
    let delivered = stream.poll().unwrap();
    assert!(
        matches!(&delivered, Frame::Delta(rows) if rows.len() == 1),
        "{delivered:?}"
    );
    assert_eq!(page.poll(), Seen::Rows(1));
}

#[test]
fn a_merge_preview_shows_what_the_sessions_purpose_discloses() {
    let (home, editor) = editor_home();
    let (res, _) = editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::InsertPart {
                        scope: Some(CONFIDENTIAL.get()),
                        name: text("ledger"),
                        x: 1,
                        y: 1,
                        cost: None,
                        notes: None,
                    },
                    CadOp::InsertPart {
                        scope: Some(CONFIDENTIAL.get()),
                        name: text("journal"),
                        x: 1,
                        y: 1,
                        cost: None,
                        notes: None,
                    },
                ],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let (ledger, journal) = (res.parts[0], res.parts[1]);
    // Merging into main, entering its forks, reading rows only while
    // auditing; granted before the forks, so each carries it.
    let audit = PurposeId::new(6);
    let auditor = home
        .govern(|tx| tx.set_principal(b"auditor", true))
        .unwrap()
        .0;
    grant(
        &home,
        ("auditor@main", auditor),
        &[Ability::Merge],
        GrantTarget::Branch(MAIN),
    );
    reads_confidential_for(&home, auditor, audit);
    let edit_on_fork = |name: &str, row, x| {
        let fork = editor.branches().create(name).unwrap();
        editor.branches().switch(fork).unwrap();
        editor
            .act(Run::fresh(crate::suite::fixture::SetPartX { part: row, x }))
            .and_then(Acted::executed)
            .unwrap();
        editor.branches().switch(MAIN).unwrap();
        fork
    };
    let lands = edit_on_fork("journal edit", journal, 5);
    let conflicts = edit_on_fork("ledger edit", ledger, 7);
    editor
        .act(Run::fresh(crate::suite::fixture::SetPartX {
            part: ledger,
            x: 8,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let plain = home.session(auditor).unwrap();
    let auditing = home.session(auditor).unwrap().with_purpose(Some(audit));
    let landed = |session: &worth_query_host::Session<Cad>| {
        use worth_query_ops::OpsReadExt;
        let before = session.pin().unwrap();
        let review = (session
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(lands)))
        .unwrap();
        review
            .with_candidate(|p| p.diff_from(&before))
            .map_or(0, |rows| rows.len())
    };
    assert_eq!(landed(&plain), 0);
    assert_eq!(
        landed(&auditing),
        1,
        "the auditor sees the row it would land"
    );
    let plain = (plain
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(conflicts)))
    .unwrap();
    assert!(
        plain.conflicts().is_empty(),
        "a conflict it may not see is not even counted"
    );
    let auditing = (auditing
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(conflicts)))
    .unwrap();
    assert_eq!(auditing.conflicts().len(), 1);
}
