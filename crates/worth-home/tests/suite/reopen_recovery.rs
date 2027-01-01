//! A reopened home is the home that was durably written: the WAL replays
//! through the live apply, checkpoints load without producers, memory-only
//! gestures do not outlive a crash, and every open is a new incarnation.
//! A commit whose record would not decode within the stored budget is
//! refused before it is logged, so no logged record can refuse a reopen.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_authz::FieldPolicy;
use worth_home::{ForkNote, ReplayActor};
use worth_id::SchemaAspectId;
use worth_relational::{AspectDecl, DurabilityPolicy, Error, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::{DecodeBudget, Value};

use super::fixture::{
    clock, label, labelled, listed, open, schema, schema_with, LENGTH, NODE, SCOPE,
};

#[test]
fn durable_commits_survive_a_crash_and_reopen_bit_identically() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    let node = labelled(&home, "kept", 4);
    let head = home.branch(MAIN).unwrap().head();
    disk.crash();
    drop(home);
    let reopened = open(&disk, schema(), &clock);
    assert_eq!(reopened.branch(MAIN).unwrap().head(), head);
    assert_eq!(
        reopened
            .begin(MAIN, None)
            .unwrap()
            .get(node, LENGTH)
            .unwrap(),
        Some(vec![Value::Int(4)])
    );
}

#[test]
fn a_checkpointed_home_reopens_from_its_image_and_later_records() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    let early = labelled(&home, "early", 1);
    home.checkpoint().unwrap();
    let late = labelled(&home, "late", 2);
    let head = home.branch(MAIN).unwrap().head();
    drop(home);
    let (reopened, report) = worth_home::Home::open(
        worth_store::RamMedia::new(&disk),
        schema(),
        super::fixture::config(&clock),
    )
    .unwrap();
    assert!(report.from_checkpoint);
    assert_eq!(reopened.branch(MAIN).unwrap().head(), head);
    let mut tx = reopened.begin(MAIN, None).unwrap();
    assert!(tx.exists(early).unwrap() && tx.exists(late).unwrap());
}

#[test]
fn a_healthy_reopen_calls_no_producer() {
    let (disk, clock) = (RamDisk::new(), clock());
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let home = open(
        &disk,
        schema_with(move |_, _| {
            counted.fetch_add(1, Ordering::SeqCst);
        }),
        &clock,
    );
    labelled(&home, "derived", 1);
    home.checkpoint().unwrap();
    labelled(&home, "after", 1);
    let before = calls.load(Ordering::SeqCst);
    drop(home);
    let counted = calls.clone();
    let reopened = open(
        &disk,
        schema_with(move |_, _| {
            counted.fetch_add(1, Ordering::SeqCst);
        }),
        &clock,
    );
    assert_eq!(calls.load(Ordering::SeqCst), before);
    assert_eq!(reopened.branches().unwrap().len(), 1);
}

#[test]
fn memory_only_gesture_work_does_not_outlive_a_crash() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    labelled(&home, "durable", 1);
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    home.act(gesture, |tx| Ok(label(tx, "dragging", 1)))
        .unwrap();
    disk.crash();
    drop(home);
    let reopened = open(&disk, schema(), &clock);
    assert!(reopened.branch(gesture).is_err());
    assert_eq!(reopened.branch(MAIN).unwrap().gesture(), None);
}

#[test]
fn replay_lands_an_adoption_after_checkpoint_and_keeps_ordinary_speculative_forks() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    let fork = home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    let abandoned = home.begin_gesture(fork, None).unwrap();
    let adopted = home.begin_gesture(MAIN, None).unwrap();
    let (node, _) = home.act(adopted, |tx| Ok(label(tx, "kept", 2))).unwrap();
    home.checkpoint().unwrap();
    home.adopt_gesture(adopted, ReplayActor::System, None)
        .unwrap();
    let head = home.branch(MAIN).unwrap().head();
    drop(home);
    disk.crash();

    let reopened = open(&disk, schema(), &clock);
    assert_eq!(reopened.branch(MAIN).unwrap().head(), head);
    assert!(reopened.begin(MAIN, None).unwrap().exists(node).unwrap());
    assert!(reopened.branch(adopted).is_err());
    assert!(reopened.branch(abandoned).is_err());
    assert_eq!(reopened.branch(fork).unwrap().gesture(), None);
}

#[test]
fn every_open_runs_as_a_newer_incarnation_and_epoch() {
    let (disk, clock) = (RamDisk::new(), clock());
    let config = super::fixture::config(&clock);
    let (first, one) =
        worth_home::Home::open(worth_store::RamMedia::new(&disk), schema(), config.clone())
            .unwrap();
    first
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    drop(first);
    let (_, two) =
        worth_home::Home::open(worth_store::RamMedia::new(&disk), schema(), config).unwrap();
    assert!(two.incarnation > one.incarnation);
    assert!(two.epoch > one.epoch);
}

#[test]
fn a_commit_past_the_stored_items_is_refused_before_it_is_logged() {
    const WIDE: SchemaAspectId = SchemaAspectId::new(30);
    const FIELDS: usize = 1024;
    let wide = || {
        Schema::builder()
            .table(NODE)
            .aspect(AspectDecl::fields(WIDE, NODE, &[FieldPolicy::Open; FIELDS]))
            .build()
            .unwrap()
    };
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, wide(), &clock);
    let head = home.branch(MAIN).unwrap().head();
    let rows = usize::try_from(DecodeBudget::STORED.items()).unwrap() / FIELDS;
    let refused = home.act(MAIN, |tx| {
        for _ in 0..rows {
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, WIDE, vec![Value::Bool(true); FIELDS])?;
        }
        Ok(())
    });
    assert!(
        matches!(
            refused,
            Err(Error::Value(worth_value::Error::OverBudget {
                what: "items",
                ..
            }))
        ),
        "{refused:?}"
    );
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    drop(home);
    let reopened = open(&disk, wide(), &clock);
    assert_eq!(reopened.branch(MAIN).unwrap().head(), head);
}

/// A strict incarnation may be durable even though the operation that
/// logged it never returned: the open, or, after a clean image deferred
/// it, the first operation that needed it.
/// Compare with the live observations before the crash, including the
/// adoption that must be replayed before retiring the abandoned gesture.
#[test]
fn losing_the_open_reply_repeatedly_preserves_history_authority_and_effects() {
    use super::effect_ledger::intent;
    use super::fixture::{admit, config, principal};
    use worth_authz::{Ability, GrantTarget};
    use worth_home::{KeyedOutcome, KeyedRun, Landed, ReplayActor};
    use worth_relational::EffectState;

    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    let who = principal(1);
    admit(&home, who, SCOPE, &[Ability::Read, Ability::Write]);
    let grants = listed(&home, GrantTarget::Scope(SCOPE));
    let run = KeyedRun::new(MAIN, who.into(), [7; 32], [8; 32], KeyedRun::NEVER_RETIRED);
    let KeyedOutcome::Executed(_, Landed::Published(receipt)) = home
        .run_with_key::<_, Error>(run.clone(), None, |tx, made| {
            made.extend([7, 11]);
            tx.enqueue_effect(intent(99));
            Ok(label(tx, "parent", 1))
        })
        .unwrap()
    else {
        panic!("first execution required")
    };
    let effects = home.effects().unwrap();
    assert_eq!(effects.len(), 1);
    assert_eq!(effects[0].state(), EffectState::Pending);
    let parent = home.branch(MAIN).unwrap().head();
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    let (node, _) = home.act(gesture, |tx| Ok(label(tx, "adopted", 2))).unwrap();
    let cut = home.checkpoint().unwrap();
    home.adopt_gesture(gesture, ReplayActor::System, None)
        .unwrap();
    let head = home.branch(MAIN).unwrap().head();
    let abandoned = home.begin_gesture(MAIN, None).unwrap();
    let (discard, _) = home
        .act(abandoned, |tx| Ok(label(tx, "discard", 3)))
        .unwrap();
    // Flush even the abandoned gesture so replay, not loss of a volatile
    // frame, has to clear it.
    home.act(MAIN, |tx| tx.put_record(principal(5), vec![Value::Int(5)]))
        .unwrap();
    let end = home.last_lsn().get();
    drop(home);
    disk.crash();
    let home = interrupt_incarnations(&disk, config(&clock), (end - cut) as usize);
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    assert!(home.branch(abandoned).is_err());
    assert_eq!(home.branch(MAIN).unwrap().gesture(), None);
    let mut tx = home.begin(MAIN, Some(who.into())).unwrap();
    assert!(tx.exists(node).unwrap());
    assert!(!tx.exists(discard).unwrap());
    drop(tx);
    assert_eq!(listed(&home, GrantTarget::Scope(SCOPE)), grants);
    let replay = home
        .run_with_key::<(), Error>(run, None, |_, _| panic!("ran twice"))
        .unwrap();
    let KeyedOutcome::Replayed {
        stamp,
        effects: selected,
        issued,
        made,
    } = replay
    else {
        panic!("expected replay")
    };
    assert_eq!(made.as_bytes(), &[7, 11]);
    assert_eq!(stamp.epoch().get(), 1);
    assert_eq!(stamp.seq().get(), receipt.lsn());
    assert_eq!(issued, KeyedRun::NEVER_RETIRED);
    assert_eq!(
        worth_relational::EffectRecord::replayed(selected).unwrap(),
        effects
    );
    assert_eq!(home.effects().unwrap(), effects);
    let next = home.begin_gesture(MAIN, None).unwrap();
    home.act(next, |tx| Ok(label(tx, "next", 4))).unwrap();
    home.adopt_gesture(next, ReplayActor::System, None).unwrap();
    // The adoption from before the crash still rewinds to its parent.
    home.undo(&home.branch_head(MAIN).unwrap(), None).unwrap();
    assert_eq!(
        home.undo(&home.branch_head(MAIN).unwrap(), None)
            .unwrap()
            .commit(),
        Some(parent)
    );
    home.close().unwrap();
}

fn interrupt_incarnations(
    disk: &RamDisk,
    config: worth_home::HomeConfig,
    suffix: usize,
) -> worth_home::Home {
    use worth_home::Home;
    use worth_store::{FaultEffect, FaultPlan, MediaOp, RamMedia};

    const CYCLES: usize = 128;
    let wal = || disk.contents("wal/0000000000000002.wal").unwrap().len();
    let baseline = wal();
    let mut frame = 0;
    for cycle in 1..=CYCLES {
        // Before and after durable_tail coverage of the fully synced record.
        let plan = if cycle % 2 == 0 {
            FaultPlan::crash_at(MediaOp::Sync, 3, FaultEffect::CrashAfter)
        } else {
            FaultPlan::crash_at(MediaOp::Write, 1, FaultEffect::CrashBefore)
        };
        let opened = Home::open(RamMedia::with_faults(disk, plan), schema(), config.clone());
        // Only a reply lost after its coverage leaves a clean image.
        if cycle % 2 == 1 && cycle > 1 {
            let (home, report) = opened.unwrap();
            assert!(!report.writer_active);
            assert!(home.checkpoint().is_err());
        } else {
            assert!(opened.is_err());
        }
        assert_eq!(disk.crashes(), cycle as u64 + 1);
        if cycle == 1 {
            frame = wal() - baseline;
            assert!(frame > 0);
        }
        assert_eq!(
            wal() - baseline,
            frame * cycle,
            "{frame} bytes per incarnation"
        );
    }
    // Fail publication of the checkpoint that bounds a run of lost
    // replies. A failed checkpoint must not add another incarnation.
    for _ in 0..2 {
        let plan = FaultPlan::crash_at(MediaOp::AtomicReplace, 2, FaultEffect::CrashBefore);
        let opened = Home::open(RamMedia::with_faults(disk, plan), schema(), config.clone());
        assert!(opened.is_err());
        assert_eq!(wal(), baseline + frame * CYCLES);
    }
    assert_eq!(disk.crashes(), CYCLES as u64 + 3);
    let (home, report) = Home::open(RamMedia::new(disk), schema(), config.clone()).unwrap();
    assert_eq!(report.incarnation, CYCLES as u64 + 2);
    assert_eq!(report.epoch, CYCLES as u32 + 4);
    assert_eq!(report.replayed, suffix + CYCLES);
    assert!(disk.contents("wal/0000000000000002.wal").is_none());
    drop(home);
    disk.crash();
    let (home, fresh) = Home::open(RamMedia::new(disk), schema(), config.clone()).unwrap();
    assert_eq!(
        (fresh.replayed, fresh.incarnation),
        (1, report.incarnation + 1)
    );
    home
}
