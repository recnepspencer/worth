//! Outbound effects: enqueued in their commit, claimed durably before
//! dispatch, settled only by the live claim, reconciled when uncertain,
//! cancelled by undo unless sent, never taken back by a revert once sent,
//! and inert in an environment fork.

use std::sync::{Arc, Mutex};

use worth_home::{CommitOutcome, Dispatch, EffectDriver, HomeConfig, Probe, ReplayActor};
use worth_id::HomeId;
use worth_relational::{
    ConflictReason, DriverOutcome, EffectIntent, EffectPayload, EffectState, Error, IdempotencyKey,
    ReconcileOutcome, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::InlineBytes;

use super::fixture::{clock, home, label, labelled, open, schema, LABEL};

pub(super) fn intent(operation: u64) -> EffectIntent {
    EffectIntent {
        destination: 3,
        operation,
        payload: EffectPayload::Inline(InlineBytes::from_array(&[1, 2, 3])),
        max_sends: None,
    }
}

/// Answers each dispatch with `outcome` and records the keys it was sent.
pub(super) struct Provider {
    outcome: DriverOutcome,
    pub(super) sent: Mutex<Vec<IdempotencyKey>>,
}

impl EffectDriver for Provider {
    fn dispatch(&self, send: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        self.sent.lock().unwrap().push(*send.key());
        self.outcome
    }

    fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
        ReconcileOutcome::Confirmed
    }
}

pub(super) fn provider(outcome: DriverOutcome) -> Provider {
    Provider {
        outcome,
        sent: Mutex::new(Vec::new()),
    }
}

pub(super) fn enqueue(home: &worth_home::Home, operation: u64) -> u64 {
    let receipt = home
        .act(MAIN, |tx| {
            label(tx, &format!("op{operation}"), 1);
            tx.enqueue_effect(intent(operation));
            Ok(())
        })
        .unwrap()
        .1;
    receipt.effects()[0]
}

#[test]
fn an_enqueued_effect_is_pending_until_driven_to_completion() {
    let home = home();
    let effect = enqueue(&home, 1);
    assert_eq!(home.effect(effect).unwrap().state(), EffectState::Pending);
    let driver = provider(DriverOutcome::Completed);
    assert_eq!(home.drive_effects(&driver, 10).unwrap().dispatched, 1);
    assert_eq!(home.effect(effect).unwrap().state(), EffectState::Completed);
    assert_eq!(
        driver.sent.lock().unwrap()[0],
        intent(1).key(home.home_id())
    );
}

#[test]
fn the_idempotency_key_depends_only_on_home_destination_operation_and_payload() {
    let (home, other) = (HomeId::from_bytes([1; 16]), HomeId::from_bytes([2; 16]));
    assert_eq!(intent(4).key(home), intent(4).key(home));
    assert_ne!(intent(4).key(home), intent(5).key(home));
    assert_ne!(intent(4).key(home), intent(4).key(other));
}

#[test]
fn an_uncertain_effect_is_reconciled_by_its_key() {
    let clock = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    let effect = enqueue(&home, 1);
    let report = home
        .drive_effects(&provider(DriverOutcome::Uncertain), 10)
        .unwrap();
    assert_eq!(report.uncertain, 1);
    assert_eq!(home.effect(effect).unwrap().state(), EffectState::Uncertain);
    clock.advance(std::time::Duration::from_secs(1)).unwrap();
    home.drive_effects(&provider(DriverOutcome::Completed), 10)
        .unwrap();
    assert_eq!(home.effect(effect).unwrap().state(), EffectState::Completed);
}

#[test]
fn undo_cancels_pending_effects_and_refuses_once_one_was_sent() {
    let home = home();
    let pending = enqueue(&home, 1);
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    assert_eq!(
        home.effect(pending).unwrap().state(),
        EffectState::Cancelled
    );
    home.expected_head(MAIN)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    let sent = enqueue(&home, 2);
    home.drive_effects(&provider(DriverOutcome::Accepted), 10)
        .unwrap();
    assert!(home.effect(sent).unwrap().state().was_sent());
    assert!(matches!(
        home.undo(&home.expected_head(MAIN).unwrap(), None),
        Err(Error::EffectAlreadySent { .. })
    ));
}

#[test]
fn a_redo_reinstates_the_same_effect_so_a_second_undo_cancels_it_again() {
    let home = home();
    let effect = enqueue(&home, 1);
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    home.expected_head(MAIN)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    assert_eq!(home.effect(effect).unwrap().state(), EffectState::Pending);
    assert_eq!(home.effects().unwrap().len(), 1);
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    assert_eq!(home.effect(effect).unwrap().state(), EffectState::Cancelled);
    let driver = provider(DriverOutcome::Completed);
    assert_eq!(home.drive_effects(&driver, 10).unwrap().dispatched, 0);
    assert!(driver.sent.lock().unwrap().is_empty());
}

#[test]
fn an_environment_fork_never_dispatches_inherited_effects() {
    let home = home();
    let effect = enqueue(&home, 1);
    let disk = RamDisk::new();
    let fork_config = HomeConfig::new(HomeId::from_bytes([8; 16]), clock());
    let (fork, _) = home
        .environment_fork(Arc::new(RamMedia::new(&disk)), fork_config)
        .unwrap();
    assert!(!fork.effect(effect).unwrap().is_dispatchable());
    let driver = provider(DriverOutcome::Completed);
    assert_eq!(fork.drive_effects(&driver, 10).unwrap().dispatched, 0);
    assert!(home.effect(effect).unwrap().is_dispatchable());
}

/// Prepares an action that reads `node` and, finding it, enqueues an effect
/// without writing a branch row; runs `meanwhile`, then commits it.
fn effect_decided_from(
    home: &worth_home::Home,
    meanwhile: impl FnOnce(&worth_home::Home, worth_id::EntityId),
) -> CommitOutcome {
    let node = labelled(home, "subject", 1);
    let mut tx = home.begin(MAIN, None).unwrap();
    assert!(tx.get(node, LABEL).unwrap().is_some());
    tx.enqueue_effect(intent(1));
    meanwhile(home, node);
    home.commit(tx)
}

#[test]
fn an_effect_decided_from_a_row_deleted_meanwhile_is_refused() {
    let home = home();
    let outcome = effect_decided_from(&home, |home, node| {
        home.act(MAIN, |tx| tx.delete(node).map(drop)).unwrap();
    });
    assert!(
        matches!(
            outcome,
            CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
        ),
        "{outcome:?}"
    );
    assert!(home.effects().unwrap().is_empty());
}

#[test]
fn an_effect_decided_from_a_row_undone_meanwhile_is_refused() {
    let home = home();
    let outcome = effect_decided_from(&home, |home, _| {
        home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    });
    assert!(
        matches!(
            outcome,
            CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::Rewound))
        ),
        "{outcome:?}"
    );
    assert!(home.effects().unwrap().is_empty());
}

/// Commits a node with effect `operation` on `MAIN`, answering the commit
/// and the effect.
fn effect_commit(home: &worth_home::Home, operation: u64) -> (worth_id::CommitId, u64) {
    let receipt = home
        .act(MAIN, |tx| {
            label(tx, &format!("op{operation}"), 1);
            tx.enqueue_effect(intent(operation));
            Ok(())
        })
        .unwrap()
        .1;
    (receipt.commit().unwrap(), receipt.effects()[0])
}

#[test]
fn reverting_a_commit_whose_effect_was_sent_is_refused_and_lands_nothing() {
    let home = home();
    let (commit, effect) = effect_commit(&home, 1);
    home.drive_effects(&provider(DriverOutcome::Accepted), 10)
        .unwrap();
    let head = home.branch(MAIN).unwrap().head();
    let refused = home
        .revert_commit(MAIN, commit, ReplayActor::System, None)
        .unwrap_err();
    assert!(
        matches!(refused, Error::ExternalEffectCannotRewind { commit: c, effect: e } if c == commit && e == effect),
        "{refused:?}"
    );
    assert_eq!(refused.spec().code, "REL_EFFECT_CANNOT_REWIND");
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

#[test]
fn an_effect_sent_while_its_commit_is_being_reverted_refuses_the_revert() {
    let home = home();
    let (commit, effect) = effect_commit(&home, 1);
    let head = home.branch(MAIN).unwrap().head();
    // The note runs after the revert read the effect as pending: the
    // dispatch it races lands first.
    let mut race = |_: &mut worth_relational::Tx| {
        home.drive_effects(&provider(DriverOutcome::Accepted), 10)
            .map(drop)
    };
    let refused = home
        .revert_commit(MAIN, commit, ReplayActor::System, Some(&mut race))
        .unwrap_err();
    assert!(
        matches!(refused, Error::ExternalEffectCannotRewind { commit: c, effect: e } if c == commit && e == effect),
        "{refused:?}"
    );
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    assert_eq!(home.effect(effect).unwrap().state(), EffectState::Accepted);
}

#[test]
fn reverting_a_commit_whose_effect_was_never_sent_lands() {
    let home = home();
    let (commit, effect) = effect_commit(&home, 1);
    home.revert_commit(MAIN, commit, ReplayActor::System, None)
        .unwrap();
    assert_ne!(home.branch(MAIN).unwrap().head(), commit);
    assert_eq!(home.effect(effect).unwrap().state(), EffectState::Pending);
}

#[test]
fn cherry_picking_a_commit_whose_effect_was_sent_is_admitted() {
    let home = home();
    let fork = home
        .fork(
            MAIN,
            worth_relational::DurabilityPolicy::MemoryOnly,
            worth_home::ForkNote::None,
        )
        .unwrap();
    let (commit, _) = effect_commit(&home, 1);
    home.drive_effects(&provider(DriverOutcome::Accepted), 10)
        .unwrap();
    home.cherry_pick(fork, commit, ReplayActor::System, None)
        .unwrap();
}

#[test]
fn dispatch_completion_expires_at_the_wal_decision() {
    check_reply_deadline(false);
}

#[test]
fn reconciliation_confirmation_expires_at_the_wal_decision() {
    check_reply_deadline(true);
}

fn check_reply_deadline(probe: bool) {
    use std::sync::atomic::{AtomicI64, Ordering};
    use worth_value::{Clock, MonotonicInstant, Timestamp};
    struct ReplyClock {
        at: AtomicI64,
        tick: i64,
    }
    impl Clock for ReplyClock {
        fn monotonic(&self) -> MonotonicInstant {
            MonotonicInstant::from_nanos(0)
        }
        fn wall(&self) -> Result<Timestamp, worth_value::Error> {
            let at = self.at.load(Ordering::SeqCst);
            if at % 30_000_000 == 29_999_999 {
                self.at.fetch_add(self.tick, Ordering::SeqCst);
            }
            Ok(Timestamp::from_unix_micros(at))
        }
    }
    impl EffectDriver for ReplyClock {
        fn dispatch(&self, _: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
            self.at.fetch_add(29_999_999, Ordering::SeqCst);
            DriverOutcome::Completed
        }
        fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
            self.at.fetch_add(29_999_999, Ordering::SeqCst);
            ReconcileOutcome::Confirmed
        }
    }

    // The negative tick rolls the wall one microsecond below the durable
    // reservation between preparing the reply and sealing its disposition.
    for tick in [-30_000_000, 0, 1, 2] {
        let time = Arc::new(ReplyClock {
            at: AtomicI64::new(30_000_000),
            tick,
        });
        let disk = RamDisk::new();
        let reopen = || {
            let cfg = HomeConfig::new(HomeId::from_bytes([17; 16]), time.clone());
            worth_home::Home::open(RamMedia::new(&disk), schema(), cfg)
                .unwrap()
                .0
        };
        let home = reopen();
        let id = enqueue(&home, 11);
        if probe {
            home.drive_effects(&provider(DriverOutcome::Uncertain), 1)
                .unwrap();
            time.at.store(60_000_000, Ordering::SeqCst);
        }
        let reserved_at = time.at.load(Ordering::SeqCst);
        let result = home.drive_effects(&*time, 1);
        if tick < 0 {
            assert!(matches!(result, Err(Error::TimeUnavailable)), "{result:?}");
            let state = home.effect(id).unwrap().state();
            if probe {
                assert_eq!(state, EffectState::Uncertain);
            } else {
                assert!(matches!(state, EffectState::InFlight { .. }));
            }
            continue;
        }
        let counts = result.unwrap();
        assert_eq!(counts.dispatched, usize::from(!probe));
        assert_eq!(counts.reconciled, usize::from(probe));
        let state = if tick == 0 {
            EffectState::Completed
        } else {
            EffectState::Uncertain
        };
        assert_eq!(
            home.effect(id).unwrap().state(),
            state,
            "probe={probe} tick={tick}"
        );
        // With the wall rolled back, only a covered WAL entry can advance
        // time. An expired probe leaves the reservation as the last write.
        drop(home);
        disk.crash();
        time.at.store(0, Ordering::SeqCst);
        let recovered = reopen();
        let covered = if probe && tick != 0 {
            reserved_at
        } else {
            reserved_at + 29_999_999 + tick
        };
        assert_eq!(recovered.clock().unwrap().unix_micros(), covered);
        assert_eq!(recovered.effect(id).unwrap().state(), state);
    }
}

mod review;
