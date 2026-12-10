//! Through the front door, rights on a branch and rights on its rows are
//! separate families: every right held on `MAIN` itself discloses and
//! admits writing none of its rows, a reader that may enter `MAIN` but
//! holds no row grant reads it empty, a merge lands only rows its actor
//! could write on the target, and a session reading for a purpose sees
//! what grants bound to that purpose disclose: in reads, history, change
//! streams, query watches and merge previews alike.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_host::{
    Ability, Acted, ChangeDelivery, EntityId, Error, Grant, GrantTarget, Home, PurposeId,
    Resolutions, Rights, Run, ScopeKey, WatchDelivery, WatchPolicy, MAIN,
};

use super::fixture::{editor_home, entrant, grant, part, principal, Cad, Edit, Part, PartsByName};
use super::fixture::{SCOPE, VIEWER};

/// The confidential partition: the editor of `editor_home` edits it, no
/// other principal is granted it.
const CONFIDENTIAL: ScopeKey = ScopeKey::new(1);

#[test]
fn every_right_on_main_reads_and_writes_no_ungranted_row() {
    let (home, editor) = editor_home();
    let (secret, _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.in_scope(CONFIDENTIAL).insert(part("secret", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    let governance = home.governance();
    let holder = governance.register_principal(b"branch holder").unwrap();
    let every = Rights::of(&[
        Ability::Read,
        Ability::ReadSensitive,
        Ability::Write,
        Ability::Merge,
    ])
    .union(Rights::BRANCH_LIFECYCLE);
    let id = governance.grant_id(b"holder@main");
    let on_main = Grant::allow(id, holder, every, GrantTarget::Branch(MAIN));
    governance.grant(&on_main).unwrap();
    let holder = home.session(holder).unwrap();
    assert!(matches!(
        holder.pin().unwrap().read(secret),
        Err(Error::NotFound(_))
    ));
    assert!(holder
        .pin()
        .unwrap()
        .query(PartsByName)
        .unwrap()
        .rows()
        .is_empty());
    let write = holder
        .act::<Edit, _>(Run::Fresh, holder.principal(), None, |w| {
            w.set(secret, Part::X, 9)
        })
        .and_then(Acted::executed);
    assert!(write.is_err(), "{write:?}");
    let still = editor.pin().unwrap().read(secret).unwrap();
    assert_eq!(still.value(Part::X).unwrap().present(), Some(1));
}

#[test]
fn revoking_the_public_partition_hides_its_rows_but_main_still_reads_empty() {
    let (home, editor) = editor_home();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("public", 1, 1))
        })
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
    let governance = home.governance();
    (governance.revoke(GrantTarget::Scope(SCOPE), governance.grant_id(b"viewer"))).unwrap();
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
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.in_scope(CONFIDENTIAL).insert(part("secret", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    let (public, _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("public", 1, 1))
        })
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
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.set(row, Part::X, x)
            })
            .and_then(Acted::executed)
            .unwrap();
        editor.branches().switch(MAIN).unwrap();
        fork
    };
    let touches_secret = edit_on_fork("secret edit", secret, 7);
    let head = editor.pin().unwrap().commit();
    let refused = (merger.branches()).merge_branch(touches_secret, &Resolutions::new(), None, None);
    assert!(matches!(refused, Err(Error::Authz(_))), "{refused:?}");
    assert_eq!(editor.pin().unwrap().commit(), head, "nothing landed");
    assert_eq!(
        editor
            .pin()
            .unwrap()
            .read(secret)
            .unwrap()
            .value(Part::X)
            .unwrap()
            .present(),
        Some(1)
    );

    let touches_public = edit_on_fork("public edit", public, 8);
    (merger.branches())
        .merge_branch(touches_public, &Resolutions::new(), None, None)
        .unwrap();
    assert_eq!(
        editor
            .pin()
            .unwrap()
            .read(public)
            .unwrap()
            .value(Part::X)
            .unwrap()
            .present(),
        Some(8)
    );
}

#[test]
fn a_session_reading_for_a_purpose_sees_what_grants_for_it_disclose() {
    let (home, editor) = editor_home();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.in_scope(CONFIDENTIAL).insert(part("ledger", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    let audit = PurposeId::new(3);
    let auditor = entrant(&home, "auditor");
    let governance = home.governance();
    let id = governance.grant_id(b"auditor reads for audit");
    let rights = Rights::of(&[Ability::Read]);
    let bound =
        Grant::allow(id, auditor, rights, GrantTarget::Scope(CONFIDENTIAL)).for_purpose(audit);
    governance.grant(&bound).unwrap();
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
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("public", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    // Row grants, and no right on main itself.
    let governance = home.governance();
    let outsider = governance.register_principal(b"outsider").unwrap();
    let id = governance.grant_id(b"outsider rows");
    let rows = Grant::allow(id, outsider, Rights::of(VIEWER), GrantTarget::Scope(SCOPE));
    governance.grant(&rows).unwrap();
    let outsider = home.session(outsider).unwrap();
    let entry = |refused: Result<(), Error>| {
        assert!(
            matches!(&refused, Err(Error::Authz(denied))
                if matches!(**denied, worth_authz::Error::MissingRight { ability: Ability::Enter, .. })),
            "{refused:?}"
        );
    };
    entry(outsider.pin().map(drop));
    entry(outsider.aggregate(Part::X).map(drop));
    entry(outsider.subscribe_changes().map(drop));
    entry(
        outsider
            .watch_query(PartsByName, worth_query_host::WatchPolicy::immediate())
            .map(drop),
    );
}

#[test]
fn history_reads_follow_the_sessions_purpose() {
    let (home, editor) = editor_home();
    for name in ["first", "second"] {
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.insert(part(name, 1, 1))
            })
            .and_then(Acted::executed)
            .unwrap();
    }
    // The auditor may enter and read main's history only while auditing.
    let audit = PurposeId::new(9);
    let governance = home.governance();
    let auditor = governance.register_principal(b"auditor").unwrap();
    let id = governance.grant_id(b"auditor@main");
    let history = Rights::of(&[Ability::Enter, Ability::Read]);
    let bound = Grant::allow(id, auditor, history, GrantTarget::Branch(MAIN)).for_purpose(audit);
    governance.grant(&bound).unwrap();
    let auditing = home.session(auditor).unwrap().with_purpose(Some(audit));
    let log = auditing.commit_log(None, 8).unwrap();
    let (head, parent) = (log.records()[0].commit(), log.records()[1].commit());
    assert!(auditing.commit_info(head).unwrap().is_some());
    assert!(auditing.diff_commits(parent, head).is_ok());
    assert!(auditing.branches().switch(MAIN).is_ok());
    let plain = home.session(auditor).unwrap();
    assert!(plain.commit_log(None, 8).unwrap().records().is_empty());
    assert!(plain.commit_info(head).unwrap().is_none());
}

/// Grants `auditor` reading the confidential partition while auditing.
fn reads_confidential_for(home: &Home<Cad>, auditor: EntityId, audit: PurposeId) {
    let governance = home.governance();
    let id = governance.grant_id(b"auditor reads for audit");
    let rights = Rights::of(&[Ability::Read]);
    let bound =
        Grant::allow(id, auditor, rights, GrantTarget::Scope(CONFIDENTIAL)).for_purpose(audit);
    governance.grant(&bound).unwrap();
}

#[test]
fn change_streams_and_query_watches_deliver_what_the_sessions_purpose_discloses() {
    let (home, editor) = editor_home();
    let audit = PurposeId::new(5);
    let auditor = entrant(&home, "auditor");
    reads_confidential_for(&home, auditor, audit);
    let auditing = home.session(auditor).unwrap().with_purpose(Some(audit));
    let mut stream = auditing.subscribe_changes().unwrap();
    let woken = Arc::new(AtomicUsize::new(0));
    let counter = woken.clone();
    let wake = move || {
        counter.fetch_add(1, Ordering::SeqCst);
    };
    stream.on_dirty(wake).unwrap();
    let mut watch = (auditing.watch_query(PartsByName, WatchPolicy::immediate())).unwrap();
    assert!(
        matches!(watch.poll().unwrap(), WatchDelivery::Changed(page) if page.rows().is_empty())
    );
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.in_scope(CONFIDENTIAL).insert(part("ledger", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(
        woken.load(Ordering::SeqCst) >= 1,
        "the commit woke the stream"
    );
    let delivered = stream.poll().unwrap();
    assert!(
        matches!(&delivered, ChangeDelivery::Changes(rows) if rows.len() == 1),
        "{delivered:?}"
    );
    assert!(
        matches!(watch.poll().unwrap(), WatchDelivery::Changed(page) if page.rows().len() == 1)
    );
}

#[test]
fn a_merge_preview_shows_what_the_sessions_purpose_discloses() {
    let (home, editor) = editor_home();
    let ((ledger, journal), _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            let ledger = w.in_scope(CONFIDENTIAL).insert(part("ledger", 1, 1))?;
            Ok((
                ledger,
                w.in_scope(CONFIDENTIAL).insert(part("journal", 1, 1))?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    // Merging into main, entering its forks, reading rows only while
    // auditing; granted before the forks, so each carries it.
    let audit = PurposeId::new(6);
    let auditor = home.governance().register_principal(b"auditor").unwrap();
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
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.set(row, Part::X, x)
            })
            .and_then(Acted::executed)
            .unwrap();
        editor.branches().switch(MAIN).unwrap();
        fork
    };
    let lands = edit_on_fork("journal edit", journal, 5);
    let conflicts = edit_on_fork("ledger edit", ledger, 7);
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(ledger, Part::X, 8)
        })
        .and_then(Acted::executed)
        .unwrap();
    let plain = home.session(auditor).unwrap();
    let auditing = home.session(auditor).unwrap().with_purpose(Some(audit));
    let landed = |session: &worth_query_host::Session<Cad>| {
        let review = (session.branches().preview_merge(lands, &Resolutions::new())).unwrap();
        review.landed().map_or(0, <[_]>::len)
    };
    assert_eq!(landed(&plain), 0);
    assert_eq!(
        landed(&auditing),
        1,
        "the auditor sees the row it would land"
    );
    let plain = (plain
        .branches()
        .preview_merge(conflicts, &Resolutions::new()))
    .unwrap();
    assert!(
        plain.conflicts().is_empty(),
        "a conflict it may not see is not even counted"
    );
    let auditing = (auditing
        .branches()
        .preview_merge(conflicts, &Resolutions::new()))
    .unwrap();
    assert_eq!(auditing.conflicts().len(), 1);
}
