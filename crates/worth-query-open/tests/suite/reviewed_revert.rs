//! Inspection and publication through the application facade.
use super::fixture::{config, open_on, principal, Cad, CadOp, EditCad, Part, OWNER};
use worth_query_decl::EntityRef;
use worth_query_host::{Acted, CommitId, Run, Session, Side, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::OpsSessionExt;
use worth_query_ops::TransactionKind;

fn write(s: &Session<Cad>, row: EntityRef<Part>, x: Option<i64>, y: Option<i64>) -> CommitId {
    let mut ops = Vec::new();
    if let Some(x) = x {
        ops.push(CadOp::SetPartX { part: row, x });
    }
    if let Some(y) = y {
        ops.push(CadOp::SetPartY { part: row, y });
    }
    s.act(Run::fresh(EditCad {
        batch: super::fixture::CadOps { ops },
    }))
    .and_then(Acted::executed)
    .unwrap()
    .1
    .commit()
    .unwrap()
}

fn start(disk: &RamDisk) -> (worth_query_host::Home<Cad>, Session<Cad>, EntityRef<Part>) {
    let home = open_on(RamMedia::new(disk), config());
    let s = home.session(principal(&home, "maker", OWNER)).unwrap();
    let (row, _) = s
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("plate"),
            x: 2,
            y: 0,
        }))
        .and_then(Acted::executed)
        .unwrap();
    (home, s, row)
}

fn vectors() -> Vec<i64> {
    include_str!("../../../../proofs/lean/merge_candidate/MergeCandidate.lean")
        .lines()
        .find_map(|s| s.strip_prefix("def revertVectors : List Nat := ["))
        .unwrap()
        .trim_end_matches(']')
        .split(", ")
        .map(|x| x.parse().unwrap())
        .collect()
}
#[test]
fn later_sibling_survives_reopen() {
    let disk = RamDisk::new();
    let (home, s, row) = start(&disk);
    let who = s.principal();
    let selected = write(&s, row, Some(3), None);
    write(&s, row, None, Some(9));
    let current = write(&s, row, Some(4), None);
    let b = s.branches();
    assert!(b.revert_commit(selected).is_err());
    use worth_query_ops::OpsConflictReviewExt;
    let r = b
        .review(worth_query_host::ReviewTarget::Revert(selected))
        .unwrap();
    let (r_current, r_selected, _) = r.revert_commits().unwrap();
    assert_eq!(r_current, current);
    assert_eq!(r_selected, selected);
    let feed = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .subscribe_transactions()
        .unwrap();
    let sides = r
        .inspect_revert_sides(|a, b, c| Ok([a.view(row)?.x, b.view(row)?.x, c.view(row)?.x]))
        .unwrap();
    assert_eq!(sides, vectors()[..3]);
    assert!(r.with_candidate(|_| Ok(())).is_err());
    let [_field] = r.conflicts() else {
        panic!("one disputed thickness")
    };
    let candidate = |side| {
        let mut copy = b
            .review(worth_query_host::ReviewTarget::Revert(selected))
            .unwrap();
        let field = copy.conflicts()[0].clone();
        assert_eq!(copy.chosen(&field).unwrap(), None);
        copy.resolve(&field, side).unwrap();
        assert_eq!(
            copy.chosen(&field).unwrap(),
            Some(worth_query_host::Resolution::Side(side))
        );
        // A different review must reject a conflict issued by `copy`.
        assert!(r.chosen(&field).is_err());
        let vals = copy
            .with_candidate(|v| {
                let p = v.view(row)?;
                Ok((p.x, p.y))
            })
            .unwrap();
        (copy, vals)
    };
    let (keep, values) = candidate(Side::Target);
    assert_eq!(values, (vectors()[5], vectors()[3]));
    drop(keep);
    let (restore, values) = candidate(Side::Source);
    assert_eq!(values, (vectors()[4], vectors()[3]));
    assert!(feed.poll().unwrap().unwrap().is_empty());
    assert_eq!(s.pin().unwrap().commit(), current);
    let worth_query_host::LandingOutcome::Landed { receipt } = restore.commit(None, None).unwrap()
    else {
        panic!("expected revert to land")
    };
    let landed = receipt.commit().unwrap();
    assert_eq!(feed.poll().unwrap().unwrap().len(), 1);
    drop(feed);
    drop(s);
    drop(home);
    let reopened = open_on(RamMedia::new(&disk), config());
    let s = reopened.session(who).unwrap();
    let info = s.commit_info(landed).unwrap().unwrap();
    assert_eq!(info.kind(), TransactionKind::Revert);
    assert_eq!(info.parents(), &[current]);
    assert_eq!(info.replayed_from(), Some(selected));
    let p = s.pin().unwrap().view(row).unwrap();
    assert_eq!((p.x, p.y), (2, 9));
}

use super::fixture::{SCOPE, VIEWER};
use worth_query_decl::BranchProtection;
use worth_query_host::{Error, GrantTarget, MAIN};
use Side::{Source as RestoreBefore, Target as KeepCurrent};

#[test]
fn choice_scope_requires_fresh_subject_actor_and_target() {
    let (home, s, row) = start(&RamDisk::new());
    let other = home.session(principal(&home, "other", OWNER)).unwrap();
    let b = s.branches();
    let selected = write(&s, row, Some(3), Some(8));
    let head = write(&s, row, Some(4), Some(9));
    let review = || {
        b.review(worth_query_host::ReviewTarget::Revert(selected))
            .unwrap()
    };
    let r = review();
    assert_eq!(
        r.conflicts()
            .iter()
            .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
            .count(),
        2
    );
    let _ = other;
    let resolve = |first: usize| {
        let mut copy = review();
        let conflicts = copy.conflicts().to_vec();
        copy.resolve(&conflicts[first], RestoreBefore).unwrap();
        copy.resolve(&conflicts[1 - first], RestoreBefore).unwrap();
        let vals = copy
            .with_candidate(|v| {
                let p = v.view(row)?;
                Ok((p.x, p.y))
            })
            .unwrap();
        (copy, vals)
    };
    let (a, x) = resolve(0);
    let (c, y) = resolve(1);
    assert_eq!(x, y);
    assert_eq!(x, (2, 0));
    let work = b.create("work").unwrap();
    b.switch(work).unwrap();
    assert!(c.commit(None, None).is_err());
    assert_eq!(s.pin().unwrap().commit(), head);
    b.switch(MAIN).unwrap();
    drop(a);
    assert_eq!(s.pin().unwrap().commit(), head);
}

#[test]
fn protection_admits_shared_and_delete_only_but_never_direct_closed() {
    let (home, s, row) = start(&RamDisk::new());
    let b = s.branches();
    let shared = BranchProtection::open().share_workspace();
    for policy in [shared, shared.forbid_delete()] {
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .protect(MAIN, policy)
            .unwrap();
        let selected = write(&s, row, Some(3), None);
        let r = b
            .review(worth_query_host::ReviewTarget::Revert(selected))
            .unwrap();
        r.with_candidate(|_| Ok(())).unwrap();
        let worth_query_host::LandingOutcome::Landed { receipt } = r.commit(None, None).unwrap()
        else {
            panic!("expected revert to land")
        };
        assert!(receipt.changed());
        assert_eq!(s.pin().unwrap().view(row).unwrap().x, 2);
    }
    let selected = write(&s, row, Some(3), None);
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .protect(MAIN, shared.forbid_direct_writes())
        .unwrap();
    let before = s.branch_head().unwrap();
    let shown = b
        .review(worth_query_host::ReviewTarget::Revert(selected))
        .unwrap();
    let x = shown.with_candidate(|v| Ok(v.view(row)?.x)).unwrap();
    assert_eq!(x, 2);
    let start = worth_query_ops::OpsHome::new(&home).media_counters();
    for error in [
        shown.commit(None, None).unwrap_err(),
        b.revert_commit(selected).unwrap_err(),
    ] {
        assert!(
            matches!(&error,__e if __e.code() == "AUTHZ_DIRECT_WRITE_FORBIDDEN"),
            "{error:?}"
        );
    }
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .since(&start)
            .writes as i64,
        vectors()[8]
    );
    assert_eq!(s.branch_head().unwrap(), before);
}

#[test]
fn stale_and_revoked_answers_never_escape() {
    let (home, s, row) = start(&RamDisk::new());
    let selected = write(&s, row, Some(3), None);
    let b = s.branches();
    use worth_query_ops::OpsConflictReviewExt;
    let stage = || {
        let r = b
            .review(worth_query_host::ReviewTarget::Revert(selected))
            .unwrap();
        r.with_candidate(|_| Ok(())).unwrap();
        r
    };
    let shown = stage();
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(s.pin().unwrap().commit(), selected);
    assert!(shown.commit(None, None).is_err());
    let shown = stage();
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .protect(MAIN, BranchProtection::open().forbid_delete())
        .unwrap();
    assert!(shown.commit(None, None).is_err());
    let r = b
        .review(worth_query_host::ReviewTarget::Revert(selected))
        .unwrap();
    let answer = r.inspect_revert_sides(|_, v, _| {
        let x = v.view(row)?.x;
        home.govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(SCOPE),
                worth_query_host::grant_named(b"maker"),
            )
        })?;
        Ok(x)
    });
    assert!(
        matches!(answer, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{answer:?}"
    );
}

#[test]
fn disclosure_withholds_clean_and_disputed_selections_alike() {
    let twin = |later| {
        let (home, s, row) = start(&RamDisk::new());
        let limited = home.session(principal(&home, "limited", VIEWER)).unwrap();
        let selected = write(&s, row, Some(3), None);
        write(&s, row, later, Some(9));
        let b = s.branches();
        let branch = b.create("foreign").unwrap();
        b.switch(branch).unwrap();
        let foreign = write(&s, row, Some(6), None);
        b.switch(MAIN).unwrap();
        assert_eq!(
            b.review(worth_query_host::ReviewTarget::Revert(selected))
                .unwrap()
                .conflicts()
                .len(),
            usize::from(later.is_some())
        );
        assert!(limited.commit_info(selected).unwrap().is_some());
        let unknown = |session: &Session<Cad>, id| {
            let e = session
                .branches()
                .review(worth_query_host::ReviewTarget::Revert(id))
                .err()
                .unwrap();
            assert!(
                matches!(&e, __e if __e.code() == "REL_UNKNOWN_COMMIT"),
                "{e:?}"
            );
            format!("{:?}", e.spec())
        };
        let safe = unknown(&limited, selected);
        assert_eq!(safe, unknown(&s, foreign));
        safe
    };
    assert_eq!(twin(None), twin(Some(4)));
}

#[test]
fn keep_current_publishes_no_empty_record() {
    let (_home, s, row) = start(&RamDisk::new());
    let selected = write(&s, row, Some(3), None);
    write(&s, row, Some(4), None);
    let before = s.branch_head().unwrap();
    let b = s.branches();
    let mut r = b
        .review(worth_query_host::ReviewTarget::Revert(selected))
        .unwrap();
    let field = r.conflicts()[0].clone();
    r.resolve(&field, KeepCurrent).unwrap();
    r.with_candidate(|_| Ok(())).unwrap();
    let worth_query_host::LandingOutcome::Landed { receipt } = r.commit(None, None).unwrap() else {
        panic!("expected keep-current revert")
    };
    assert!(!receipt.changed());
    assert_eq!(receipt.lsn(), 0);
    assert_eq!(s.branch_head().unwrap(), before);
}

mod sequence;

#[test]
fn stale_and_revoked_expiring_write_and_wrong_purpose() {
    use super::fixture::{clock, config_at, grant};
    use std::time::Duration;
    use worth_query_decl::{Rights, Timestamp};
    use worth_query_host::Grant;
    let time = clock();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(time.clone()));
    let s = home.session(principal(&home, "owner", OWNER)).unwrap();
    let row = s
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("part"),
            x: 2,
            y: 0,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let id = write(&s, row, Some(3), None);
    let who = home
        .govern(|tx| tx.set_principal(b"temporary", true))
        .unwrap()
        .0;
    grant(&home, ("temporary", who), OWNER, GrantTarget::Branch(MAIN));
    let target = GrantTarget::Scope(SCOPE);
    let access = Grant::allow(
        worth_query_host::grant_named(b"window"),
        who,
        Rights::of(OWNER),
        target,
    )
    .expiring_at(Timestamp::from_unix_micros(1_000_001));
    home.govern(|tx| tx.grant(&access)).unwrap();
    let temp = home.session(who).unwrap();
    let b = temp.branches();
    let shown = b
        .review(worth_query_host::ReviewTarget::Revert(id))
        .unwrap();
    shown.with_candidate(|_| Ok(())).unwrap();
    time.advance(Duration::from_micros(1)).unwrap();
    assert!(shown.commit(None, None).is_err());
    assert_eq!(s.pin().unwrap().commit(), id);
}

#[test]
fn refused_callback_and_unwind_install_nothing() {
    let (home, s, row) = start(&RamDisk::new());
    let id = write(&s, row, Some(3), None);
    let r = s
        .branches()
        .review(worth_query_host::ReviewTarget::Revert(id))
        .unwrap();
    let media = worth_query_ops::OpsHome::new(&home).media_counters();
    let error = r.with_candidate(|_| Err::<(), _>(Error::release_unavailable()));
    assert!(matches!(error, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"));
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = r.with_candidate::<()>(|_| panic!("cancel review"));
    }))
    .is_err());
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .since(&media)
            .writes,
        0
    );
    assert_eq!(s.pin().unwrap().commit(), id);
}

mod prior_placement;
