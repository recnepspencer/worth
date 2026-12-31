//! A branch and the records describing it land in one delta: a crash in
//! the middle of creating or deleting a named branch never leaves a branch
//! without its name and protection, or a name for a branch that is gone;
//! and a branch that forbids branching from it still keeps its own
//! history.

use worth_query_decl::{BranchProtection, EntityId};
use worth_query_host::{Acted, BranchId, Run, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::fixture::{config, editor_home, open_on, principal, text, Cad, InsertPart, OWNER};

type Session = worth_query_host::Session<Cad>;

/// Crashes `crashing` before and after each sync and each manifest replace
/// it performs, on a fresh world from `build` each time, and checks the
/// editor's session on the reopened home. The points are counted on an
/// identical twin, from the open, so a deferred epoch reservation is swept
/// with the operation's own record.
fn crash_throughout<T>(
    build: impl Fn() -> (RamDisk, EntityId, T),
    crashing: impl Fn(&Session),
    check: impl Fn(&Session, &T),
) {
    let (twin, editor, _) = build();
    let (opening, spent) = {
        let home = open_on(RamMedia::new(&twin), config());
        let opening = worth_query_ops::OpsHome::new(&home).media_counters();
        crashing(&home.session(editor).unwrap());
        (
            opening,
            worth_query_ops::OpsHome::new(&home)
                .media_counters()
                .since(&opening),
        )
    };
    assert!(spent.file_syncs() > 0 && spent.atomic_replaces > 0);
    let points = (1..=spent.file_syncs())
        .map(|n| (MediaOp::Sync, opening.file_syncs() + n))
        .chain(
            (1..=spent.atomic_replaces)
                .map(|n| (MediaOp::AtomicReplace, opening.atomic_replaces + n)),
        );
    for (op, at) in points {
        for effect in [FaultEffect::CrashBefore, FaultEffect::CrashAfter] {
            let (disk, editor, world) = build();
            {
                let plan = FaultPlan::crash_at(op, at, effect);
                let home = open_on(RamMedia::with_faults(&disk, plan), config());
                crashing(&home.session(editor).unwrap());
            }
            assert_eq!(disk.crashes(), 1, "{op:?} {at} {effect:?}");
            let home = open_on(RamMedia::new(&disk), config());
            check(&home.session(editor).unwrap(), &world);
        }
    }
}

#[test]
fn a_crash_while_creating_a_named_branch_never_leaves_it_unnamed_or_unprotected() {
    let build = || {
        let disk = RamDisk::new();
        let home = open_on(RamMedia::new(&disk), config());
        let editor = principal(&home, "editor", OWNER);
        let before = worth_query_ops::OpsHome::new(&home).media_counters();
        let session = home.session(editor).unwrap();
        let probe = session.branches().create("probe").unwrap();
        session.branches().delete("probe").unwrap();
        let probe = BranchId::new(probe.get() + 1);
        assert_eq!(session.branches().create("probe").unwrap(), probe);
        let spent = worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .since(&before);
        assert_eq!(spent.atomic_replaces, 0);
        assert_eq!(
            spent.syncs(),
            6,
            "a create, a delete and a create each do one WAL sync + one durable_tail sync"
        );
        drop((session, home));
        (disk, editor, probe)
    };
    crash_throughout(
        build,
        |session| {
            let _ = session.branches().create("release/1.0");
        },
        |session, probe| match session.branches().lookup("release/1.0") {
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
        },
    );
}

#[test]
fn a_crash_while_deleting_a_named_branch_never_leaves_its_name_behind() {
    let build = || {
        let disk = RamDisk::new();
        let home = open_on(RamMedia::new(&disk), config());
        let editor = principal(&home, "editor", OWNER);
        home.session(editor)
            .unwrap()
            .branches()
            .create("feature")
            .unwrap();
        drop(home);
        (disk, editor, ())
    };
    crash_throughout(
        build,
        |session| {
            let _ = session.branches().delete("feature");
        },
        |session, ()| match session.branches().lookup("feature") {
            Ok(feature) => session.branches().switch(feature).unwrap(),
            Err(_) => {
                let again = session.branches().create("feature").map(|_| ());
                assert!(
                    again.is_ok(),
                    "a stale name holds the deleted branch's place: {again:?}"
                );
            }
        },
    );
}

#[test]
fn a_branch_forbidding_branching_from_it_still_keeps_its_undo_history() {
    let (home, editor) = editor_home();
    editor
        .act(Run::fresh(InsertPart {
            scope: None,
            name: text("bolt"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .protect(MAIN, BranchProtection::open().forbid_branch_from())
        .unwrap();
    assert!(editor.branches().create("copy").is_err());
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    assert_eq!(
        editor.history().lines().unwrap().len(),
        1,
        "the undone future keeps a line"
    );
    editor
        .history()
        .redo(&editor.branch_head().unwrap())
        .unwrap();
}

#[test]
fn a_crash_during_an_undo_never_parts_it_from_the_line_that_protects_the_future() {
    for (op, effect, landed) in [
        (MediaOp::Sync, FaultEffect::CrashBefore, false),
        (MediaOp::Sync, FaultEffect::CrashAfter, true),
        (MediaOp::Write, FaultEffect::CrashBefore, true),
    ] {
        let world = || {
            let disk = RamDisk::new();
            let home = open_on(RamMedia::new(&disk), config());
            let editor = principal(&home, "editor", OWNER);
            let session = home.session(editor).unwrap();
            session
                .act(Run::fresh(InsertPart {
                    scope: None,
                    name: text("bolt"),
                    x: 1,
                    y: 1,
                }))
                .and_then(Acted::executed)
                .unwrap();
            let head = session.pin().unwrap().commit();
            drop((session, home));
            (disk, editor, head)
        };
        let count = |m: worth_store::MediaCounterSnapshot| {
            if op == MediaOp::Sync {
                m.file_syncs()
            } else {
                m.writes
            }
        };
        // One record moves the head and keeps the future. With ping-pong
        // durable_tail, undo does 1 WAL sync followed by 1 durable_tail write+sync;
        // fault the WAL sync (opening + undo - 1) and the durable_tail write (opening + undo).
        let (twin, editor, _) = world();
        let undo = {
            let home = open_on(RamMedia::new(&twin), config());
            let before = worth_query_ops::OpsHome::new(&home).media_counters();
            let session = home.session(editor).unwrap();
            session
                .history()
                .undo(&session.branch_head().unwrap())
                .unwrap();
            count(
                worth_query_ops::OpsHome::new(&home)
                    .media_counters()
                    .since(&before),
            )
        };
        let (disk, editor, head) = world();
        let opening = count(
            worth_query_ops::OpsHome::new(&open_on(RamMedia::new(&disk), config()))
                .media_counters(),
        );
        let nth = if op == MediaOp::Sync {
            opening + undo - 1
        } else {
            // `opening` defers its incarnation (0 Write ops); `undo` issues one
            // `MediaOp::Write` for `durable_tail` (WAL uses `MediaOp::Append`).
            1
        };
        let plan = FaultPlan::crash_at(op, nth, effect);
        {
            let home = open_on(RamMedia::with_faults(&disk, plan), config());
            let session = home.session(editor).unwrap();
            let error = session
                .history()
                .undo(&session.branch_head().unwrap())
                .unwrap_err();
            assert!(
                matches!(worth_query_runtime::error_inner(&error), worth_query_runtime::ErrorInner::Relational(e)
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
            let kept = session
                .pin_at(worth_query_host::PinTarget::Branch(line.line()))
                .unwrap();
            assert_eq!(kept.commit(), head);
        }
    }
}
