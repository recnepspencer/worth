//! A reopened home is the home that was durably written: the WAL replays
//! through the live apply, checkpoints load without producers, memory-only
//! gestures do not outlive a crash, and every open is a new incarnation.
//! A commit whose record would not decode within the stored budget is
//! refused before it is logged, so no logged record can refuse a reopen.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_authz::FieldPolicy;
use worth_id::SchemaAspectId;
use worth_relational::{no_note, AspectDecl, DurabilityPolicy, Error, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::{DecodeBudget, Value};

use super::fixture::{clock, label, labelled, open, schema, schema_with, LENGTH, NODE, SCOPE};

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
    let (reopened, report) = worth_relational::Home::open(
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
fn a_checkpoint_naming_main_a_rollback_proposal_is_corrupt() {
    use worth_authz::{Ability, BranchProtection, Grant, GrantTarget, Rights};
    use worth_relational::{ForkPlan, ForkProtection, MergeOptions, Reader};
    use worth_store::{RamMedia, Store, StoreConfig};
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    let actor = super::fixture::principal(42);
    super::fixture::admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    home.act(MAIN, |tx| {
        tx.grant(&Grant::allow(
            super::fixture::principal(7),
            actor,
            Rights::of(&[Ability::Read, Ability::Fork]),
            GrantTarget::Branch(MAIN),
        ))
    })
    .unwrap();
    let service = labelled(&home, "payments", 10);
    let durable = DurabilityPolicy::PowerLossDurable;
    let source = home.fork(MAIN, durable, no_note).unwrap();
    let released = vec![Value::text("payments"), Value::Int(11)];
    home.act(source, |tx| {
        tx.put(service, super::fixture::LABEL, released)
    })
    .unwrap();
    labelled(&home, "meanwhile", 1);
    let merged = home
        .merge_branch(MAIN, source, &MergeOptions::default(), None)
        .unwrap()
        .commit()
        .unwrap();
    let reader = Reader::new(actor);
    let plan = ForkPlan {
        by: Some(actor),
        protection: ForkProtection::UndoMerge(BranchProtection::open(), reader, merged),
        ..durable.into()
    };
    let proposal = home.fork(MAIN, plan, no_note).unwrap();
    home.prepare_revert(proposal, MAIN, merged, reader, |_| Ok::<_, Error>(()))
        .unwrap();
    labelled(&home, "later", 1);
    let head = |branch| home.branch(branch).unwrap().head().to_bytes();
    let (main, proposed) = (head(MAIN), head(proposal));
    home.checkpoint().unwrap();
    drop(home);

    // A reference is its ID, execution, incarnation, generation and head.
    // Give main's the execution the proposal's has.
    let config = StoreConfig::new(worth_id::HomeId::from_bytes([9; 16]));
    let (store, recovery) = Store::open(RamMedia::new(&disk), config).unwrap();
    let (pages, top) = (store.pages(), recovery.roots()[0]);
    let mut body = pages.read(top).unwrap().to_vec();
    let at = |id: [u8; 32]| body.windows(32).position(|at| at == id).unwrap();
    let live = at(main) - 17;
    let binding = body[at(merged.to_bytes()) - 1..at(proposed) - 16].to_vec();
    assert_eq!((body[live], binding[0]), (1, 2));
    body.splice(live..=live, binding);
    let forged = pages.write(&body, &pages.children(top).unwrap()).unwrap();
    store.checkpoint(&[forged], store.last_lsn()).unwrap();
    drop(store);
    let config = super::fixture::config(&clock);
    let opened = worth_relational::Home::open(RamMedia::new(&disk), schema(), config);
    assert!(
        matches!(opened, Err(Error::Corrupt("branch catalog"))),
        "{:?}",
        opened.err()
    );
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
    let gesture = home.begin_gesture(MAIN).unwrap();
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
        .fork(MAIN, DurabilityPolicy::MemoryOnly, no_note)
        .unwrap();
    let abandoned = home.begin_gesture(fork).unwrap();
    let adopted = home.begin_gesture(MAIN).unwrap();
    let (node, _) = home.act(adopted, |tx| Ok(label(tx, "kept", 2))).unwrap();
    home.checkpoint().unwrap();
    home.adopt_gesture(adopted, None, None).unwrap();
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
        worth_relational::Home::open(worth_store::RamMedia::new(&disk), schema(), config.clone())
            .unwrap();
    first
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    drop(first);
    let (_, two) =
        worth_relational::Home::open(worth_store::RamMedia::new(&disk), schema(), config).unwrap();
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

/// A strict incarnation may be durable even though open never returned.
/// Compare with the live observations before the crash, including the
/// adoption that must be replayed before retiring the abandoned gesture.
#[test]
fn losing_the_open_reply_repeatedly_preserves_history_authority_and_effects() {
    use super::effect_ledger::intent;
    use super::fixture::{admit, config, principal};
    use worth_authz::{Ability, GrantTarget};
    use worth_relational::{no_record, EffectState, KeyedOutcome, KeyedRun};

    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    let who = principal(1);
    admit(&home, who, SCOPE, &[Ability::Read, Ability::Write]);
    let grants = home.grants_on(GrantTarget::Scope(SCOPE)).unwrap();
    let run = KeyedRun::new(MAIN, who, [7; 32], [8; 32], KeyedRun::NEVER_RETIRED);
    let KeyedOutcome::Executed(_, receipt) = home
        .run_with_key::<_, Error>(run.clone(), |tx| {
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
    let gesture = home.begin_gesture(MAIN).unwrap();
    let (node, _) = home.act(gesture, |tx| Ok(label(tx, "adopted", 2))).unwrap();
    let cut = home.checkpoint().unwrap();
    home.adopt_gesture(gesture, None, None).unwrap();
    let head = home.branch(MAIN).unwrap().head();
    assert_eq!(home.undo_target(MAIN).unwrap(), parent);
    let abandoned = home.begin_gesture(MAIN).unwrap();
    let (discard, _) = home
        .act(abandoned, |tx| Ok(label(tx, "discard", 3)))
        .unwrap();
    // Flush even the abandoned gesture so replay, not loss of a volatile
    // frame, has to clear it.
    home.act(MAIN, |tx| tx.put_record(principal(5), vec![Value::Int(5)]))
        .unwrap();
    let end = home.store().last_lsn().get();
    drop(home);
    disk.crash();
    let home = interrupt_incarnations(&disk, config(&clock), (end - cut) as usize);
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    assert_eq!(home.undo_target(MAIN).unwrap(), parent);
    assert!(home.branch(abandoned).is_err());
    assert_eq!(home.branch(MAIN).unwrap().gesture(), None);
    let mut tx = home.begin(MAIN, Some(who)).unwrap();
    assert!(tx.exists(node).unwrap());
    assert!(!tx.exists(discard).unwrap());
    drop(tx);
    assert_eq!(home.grants_on(GrantTarget::Scope(SCOPE)).unwrap(), grants);
    let replay = home
        .run_with_key::<(), Error>(run, |_| panic!("ran twice"))
        .unwrap();
    assert!(
        matches!(replay, KeyedOutcome::Replayed { stamp, effects, issued }
        if stamp.epoch().get() == 1 && stamp.seq().get() == receipt.lsn()
        && effects == receipt.effects() && issued == KeyedRun::NEVER_RETIRED)
    );
    assert_eq!(home.effects().unwrap(), effects);
    let next = home.begin_gesture(MAIN).unwrap();
    home.act(next, |tx| Ok(label(tx, "next", 4))).unwrap();
    home.adopt_gesture(next, None, None).unwrap();
    home.close(no_record).unwrap();
}

fn interrupt_incarnations(
    disk: &RamDisk,
    config: worth_relational::HomeConfig,
    suffix: usize,
) -> worth_relational::Home {
    use worth_relational::Home;
    use worth_store::{FaultEffect, FaultPlan, MediaOp, RamMedia};

    const CYCLES: usize = 128;
    let wal = || disk.contents("wal/0000000000000002.wal").unwrap().len();
    let baseline = wal();
    let mut frame = 0;
    for cycle in 1..=CYCLES {
        // Before and after manifest coverage of the fully synced record.
        let edge = if cycle % 2 == 0 {
            FaultEffect::CrashAfter
        } else {
            FaultEffect::CrashBefore
        };
        let plan = FaultPlan::crash_at(MediaOp::AtomicReplace, 2, edge);
        let opened = Home::open(RamMedia::with_faults(disk, plan), schema(), config.clone());
        assert!(opened.is_err());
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
        let plan = FaultPlan::crash_at(MediaOp::AtomicReplace, 3, FaultEffect::CrashBefore);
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
