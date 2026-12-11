//! Branch operations answer to the branch: forking needs `Fork` on the
//! source and its leave to branch; deleting needs `Delete`, which `Merge`
//! does not stand in for; cherry-picking
//! and reverting need `Commit`; merging needs `Merge` on the target and an
//! approval only
//! the approver's own session mints; a declared query needs its ability on
//! the branch; compute checkpoints belong to one principal's view; and a
//! home that began closing admits no further mutation.

use worth_query_host::{
    Ability, Acted, BranchProtection, Error, ExecutionBudget, GrantTarget, Resolutions, Run,
    Session, MAIN,
};

use super::fixture::{
    editor_home, entrant, grant, part, principal, Cad, Costly, Edit, Part, PartsAtX, EDITOR, SCOPE,
    VIEWER,
};

fn refused<T: std::fmt::Debug>(result: Result<T, Error>) {
    assert!(matches!(result, Err(Error::Authz(_))), "{result:?}");
}

/// A feature branch off main with one commit main lacks; the session ends
/// back on main.
fn feature(session: &Session<Cad>) -> worth_query_host::BranchId {
    let feature = session.branches().create("feature").unwrap();
    session.branches().switch(feature).unwrap();
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part("feature part", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    session.branches().switch(MAIN).unwrap();
    feature
}

#[test]
fn forking_needs_read_on_the_source_and_its_leave_to_branch() {
    let (home, editor) = editor_home();
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    refused(stranger.branches().create("mine"));
    home.governance()
        .protect(MAIN, BranchProtection::open().forbid_branch_from())
        .unwrap();
    refused(editor.branches().create("feature"));
    assert!(editor.branches().lookup("feature").is_err());
}

#[test]
fn deleting_needs_delete_and_cherry_picking_and_reverting_need_commit() {
    let (home, editor) = editor_home();
    // Registered before the fork, so the fork carries the viewer's read.
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let branch = feature(&editor);
    refused(viewer.branches().delete("feature"));
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("main part", 2, 2))
        })
        .and_then(Acted::executed)
        .unwrap();
    let commit = editor.pin().unwrap().commit();
    refused(viewer.branches().revert_commit(commit));
    refused(viewer.branches().cherry_pick(commit));
    refused(editor.branches().delete("feature"));
    let merges = ("editor merges", editor.principal());
    grant(
        &home,
        merges,
        &[Ability::Merge],
        GrantTarget::Branch(branch),
    );
    refused(editor.branches().delete("feature"));
    let deletes = ("editor deletes", editor.principal());
    grant(
        &home,
        deletes,
        &[Ability::Delete],
        GrantTarget::Branch(branch),
    );
    editor.branches().delete("feature").unwrap();
}

#[test]
fn merging_needs_merge_on_the_target_and_an_approval_the_approver_mints() {
    let (home, editor) = editor_home();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let merger_rights = [EDITOR, &[Ability::Merge]].concat();
    let merger = home
        .session(principal(&home, "merger", &merger_rights))
        .unwrap();
    let approving = [Ability::Approve, Ability::Read];
    let approver = home
        .session(principal(&home, "approver", &approving))
        .unwrap();
    // A fork carries the branch grants of its source as they stand.
    let feature = feature(&editor);
    refused(
        viewer
            .branches()
            .preview_merge(feature, &Resolutions::new()),
    );
    let review = merger
        .branches()
        .preview_merge(feature, &Resolutions::new())
        .unwrap();
    refused(merger.branches().approve(MAIN, feature, review.digest()));
    let approval = approver
        .branches()
        .approve(MAIN, feature, review.digest())
        .unwrap();
    assert_eq!(approval.approver(), approver.principal());
    let other = merger.branches().create("other").unwrap();
    let misapplied = merger.branches().merge_branch(
        other,
        &Resolutions::new(),
        Some(review.digest()),
        Some(&approval),
    );
    assert!(
        misapplied.is_err(),
        "an approval counts for its own plan only"
    );
    merger
        .branches()
        .merge_branch(
            feature,
            &Resolutions::new(),
            Some(review.digest()),
            Some(&approval),
        )
        .unwrap();
}

#[test]
fn a_declared_query_needs_its_ability_on_the_branch_itself() {
    let (home, editor) = editor_home();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("bracket", 3, 4))
        })
        .and_then(Acted::executed)
        .unwrap();
    let who = home.governance().register_principal(b"auditor").unwrap();
    let rows = [Ability::Read, Ability::ReadSensitive];
    grant(&home, ("auditor", who), &rows, GrantTarget::Scope(SCOPE));
    grant(
        &home,
        ("auditor@main", who),
        &[Ability::Read],
        GrantTarget::Branch(MAIN),
    );
    let auditor = home.session(who).unwrap();
    assert_eq!(
        auditor
            .pin()
            .unwrap()
            .query(PartsAtX { x: 3 })
            .unwrap()
            .rows()
            .len(),
        1
    );
    let costly = auditor
        .pin()
        .unwrap()
        .query(Costly { at_least: 0 })
        .map(|_| ());
    assert!(
        matches!(&costly, Err(Error::Authz(refusal)) if matches!(
            **refusal,
            worth_authz::Error::MissingRight { ability: Ability::ReadSensitive, .. }
        )),
        "{costly:?}"
    );
}

#[test]
fn a_compute_checkpoint_is_resumed_only_by_its_own_principal() {
    let (home, editor) = editor_home();
    let other = home.session(principal(&home, "other", EDITOR)).unwrap();
    let budget = ExecutionBudget::new(None, None);
    let job = editor.compute_job("layout", budget).unwrap();
    job.run(|context| context.checkpoint(b"half").map(|_| ()))
        .unwrap();
    assert!(job.checkpointed().unwrap().is_some());
    let foreign = other.compute_job("layout", budget).unwrap();
    assert!(foreign.checkpointed().unwrap().is_none());
    let (resumed, _) = editor
        .compute_job("layout", budget)
        .unwrap()
        .run(|context| Ok(context.resumed().map(<[u8]>::to_vec)))
        .unwrap();
    assert_eq!(resumed.as_deref(), Some(&b"half"[..]));
}

#[test]
fn a_home_that_began_closing_admits_no_further_mutation() {
    let (home, editor) = editor_home();
    let (bolt, _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("bolt", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(home.close().unwrap_err().spec().code, "REL_HOLDERS_REMAIN");
    let closed = |result: Result<(), Error>| {
        assert_eq!(result.unwrap_err().spec().code, "REL_HOME_CLOSED");
    };
    closed(
        editor
            .act::<Edit, _>(Run::Fresh, bolt.id(), None, |w| w.set(bolt, Part::X, 2))
            .map(|_| ()),
    );
    closed(editor.history().undo().map(|_| ()));
    closed(editor.blobs().writer().map(|_| ()));
    closed(editor.branches().create("late").map(|_| ()));
    closed(editor.begin_gesture().map(|_| ()));
}

/// A branch `b` with one commit main lacks, made before `writer` holds
/// anything, so `writer` may write main but never read `b`.
fn unreadable_commit(
    home: &worth_query_host::Home<Cad>,
    editor: &Session<Cad>,
) -> (
    Session<Cad>,
    worth_query_host::BranchId,
    worth_query_host::CommitId,
) {
    let b = editor.branches().create("b").unwrap();
    editor.branches().switch(b).unwrap();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("b part", 5, 5))
        })
        .and_then(Acted::executed)
        .unwrap();
    let commit = editor.pin().unwrap().commit();
    editor.branches().switch(MAIN).unwrap();
    let writer = home.session(principal(home, "writer", EDITOR)).unwrap();
    (writer, b, commit)
}

#[test]
fn cherry_pick_and_revert_need_read_on_a_branch_holding_the_commit() {
    let (home, editor) = editor_home();
    let (writer, b, commit) = unreadable_commit(&home, &editor);
    let unknown = |result: Result<worth_query_host::Receipt, Error>| {
        assert!(
            matches!(&result, Err(Error::Relational(spine))
                if matches!(**spine, worth_relational::Error::UnknownCommit(c) if c == commit)),
            "{result:?}"
        );
    };
    unknown(writer.branches().cherry_pick(commit));
    unknown(writer.branches().revert_commit(commit));
    unknown(editor.branches().revert_commit(commit));
    home.governance()
        .protect(b, BranchProtection::open().forbid_merge_as_source())
        .unwrap();
    refused(editor.branches().cherry_pick(commit));
    home.governance()
        .protect(b, BranchProtection::open())
        .unwrap();
    editor.branches().cherry_pick(commit).unwrap();
}

#[test]
fn a_branch_the_principal_may_not_read_is_neither_found_nor_listed() {
    let (home, editor) = editor_home();
    let (writer, _, _) = unreadable_commit(&home, &editor);
    let listed = editor.branches().list("").unwrap();
    assert!(listed.iter().any(|(name, _)| name == "b"), "{listed:?}");
    assert!(writer.branches().list("").unwrap().is_empty());
    let hidden = writer.branches().lookup("b");
    let missing = writer.branches().lookup("nowhere");
    assert!(
        matches!(hidden, Err(Error::BranchName { exists: false })),
        "{hidden:?}"
    );
    assert_eq!(format!("{hidden:?}"), format!("{missing:?}"));
}
