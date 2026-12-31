//! Close refuses while holders live and reports them; transitions demand
//! their ability; compute jobs meter and cancel; keyed runs commit
//! once; commit diffs name the rows that changed.

use worth_query_decl::{Ability, Rights};
use worth_query_host::{
    Acted, ChangeKind, Error, Grant, GrantTarget, Run, RunKey, SnapshotRead, MAIN,
};
use worth_query_ops::{OpsReadExt, PinnedSnapshotOpsExt};

use super::fixture::{
    config, editor_home, principal, ram_home, text, CadOp, CadOps, EditCad, MigratePart, Part,
    EDITOR, SCOPE,
};

#[test]
fn close_refuses_with_a_census_until_every_holder_drops() {
    let (home, session) = editor_home();
    let snapshot = session.pin().unwrap();
    let refusal = home.close().expect_err("holders remain");
    let worth_query_runtime::ErrorInner::Relational(spine) =
        worth_query_runtime::error_inner(&refusal)
    else {
        panic!("the spine refuses the close, got {refusal:?}")
    };
    let worth_relational::Error::HoldersRemain(census) = &**spine else {
        panic!("holders remain, got {spine:?}")
    };
    assert_eq!((census.sessions, census.pinned_snapshots), (1, 1));
    // One code for the refusal, whichever layer reports it.
    assert_eq!(refusal.spec().code, "REL_HOLDERS_REMAIN");
    let late = home.session(session.principal()).map(|_| ());
    assert_eq!(late.unwrap_err().spec().code, "REL_HOME_CLOSED");
    drop(snapshot);
    drop(session);
    home.close().unwrap();
}

#[test]
fn program_transition_demands_the_declared_ability() {
    let home = super::fixture::open_on(
        worth_query_open::RamMedia::new(&worth_query_open::RamDisk::new()),
        config().program_transitions(Ability::Approve),
    );
    let editor = principal(&home, "editor", EDITOR);
    let refused = worth_query_ops::OpsHome::new(&home).run_transition(
        editor,
        MAIN,
        MigratePart {
            name: text("migrated"),
            x: 1,
            y: 1,
        },
    );
    assert!(
        refused.is_err(),
        "an editor without the transition ability may not migrate"
    );
    let admin = Grant::allow(
        worth_query_host::grant_named(b"migrator"),
        editor,
        Rights::of(&[Ability::Approve]),
        GrantTarget::Branch(MAIN),
    );
    home.govern(|tx| tx.grant(&admin)).unwrap();
    let (migrated, receipt) = worth_query_ops::OpsHome::new(&home)
        .run_transition(
            editor,
            MAIN,
            MigratePart {
                name: text("migrated"),
                x: 1,
                y: 1,
            },
        )
        .unwrap();
    assert!(receipt.commit().is_some());
    assert!(home
        .session(editor)
        .unwrap()
        .pin()
        .unwrap()
        .exists(migrated)
        .unwrap());
}

#[test]
fn keyed_run_commits_once_and_replays_the_retry() {
    let (_home, session) = editor_home();
    let first = session
        .act(
            Run::fresh(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text("bolt"),
                x: 1,
                y: 1,
            })
            .with_request_key(RunKey::unbounded([1; 32]).with_request([2; 32])),
        )
        .unwrap();
    let Acted::Executed(bolt, _) = first else {
        panic!("the first run executes")
    };
    let retry = session
        .act(
            Run::fresh(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text("bolt"),
                x: 1,
                y: 1,
            })
            .with_request_key(RunKey::unbounded([1; 32]).with_request([2; 32])),
        )
        .unwrap();
    assert!(matches!(retry, Acted::Replayed { .. }));
    let reused = session
        .act(
            Run::fresh(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text("other"),
                x: 1,
                y: 1,
            })
            .with_request_key(RunKey::unbounded([1; 32]).with_request([3; 32])),
        )
        .unwrap();
    assert!(matches!(reused, Acted::Conflict));
    assert!(session.pin().unwrap().exists(bolt).unwrap());
}

#[test]
fn a_commit_diff_names_inserted_updated_and_removed_rows() {
    let (_home, session) = editor_home();
    let res = session
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::InsertPart {
                        scope: None,
                        name: text("keep"),
                        x: 1,
                        y: 1,
                        cost: None,
                        notes: None,
                    },
                    CadOp::InsertPart {
                        scope: None,
                        name: text("gone"),
                        x: 2,
                        y: 2,
                        cost: None,
                        notes: None,
                    },
                ],
            },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let (keep, gone) = (res.parts[0], res.parts[1]);
    let from = session.pin().unwrap().commit();
    let added = session
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::SetPartX { part: keep, x: 5 },
                    CadOp::DeletePart { part: gone },
                    CadOp::InsertPart {
                        scope: None,
                        name: text("new"),
                        x: 3,
                        y: 3,
                        cost: None,
                        notes: None,
                    },
                ],
            },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .parts[0];
    let to = session.pin().unwrap().commit();
    let changes = (session
        .pin_at(worth_query_host::PinTarget::Commit(to))
        .unwrap())
    .diff_from(
        &session
            .pin_at(worth_query_host::PinTarget::Commit(from))
            .unwrap(),
    )
    .unwrap();
    let kind = |entity| {
        changes
            .iter()
            .find(|change| change.entity == entity)
            .map(|change| change.kind.clone())
    };
    assert_eq!(
        kind(keep.id()),
        Some(ChangeKind::Updated {
            fields: vec![Part::X.id()]
        })
    );
    assert_eq!(kind(gone.id()), Some(ChangeKind::Removed));
    assert_eq!(kind(added.id()), Some(ChangeKind::Inserted));
    assert_eq!(
        changes.len(),
        3,
        "the commit record is not a program row: {changes:?}"
    );
}

#[test]
fn transaction_feed_reports_batches_and_undo() {
    let home = ram_home();
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let feed = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .subscribe_transactions()
        .unwrap();
    session
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    let kinds: Vec<_> = feed
        .poll()
        .unwrap()
        .unwrap()
        .into_iter()
        .map(|event| event.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            worth_query_ops::TransactionKind::Action,
            worth_query_ops::TransactionKind::Undo
        ]
    );
    let _ = SCOPE;
}

#[test]
fn ordered_children_share_cancellation_and_the_run_budget() {
    use worth_query_host::ChargedBytes;
    use worth_query_ops::CancellationSource;

    let (_home, session) = editor_home();
    let launch = |stop| {
        session
            .pin()
            .unwrap()
            .compute_job(super::fixture::budget(5, u64::MAX), stop)
            .unwrap()
    };
    let cancel = CancellationSource::new();
    let job = launch(cancel.token());
    let stopped = job.run(|ctx| {
        let settled = ctx.work().map_ordered(&[1u8, 2], |child, &item| {
            child.charge(2, ChargedBytes::ZERO)?;
            Ok::<_, Error>(item)
        })?;
        assert_eq!(settled, [1, 2]);
        let pending = ctx.work().map_ordered(&[3u8, 4], |child, &item| {
            if item == 3 {
                cancel.cancel();
                assert!(child.is_cancelled());
            }
            child.checkpoint()?;
            Ok::<_, Error>(item)
        });
        assert_eq!(
            pending.unwrap_err().interruption(),
            Some(worth_query_host::Interruption::Cancelled)
        );
        Ok(())
    });
    assert_eq!(
        stopped.unwrap_err().interruption(),
        Some(worth_query_host::Interruption::Cancelled)
    );
    let fresh = launch(CancellationSource::new().token());
    let (_, ledger) = fresh
        .run(|ctx| {
            ctx.charge(1, 0)?;
            ctx.work()
                .map_ordered(&[3, 4], |child, _| child.charge(2, ChargedBytes::ZERO))?;
            Ok(())
        })
        .unwrap();
    assert_eq!(ledger.work_units(), 5);
    let over = fresh.run(|ctx| {
        ctx.charge(2, 0)?;
        Ok(ctx
            .work()
            .map_ordered(&[3, 4], |child, _| child.charge(2, ChargedBytes::ZERO))?)
    });
    assert_eq!(
        over.unwrap_err().interruption(),
        Some(worth_query_host::Interruption::BudgetExceeded)
    );
}
