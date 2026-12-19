//! Close refuses while holders live and reports them; transitions demand
//! their ability; compute jobs meter, cancel and resume; keyed runs commit
//! once; commit diffs name the rows that changed.

use worth_query_host::{
    Ability, Acted, ChangeKind, Error, ExecutionBudget, Grant, GrantTarget, Rights, Run, RunKey,
    MAIN,
};

use super::fixture::{config, editor_home, part, principal, ram_home, Edit, Part, EDITOR, SCOPE};

#[test]
fn close_refuses_with_a_census_until_every_holder_drops() {
    let (home, session) = editor_home();
    let snapshot = session.pin().unwrap();
    let refusal = home.close().expect_err("holders remain");
    let Error::Relational(spine) = &refusal else {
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
        worth_query_host::RamMedia::new(&worth_query_host::RamDisk::new()),
        config().program_transitions(Ability::Approve),
    );
    let editor = principal(&home, "editor", EDITOR);
    let refused = home.with_program_transition(editor, MAIN, |w| w.insert(part("migrated", 1, 1)));
    assert!(
        refused.is_err(),
        "an editor without the transition ability may not migrate"
    );
    let governance = home.governance();
    let admin = Grant::allow(
        governance.grant_id(b"migrator"),
        editor,
        Rights::of(&[Ability::Approve]),
        GrantTarget::Branch(MAIN),
    );
    governance.grant(&admin).unwrap();
    let (migrated, receipt) = home
        .with_program_transition(editor, MAIN, |w| w.insert(part("migrated", 1, 1)))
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
fn compute_job_checkpoints_and_resumes_and_stops_when_cancelled() {
    let (_home, session) = editor_home();
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part("bolt", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    let job = session
        .compute_job("tally", ExecutionBudget::new(Some(1_000), None))
        .unwrap();
    let (first, ledger) = job
        .run(|ctx| {
            assert!(ctx.resumed().is_none());
            ctx.charge(10, 0)?;
            ctx.checkpoint(b"half")?;
            Ok(5u32)
        })
        .unwrap();
    assert_eq!((first, ledger.work_units()), (5, 10));
    let again = session
        .compute_job("tally", ExecutionBudget::new(Some(1_000), None))
        .unwrap();
    let resumed = again
        .run(|ctx| Ok(ctx.resumed().map(<[u8]>::to_vec)))
        .unwrap()
        .0;
    assert_eq!(resumed.as_deref(), Some(&b"half"[..]));
    again.cancellation().cancel();
    assert!(again
        .run(|ctx| ctx.check_stop())
        .unwrap_err()
        .stop()
        .is_some());
    let over = session
        .compute_job("over", ExecutionBudget::new(Some(5), None))
        .unwrap();
    assert!(over.run(|ctx| ctx.charge(10, 0)).is_err());
}

#[test]
fn keyed_run_commits_once_and_replays_the_retry() {
    let (_home, session) = editor_home();
    let first = session
        .act::<Edit, _>(
            Run::Keyed {
                key: RunKey::unbounded([1; 32]),
                request: [2; 32],
            },
            session.principal(),
            None,
            |w| w.insert(part("bolt", 1, 1)),
        )
        .unwrap();
    let Acted::Executed(bolt, _) = first else {
        panic!("the first run executes")
    };
    let retry = session
        .act::<Edit, _>(
            Run::Keyed {
                key: RunKey::unbounded([1; 32]),
                request: [2; 32],
            },
            session.principal(),
            None,
            |w| w.insert(part("bolt", 1, 1)),
        )
        .unwrap();
    assert!(matches!(retry, Acted::Replayed { .. }));
    let reused = session
        .act::<Edit, _>(
            Run::Keyed {
                key: RunKey::unbounded([1; 32]),
                request: [3; 32],
            },
            session.principal(),
            None,
            |w| w.insert(part("other", 1, 1)),
        )
        .unwrap();
    assert!(matches!(reused, Acted::Conflict));
    assert!(session.pin().unwrap().exists(bolt).unwrap());
}

#[test]
fn a_commit_diff_names_inserted_updated_and_removed_rows() {
    let (_home, session) = editor_home();
    let (keep, gone) = session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            Ok((w.insert(part("keep", 1, 1))?, w.insert(part("gone", 2, 2))?))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let from = session.pin().unwrap().commit();
    let added = session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.set(keep, Part::X, 5)?;
            w.delete(gone)?;
            w.insert(part("new", 3, 3))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let to = session.pin().unwrap().commit();
    let changes = (session.pin_at(to).unwrap())
        .diff_from(&session.pin_at(from).unwrap())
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
    let feed = home.diagnostics().subscribe_transactions().unwrap();
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part("bolt", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    session.history().undo().unwrap();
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
            worth_query_host::TransactionKind::Action,
            worth_query_host::TransactionKind::Undo
        ]
    );
    let _ = SCOPE;
}

#[test]
fn checkpoint_requires_the_work_borrow_to_end() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/job_checkpoint.rs");
}

#[test]
fn cancelling_an_ordered_child_preserves_the_last_settled_checkpoint() {
    use worth_query_host::{CancelHandle, ChargedBytes, ExecutionStop};

    let (_home, session) = editor_home();
    let launch = || {
        session
            .compute_job("ordered", ExecutionBudget::new(Some(5), None))
            .unwrap()
    };
    let job = launch();
    let cancel: CancelHandle = job.cancellation();
    let stopped = job.run(|ctx| {
        let settled = ctx.work().map_ordered(&[1u8, 2], |child, &item| {
            child.charge(2, ChargedBytes::ZERO)?;
            Ok::<_, Error>(item)
        })?;
        ctx.checkpoint(&settled)?;
        let pending = ctx.work().map_ordered(&[3u8, 4], |child, &item| {
            if item == 3 {
                cancel.cancel();
                assert!(child.is_cancelled());
            }
            child.checkpoint()?;
            Ok::<_, Error>(item)
        });
        assert_eq!(pending.unwrap_err().stop(), Some(ExecutionStop::Cancelled));
        ctx.checkpoint(&[3, 4])
    });
    assert_eq!(stopped.unwrap_err().stop(), Some(ExecutionStop::Cancelled));
    let resumed = launch();
    let (_, ledger) = resumed
        .run(|ctx| {
            assert_eq!(ctx.resumed(), Some([1, 2].as_slice()));
            ctx.charge(1, 0)?;
            ctx.work()
                .map_ordered(&[3, 4], |child, _| child.charge(2, ChargedBytes::ZERO))?;
            Ok(())
        })
        .unwrap();
    assert_eq!(ledger.work_units(), 5);
    let over = resumed.run(|ctx| {
        ctx.charge(2, 0)?;
        Ok(ctx
            .work()
            .map_ordered(&[3, 4], |child, _| child.charge(2, ChargedBytes::ZERO))?)
    });
    assert_eq!(
        over.unwrap_err().stop(),
        Some(ExecutionStop::BudgetExceeded)
    );
}
