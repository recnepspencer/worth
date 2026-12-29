//! Rolling a program's row rules out across a fleet of branches: a branch
//! whose head was checked against another rule set is pending until it is
//! reconciled; a ratchet still admits its writes, a strict home refuses
//! them; a merge from a pending source is fenced by every rule; undo takes
//! the stamp back; reconciliation runs per branch in parallel, is watched,
//! and survives a crash and a checkpoint.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_authz::FieldPolicy;
use worth_home::{ForkNote, ForkPlan, ForkProtection, Home, MergeOptions};
use worth_id::BranchId;
use worth_relational::{
    AspectDecl, DurabilityPolicy, Error, InvariantDecl, InvariantRefusal, InvariantScope,
    RolloutPosture, Schema, ScopedRow, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{ManualClock, Value};

use super::fixture::{clock, config, label, LABEL, NODE};
use super::gates::{spawn, Gate};

/// `LABEL` rows `[name, rank]`; `capped` adds the rule "rank below ten",
/// which runs through `gate` when given.
fn program(capped: bool, gate: Option<Arc<Gate>>) -> Schema {
    let open = FieldPolicy::Open;
    let builder =
        Schema::builder()
            .table(NODE)
            .aspect(AspectDecl::fields(LABEL, NODE, &[open, open]));
    let builder = match capped {
        false => builder,
        true => builder.invariant(InvariantDecl::new(
            ("rank below ten", NODE),
            &[LABEL],
            |changed| Ok(InvariantScope::Row(changed.entity)),
            move |_, rows, _| {
                if let Some(gate) = &gate {
                    gate.pass();
                }
                let high = |row: &ScopedRow| {
                    let rank = row.aspects[0].as_deref().and_then(|fields| fields.get(1));
                    matches!(rank, Some(Value::Int(rank)) if *rank >= 10)
                };
                match rows.iter().any(high) {
                    true => Err(InvariantRefusal("a rank of ten or more".into())),
                    false => Ok(()),
                }
            },
        )),
    };
    builder.build().unwrap()
}

struct Fleet {
    disk: RamDisk,
    clock: Arc<ManualClock>,
    branches: Vec<BranchId>,
}

impl Fleet {
    /// One durable branch per entry of `ranks`, each holding a node of
    /// every rank listed, all written before the rule existed.
    fn before_the_rule(ranks: &[&[i64]]) -> Self {
        let (disk, clock) = (RamDisk::new(), clock());
        let home = Home::open(RamMedia::new(&disk), program(false, None), config(&clock))
            .unwrap()
            .0;
        let branches = ranks
            .iter()
            .map(|ranks| {
                let branch = home
                    .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
                    .unwrap();
                for rank in *ranks {
                    home.act(branch, |tx| Ok(label(tx, &format!("r{rank}"), *rank)))
                        .unwrap();
                }
                branch
            })
            .collect();
        home.close().unwrap();
        Self {
            disk,
            clock,
            branches,
        }
    }

    /// The home under the capped program.
    fn open(&self, posture: RolloutPosture, gate: Option<Arc<Gate>>) -> Home {
        let config = config(&self.clock).rollout(posture);
        Home::open(RamMedia::new(&self.disk), program(true, gate), config)
            .unwrap()
            .0
    }
}

fn pending(home: &Home) -> Vec<BranchId> {
    home.reconciliation_status().unwrap().pending
}

fn write(home: &Home, branch: BranchId, rank: i64) -> Result<(), Error> {
    home.act(branch, |tx| Ok(label(tx, "new", rank))).map(drop)
}

#[test]
fn branches_checked_against_another_rule_set_are_pending() {
    let fleet = Fleet::before_the_rule(&[&[1], &[2]]);
    let home = fleet.open(RolloutPosture::Ratchet, None);
    let status = home.reconciliation_status().unwrap();
    assert_eq!(status.target, home.schema().invariant_digest());
    assert_eq!(status.pending, fleet.branches);
    assert_eq!(
        status.reconciled,
        vec![MAIN],
        "an empty history keeps every rule"
    );
    assert!(!status.all_reconciled);
}

#[test]
fn a_ratchet_admits_writes_to_a_pending_branch_but_checks_the_rows_written() {
    let fleet = Fleet::before_the_rule(&[&[40]]);
    let home = fleet.open(RolloutPosture::Ratchet, None);
    let branch = fleet.branches[0];
    write(&home, branch, 3).unwrap();
    assert!(matches!(
        write(&home, branch, 50),
        Err(Error::RuleViolated {
            rule: "rank below ten",
            ..
        })
    ));
    assert_eq!(
        pending(&home),
        vec![branch],
        "its old rows were never checked"
    );
    assert!(matches!(
        home.reconcile_branch(branch),
        Err(Error::RuleViolated {
            rule: "rank below ten",
            ..
        })
    ));
    assert_eq!(pending(&home), vec![branch]);
}

#[test]
fn a_strict_home_refuses_writes_until_the_branch_is_reconciled() {
    let fleet = Fleet::before_the_rule(&[&[1]]);
    let home = fleet.open(RolloutPosture::Strict, None);
    let branch = fleet.branches[0];
    let head = home.branch(branch).unwrap().head();
    let refused = write(&home, branch, 2).unwrap_err();
    assert!(matches!(refused, Error::BranchNeedsReconciliation { branch: b } if b == branch));
    assert_eq!(refused.spec().code, "REL_BRANCH_NEEDS_RECONCILIATION");
    assert_eq!(home.branch(branch).unwrap().head(), head);
    home.reconcile_branch(branch).unwrap();
    assert!(
        home.branch(branch).unwrap().reconciled_invariants() == home.schema().invariant_digest()
    );
    write(&home, branch, 2).unwrap();
    write(&home, MAIN, 2).unwrap();
}

#[test]
fn a_merge_from_a_pending_source_that_breaks_a_rule_is_refused() {
    let fleet = Fleet::before_the_rule(&[&[50], &[60]]);
    let home = fleet.open(RolloutPosture::Ratchet, None);
    let (fast, three_way) = (fleet.branches[0], fleet.branches[1]);
    let head = home.branch(MAIN).unwrap().head();
    let options = MergeOptions::default();
    assert!(matches!(
        home.merge_branch(MAIN, fast, &options, None),
        Err(Error::RuleViolated {
            rule: "rank below ten",
            ..
        })
    ));
    assert_eq!(home.branch(MAIN).unwrap().head(), head, "no fast-forward");
    write(&home, MAIN, 1).unwrap();
    let head = home.branch(MAIN).unwrap().head();
    assert!(matches!(
        home.merge_branch(MAIN, three_way, &options, None),
        Err(Error::RuleViolated {
            rule: "rank below ten",
            ..
        })
    ));
    assert_eq!(home.branch(MAIN).unwrap().head(), head, "no merge commit");
    assert!(!pending(&home).contains(&MAIN));
}

#[test]
fn a_merge_from_a_clean_pending_source_lands_and_leaves_the_target_reconciled() {
    let fleet = Fleet::before_the_rule(&[&[1], &[2]]);
    let home = fleet.open(RolloutPosture::Ratchet, None);
    let (fast, three_way) = (fleet.branches[0], fleet.branches[1]);
    let options = MergeOptions::default();
    let target = home.schema().invariant_digest();
    home.merge_branch(MAIN, fast, &options, None).unwrap();
    assert_eq!(
        home.branch(MAIN).unwrap().head(),
        home.branch(fast).unwrap().head()
    );
    assert_eq!(home.branch(MAIN).unwrap().reconciled_invariants(), target);
    home.merge_branch(MAIN, three_way, &options, None).unwrap();
    assert_eq!(home.branch(MAIN).unwrap().reconciled_invariants(), target);
    assert_eq!(pending(&home), fleet.branches, "the sources stay pending");
}

#[test]
fn a_three_way_merge_from_a_clean_pending_source_stamps_a_pending_target_reconciled() {
    let fleet = Fleet::before_the_rule(&[&[1], &[2]]);
    let home = fleet.open(RolloutPosture::Ratchet, None);
    let (target, source) = (fleet.branches[0], fleet.branches[1]);
    home.merge_branch(target, source, &MergeOptions::default(), None)
        .unwrap();
    let stamp = home.branch(target).unwrap().reconciled_invariants();
    assert_eq!(stamp, home.schema().invariant_digest());
    assert_eq!(pending(&home), vec![source]);
}

#[test]
fn a_merge_from_a_pending_source_is_refused_by_the_targets_own_unchecked_rows() {
    let fleet = Fleet::before_the_rule(&[&[50], &[2]]);
    let home = fleet.open(RolloutPosture::Ratchet, None);
    let (target, source) = (fleet.branches[0], fleet.branches[1]);
    let head = home.branch(target).unwrap().head();
    let refused = home.merge_branch(target, source, &MergeOptions::default(), None);
    assert!(matches!(
        refused,
        Err(Error::RuleViolated {
            rule: "rank below ten",
            ..
        })
    ));
    assert_eq!(home.branch(target).unwrap().head(), head);
}

#[test]
fn fast_forwarding_from_a_reconciled_branch_keeps_the_target_reconciled() {
    let fleet = Fleet::before_the_rule(&[&[1]]);
    let home = fleet.open(RolloutPosture::Strict, None);
    let (fast, options) = (fleet.branches[0], MergeOptions::default());
    let target = home.schema().invariant_digest();
    let staging = home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    // MAIN moves to a commit stamped before the rule: its branch carries
    // the rule's stamp, the commit it points at does not.
    home.merge_branch(MAIN, fast, &options, None).unwrap();
    home.merge_branch(staging, MAIN, &options, None).unwrap();
    assert_eq!(
        home.branch(staging).unwrap().head(),
        home.branch(fast).unwrap().head()
    );
    assert_eq!(
        home.branch(staging).unwrap().reconciled_invariants(),
        target
    );
    write(&home, staging, 2).unwrap();
}

#[test]
fn undoing_a_reconcile_takes_the_stamp_back_and_redo_restores_it() {
    let fleet = Fleet::before_the_rule(&[&[1]]);
    let home = fleet.open(RolloutPosture::Ratchet, None);
    let branch = fleet.branches[0];
    home.reconcile_branch(branch).unwrap();
    assert!(pending(&home).is_empty());
    home.undo(&home.expected_head(branch).unwrap(), None)
        .unwrap();
    assert_eq!(pending(&home), vec![branch]);
    home.expected_head(branch)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    assert!(pending(&home).is_empty());
}

#[test]
fn a_branch_held_mid_reconciliation_holds_up_no_other_branch() {
    let fleet = Fleet::before_the_rule(&[&[1], &[2], &[3], &[4]]);
    let gate = Arc::new(Gate::default());
    let home = fleet.open(RolloutPosture::Ratchet, Some(Arc::clone(&gate)));
    let (held, free) = fleet.branches.split_first().unwrap();
    gate.arm();
    let mut checking = {
        let (home, held) = (home.clone(), *held);
        spawn(move || home.reconcile_branch(held))
    };
    gate.await_parked();
    let others: Vec<_> = free
        .iter()
        .map(|branch| {
            let (home, branch) = (home.clone(), *branch);
            spawn(move || home.reconcile_branch(branch))
        })
        .collect();
    for other in others {
        other.finish("a free branch's reconciliation").unwrap();
    }
    assert!(!checking.finished());
    assert_eq!(pending(&home), vec![*held]);
    gate.release();
    checking.finish("the held reconciliation").unwrap();
    assert!(home.reconciliation_status().unwrap().all_reconciled);
}

#[test]
fn a_watch_is_delivered_the_status_once_the_last_pending_branch_reconciles() {
    let fleet = Fleet::before_the_rule(&[&[1], &[2], &[3]]);
    let home = fleet.open(RolloutPosture::Ratchet, None);
    let watch = home.watch_reconciliation().unwrap();
    let dirty = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&dirty);
    watch
        .listen(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    let (last, first) = fleet.branches.split_last().unwrap();
    for branch in first {
        home.reconcile_branch(*branch).unwrap();
    }
    assert!(watch.poll().unwrap().0.is_empty());
    assert_eq!(dirty.load(Ordering::SeqCst), 0);
    home.reconcile_branch(*last).unwrap();
    let cleared = home.reconciliation_status().unwrap();
    home.undo(&home.expected_head(*last).unwrap(), None)
        .unwrap();
    assert_eq!(pending(&home), vec![*last]);
    let joined = home.watch_reconciliation().unwrap();
    home.expected_head(*last)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    assert_eq!(joined.poll().unwrap().0.len(), 1);
    let (delivered, missed) = watch.poll().unwrap();
    assert_eq!((delivered.len(), missed), (2, 0));
    for edge in delivered {
        assert_eq!(edge.target, cleared.target);
        assert_eq!(edge.branches, cleared.reconciled);
    }
    assert_eq!(dirty.load(Ordering::SeqCst), 1);
}

#[test]
fn a_reconciled_stamp_survives_a_crash_and_a_checkpointed_reopen() {
    let fleet = Fleet::before_the_rule(&[&[1], &[2]]);
    let home = fleet.open(RolloutPosture::Ratchet, None);
    let (done, left) = (fleet.branches[0], fleet.branches[1]);
    home.reconcile_branch(done).unwrap();
    fleet.disk.crash();
    drop(home);
    let replayed = fleet.open(RolloutPosture::Ratchet, None);
    assert_eq!(pending(&replayed), vec![left], "replayed from the log");
    replayed.close().unwrap();
    drop(replayed);
    let (checkpointed, report) = Home::open(
        RamMedia::new(&fleet.disk),
        program(true, None),
        config(&fleet.clock),
    )
    .unwrap();
    assert!(report.from_checkpoint);
    assert_eq!(
        pending(&checkpointed),
        vec![left],
        "loaded from the checkpoint"
    );
}

/// A pin takes no write, so a rollout never waits on one; the branch a
/// bookmark is continued on is pending like any other.
#[test]
fn a_rollout_completes_over_a_bookmark_taken_before_the_rule() {
    let fleet = Fleet::before_the_rule(&[&[1]]);
    let branch = fleet.branches[0];
    let history = || ForkPlan {
        protection: ForkProtection::HistoryLine,
        ..DurabilityPolicy::PowerLossDurable.into()
    };
    let (media, config) = (RamMedia::new(&fleet.disk), config(&fleet.clock));
    let before = Home::open(media, program(false, None), config).unwrap().0;
    let pin = before
        .fork(branch, history(), ForkNote::Bookmark("mark".into()))
        .unwrap();
    before.close().unwrap();
    drop(before);
    let home = fleet.open(RolloutPosture::Ratchet, None);
    let watch = home.watch_reconciliation().unwrap();
    assert_eq!(pending(&home), vec![branch]);
    home.reconcile_branch(branch).unwrap();
    assert!(home.reconciliation_status().unwrap().all_reconciled);
    let (delivered, _) = watch.poll().unwrap();
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0].branches, vec![MAIN, branch]);
    assert_eq!(home.reconcile_branch(pin), Err(Error::BranchPinned(pin)));
    let line = home.fork(pin, history(), ForkNote::None).unwrap();
    assert_eq!(pending(&home), vec![line]);
    home.reconcile_branch(line).unwrap();
    assert!(home.reconciliation_status().unwrap().all_reconciled);
}
