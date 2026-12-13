//! A branch and the records describing it land in one delta: a crash in
//! the middle of creating or deleting a named branch never leaves a branch
//! without its name and protection, or a name for a branch that is gone;
//! and a branch that forbids branching from it still keeps its own
//! history.

use worth_query_host::{Acted, BranchId, BranchProtection, RamDisk, RamMedia, Run, MAIN};
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::fixture::{config, editor_home, open_on, part, principal, Edit, OWNER};

/// Runs `crashing` on a home whose second sync from now crashes, then
/// answers the reopened home's editor session.
fn crash_at_second_sync(
    disk: &RamDisk,
    editor: worth_query_host::EntityId,
    crashing: impl FnOnce(&worth_query_host::Session<super::fixture::Cad>),
) -> (
    worth_query_host::Home<super::fixture::Cad>,
    worth_query_host::EntityId,
) {
    let opening = open_on(RamMedia::new(disk), config())
        .media_counters()
        .file_syncs();
    {
        let plan = FaultPlan::crash_at(MediaOp::Sync, opening + 2, FaultEffect::CrashBefore);
        let home = open_on(RamMedia::with_faults(disk, plan), config());
        crashing(&home.session(editor).unwrap());
    }
    (open_on(RamMedia::new(disk), config()), editor)
}

#[test]
fn a_crash_while_creating_a_named_branch_never_leaves_it_unnamed_or_unprotected() {
    let disk = RamDisk::new();
    let (editor, probe) = {
        let home = open_on(RamMedia::new(&disk), config());
        let editor = principal(&home, "editor", OWNER);
        let before = home.media_counters();
        let session = home.session(editor).unwrap();
        let probe = session.branches().create("probe").unwrap();
        session.branches().delete("probe").unwrap();
        let probe = BranchId::new(probe.get() + 1);
        assert_eq!(session.branches().create("probe").unwrap(), probe);
        let syncs = home.media_counters().since(&before).syncs();
        assert_eq!(syncs, 3, "a create, a delete and a create sync once each");
        (editor, probe)
    };
    let (home, editor) = crash_at_second_sync(&disk, editor, |session| {
        let _ = session.branches().create("release/1.0");
    });
    let session = home.session(editor).unwrap();
    match session.branches().lookup("release/1.0") {
        Ok(release) => assert!(session
            .branches()
            .protection(release)
            .unwrap()
            .forbids_direct_writes()),
        Err(_) => {
            let orphan = BranchId::new(probe.get() + 1);
            assert!(
                session.branches().switch(orphan).is_err(),
                "an unnamed fork survived"
            );
        }
    }
}

#[test]
fn a_crash_while_deleting_a_named_branch_never_leaves_its_name_behind() {
    let disk = RamDisk::new();
    let editor = {
        let home = open_on(RamMedia::new(&disk), config());
        let editor = principal(&home, "editor", OWNER);
        home.session(editor)
            .unwrap()
            .branches()
            .create("feature")
            .unwrap();
        editor
    };
    let (home, editor) = crash_at_second_sync(&disk, editor, |session| {
        let _ = session.branches().delete("feature");
    });
    let session = home.session(editor).unwrap();
    match session.branches().lookup("feature") {
        Ok(feature) => session.branches().switch(feature).unwrap(),
        Err(_) => {
            let again = session.branches().create("feature").map(|_| ());
            assert!(
                again.is_ok(),
                "a stale name holds the deleted branch's place: {again:?}"
            );
        }
    }
}

#[test]
fn a_branch_forbidding_branching_from_it_still_keeps_its_undo_history() {
    let (home, editor) = editor_home();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("bolt", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    home.governance()
        .protect(MAIN, BranchProtection::open().forbid_branch_from())
        .unwrap();
    assert!(editor.branches().create("copy").is_err());
    editor.history().undo().unwrap();
    assert_eq!(
        editor.history().lines().unwrap().len(),
        1,
        "the undone future keeps a line"
    );
    editor.history().redo().unwrap();
}

#[test]
fn a_crash_during_an_undo_never_parts_it_from_the_line_that_protects_the_future() {
    for (op, effect, landed) in [
        (MediaOp::Sync, FaultEffect::CrashBefore, false),
        (MediaOp::Sync, FaultEffect::CrashAfter, true),
        (MediaOp::AtomicReplace, FaultEffect::CrashBefore, true),
    ] {
        let disk = RamDisk::new();
        let (editor, head) = {
            let home = open_on(RamMedia::new(&disk), config());
            let editor = principal(&home, "editor", OWNER);
            let session = home.session(editor).unwrap();
            session
                .act::<Edit, _>(Run::Fresh, editor, None, |w| w.insert(part("bolt", 1, 1)))
                .and_then(Acted::executed)
                .unwrap();
            (editor, session.pin().unwrap().commit())
        };
        let opening = open_on(RamMedia::new(&disk), config()).media_counters();
        let before = if op == MediaOp::Sync {
            opening.file_syncs()
        } else {
            opening.atomic_replaces
        };
        // One record moves the head and keeps the future.
        let plan = FaultPlan::crash_at(op, before + 1, effect);
        {
            let home = open_on(RamMedia::with_faults(&disk, plan), config());
            let error = home.session(editor).unwrap().history().undo().unwrap_err();
            assert!(
                matches!(&error, worth_query_host::Error::Relational(e)
                if matches!(**e, worth_relational::Error::OutcomeUnknown(_))),
                "{op:?}: {error:?}"
            );
        }
        assert_eq!(disk.crashes(), 1);
        let home = open_on(RamMedia::new(&disk), config());
        let session = home.session(editor).unwrap();
        assert_eq!(session.pin().unwrap().commit() != head, landed);
        let lines = session.history().lines().unwrap();
        assert_eq!(lines.len(), usize::from(landed));
        for line in lines {
            let kept = session.pin_branch(line.line()).unwrap();
            assert_eq!(kept.commit(), head);
        }
    }
}
