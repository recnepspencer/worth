use super::*;
use worth_query_host::{Session, SnapshotRead};
use worth_query_ops::AuditEvent;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LandingPath {
    Forward,
    UndoForward,
    UndoMerge,
}

#[test]
fn audit_undone_evidence_is_unavailable() {
    check_stale("undone", LandingPath::UndoForward);
}

#[test]
fn audit_undo_without_fast_forward_is_also_a_boundary() {
    check_stale("undone", LandingPath::UndoMerge);
}

#[test]
fn audit_fast_forward_overwritten_evidence_is_unavailable() {
    check_stale("changed", LandingPath::Forward);
}

#[test]
fn audit_fast_forward_deleted_evidence_is_unavailable() {
    check_stale("deleted", LandingPath::Forward);
}

fn moved_history(
    label: &str,
    path: LandingPath,
) -> (worth_devtools::VerifiedHistory, impl Fn() -> GateEvidence) {
    let dir = TempDir::new(label);
    let home =
        worth_query_open::HomeBuilder::<Builds>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .expect("home")
            .0;
    let actor = owner(&home);
    let mut dst = BackupArchive::create(&dir.0).expect("archive");
    let storage = &home;
    let mut policy = plan();
    policy.max_frames_per_range = 16;
    let base = worth_query_ops::OpsHome::new(storage)
        .start_archive(&mut dst, policy)
        .expect("base");
    worth_query_ops::OpsHome::new(storage)
        .activate_archive(&base)
        .expect("activation");
    grant_merge(&home, &actor);
    let (ancestor, head) = land(&actor, path);
    let tip = worth_query_ops::OpsHome::new(storage)
        .archive_step(&mut dst, 16)
        .expect("archive")
        .acknowledged
        .expect("ack");
    let coverage = dst
        .coverage(tip, RecoveryLimits::default())
        .expect("complete");
    use super::super::vectors::*;
    let (last_lsn, terminal, signature) = match path {
        LandingPath::Forward => (13, MOVE_FORWARD_ID, MOVE_FORWARD_SIG),
        LandingPath::UndoForward => (15, MOVE_UNDO_FORWARD_ID, MOVE_UNDO_FORWARD_SIG),
        LandingPath::UndoMerge => (16, MOVE_UNDO_MERGE_ID, MOVE_UNDO_MERGE_SIG),
    };
    let expected = ExpectedInterval {
        enrollment: MOVE_BASE_ID,
        terminal,
        base_lsn: 6,
        last_lsn,
    };
    let history = verify(&coverage, expected, MOVE_KEY, [MOVE_BASE_SIG, signature]);
    let records = history.records();
    let event = if path == LandingPath::UndoMerge {
        AuditEvent::Merge
    } else {
        AuditEvent::FastForward
    };
    assert_eq!(records.last().expect("landing").event, event);
    assert_eq!(
        records
            .iter()
            .any(|p| p.event == AuditEvent::Undo && p.target == Some(MAIN)),
        path != LandingPath::Forward
    );
    let claim = move || GateEvidence {
        target: MAIN,
        source_head: head,
        bases: vec![ancestor],
        scope: b"tests".to_vec(),
        producer: None,
        policy_version: None,
    };
    (history, claim)
}

#[test]
fn audit_home_writes_survive_branch_moves() {
    let (history, claim) = moved_history("home-control", LandingPath::UndoForward);
    let row = history
        .records()
        .first()
        .expect("grant")
        .writes
        .iter()
        .find(|w| w.home && w.after.is_some())
        .expect("Home write");
    assert_eq!(
        history.gate_evidence(history.summary().last_lsn(), &row.key, &claim(), |cell| {
            assert_eq!(Some(cell), row.after.as_deref());
            Some(claim())
        }),
        EvidenceCoverage::Included
    );
}

fn check_stale(old: &str, path: LandingPath) {
    let (history, claim) = moved_history(old, path);
    let records = history.records();
    // Treat the old value as a token for the claim. The decoder should
    // never receive it once the branch has moved to the candidate.
    let is_old = |cell: &[Value]| {
        cell.iter()
            .any(|v| matches!(v,Value::Text(s) if &**s == old))
    };
    let row = records
        .iter()
        .filter(|p| p.target == Some(MAIN))
        .flat_map(|p| &p.writes)
        .find(|w| !w.home && w.after.as_deref().is_some_and(is_old))
        .expect("old evidence");
    assert_eq!(
        history.gate_evidence(history.summary().last_lsn(), &row.key, &claim(), |cell| {
            is_old(cell).then(claim)
        }),
        EvidenceCoverage::EvidenceUnavailable
    );
}

fn land(actor: &Session<Builds>, path: LandingPath) -> (CommitId, CommitId) {
    let insert = |label: &str| {
        actor
            .act(Run::fresh(actor.principal(), Record {}), |w, _| {
                w.insert(Build {
                    evidence: text(label),
                    status: 1,
                })
            })
            .and_then(Acted::executed)
            .expect("insert")
            .0
    };
    let changed = insert("changed");
    let deleted = insert("deleted");
    let ancestor = actor.pin().expect("base").commit();
    let branches = actor.branches();
    let source = branches.create("candidate").expect("create");
    branches.switch(source).expect("switch");
    actor
        .act(Run::fresh(actor.principal(), Record {}), |w, _| {
            w.set(changed, Build::EVIDENCE, text("replacement"))?;
            w.delete(deleted)
        })
        .and_then(Acted::executed)
        .expect("candidate edits");
    let head = actor.pin().expect("candidate").commit();
    branches.switch(MAIN).expect("main");
    let undone = (path != LandingPath::Forward).then(|| {
        let row = insert("undone");
        actor
            .history()
            .undo(&actor.branch_head().expect("main head before undo"))
            .expect("undo");
        assert_eq!(actor.pin().expect("main").commit(), ancestor);
        row
    });
    if path == LandingPath::UndoMerge {
        insert("diverge");
    }
    let digest = branches
        .review(worth_query_host::ReviewTarget::Merge(source))
        .expect("preview")
        .digest()
        .expect("digest");
    branches
        .merge_branch(source, Some(digest), None)
        .expect("land");
    let landed = actor.pin().expect("landed");
    assert_eq!(landed.commit() == head, path != LandingPath::UndoMerge);
    assert_eq!(
        landed.row(changed).expect("changed").evidence.as_str(),
        "replacement"
    );
    assert!(!landed.exists(deleted).expect("deleted"));
    if let Some(row) = undone {
        assert!(!landed.exists(row).expect("undone"));
    }
    (ancestor, head)
}
