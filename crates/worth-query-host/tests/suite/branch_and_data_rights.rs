//! Through the front door, rights on a branch and rights on its rows are
//! separate families: every right held on `MAIN` itself discloses and
//! admits writing none of its rows, a reader that may enter `MAIN` but
//! holds no row grant reads it empty, a merge lands only rows its actor
//! could write on the target, and a session reading for a purpose sees
//! what grants bound to that purpose disclose.

use worth_query_host::{
    Ability, Error, Grant, GrantTarget, PurposeId, ReadAccess, Resolutions, Rights, ScopeKey, MAIN,
};

use super::fixture::{editor_home, entrant, part, principal, Part, PartsByName, SCOPE, VIEWER};

/// The confidential partition: the editor of `editor_home` edits it, no
/// other principal is granted it.
const CONFIDENTIAL: ScopeKey = ScopeKey::new(1);

#[test]
fn every_right_on_main_reads_and_writes_no_ungranted_row() {
    let (home, editor) = editor_home();
    let (secret, _) = (editor.batch().unwrap())
        .run(|w| w.in_scope(CONFIDENTIAL).insert(part("secret", 1, 1)))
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
    assert!(matches!(holder.read(secret), Err(Error::NotFound(_))));
    assert!(holder.query(PartsByName).unwrap().rows().is_empty());
    let write = (holder.batch().unwrap()).run(|w| w.set(secret, Part::X, 9));
    assert!(write.is_err(), "{write:?}");
    let still = editor.read(secret).unwrap();
    assert_eq!(still.value(Part::X).unwrap(), Some(1));
}

#[test]
fn revoking_the_public_partition_hides_its_rows_but_main_still_reads_empty() {
    let (home, editor) = editor_home();
    (editor.batch().unwrap())
        .run(|w| w.insert(part("public", 1, 1)))
        .unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    assert_eq!(viewer.query(PartsByName).unwrap().rows().len(), 1);
    let governance = home.governance();
    (governance.revoke(GrantTarget::Scope(SCOPE), governance.grant_id(b"viewer"))).unwrap();
    assert!(viewer.query(PartsByName).unwrap().rows().is_empty());
    assert!(viewer.pin().is_ok(), "entering main is still granted");
}

#[test]
fn a_merge_lands_only_rows_its_actor_may_write_on_the_target() {
    let (home, editor) = editor_home();
    let (secret, _) = (editor.batch().unwrap())
        .run(|w| w.in_scope(CONFIDENTIAL).insert(part("secret", 1, 1)))
        .unwrap();
    let (public, _) = (editor.batch().unwrap())
        .run(|w| w.insert(part("public", 1, 1)))
        .unwrap();
    // Every right on main, rows of the public partition only; registered
    // before the forks, so each fork carries its branch grant.
    let merging = [Ability::Read, Ability::Write, Ability::Merge];
    let merger = home.session(principal(&home, "merger", &merging)).unwrap();
    let edit_on_fork = |name: &str, row, x| {
        let fork = editor.branches().create(name).unwrap();
        editor.branches().switch(fork).unwrap();
        (editor.batch().unwrap())
            .run(|w| w.set(row, Part::X, x))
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
        editor.read(secret).unwrap().value(Part::X).unwrap(),
        Some(1)
    );

    let touches_public = edit_on_fork("public edit", public, 8);
    (merger.branches())
        .merge_branch(touches_public, &Resolutions::new(), None, None)
        .unwrap();
    assert_eq!(
        editor.read(public).unwrap().value(Part::X).unwrap(),
        Some(8)
    );
}

#[test]
fn a_session_reading_for_a_purpose_sees_what_grants_for_it_disclose() {
    let (home, editor) = editor_home();
    (editor.batch().unwrap())
        .run(|w| w.in_scope(CONFIDENTIAL).insert(part("ledger", 1, 1)))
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
    assert!(plain.query(PartsByName).unwrap().rows().is_empty());
    assert_eq!(auditing.query(PartsByName).unwrap().rows().len(), 1);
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
    (editor.batch().unwrap())
        .run(|w| w.insert(part("public", 1, 1)))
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
    entry(outsider.query(PartsByName).map(drop));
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
        (editor.batch().unwrap())
            .run(|w| w.insert(part(name, 1, 1)))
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
