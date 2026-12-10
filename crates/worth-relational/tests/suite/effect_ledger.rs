//! Outbound effects: enqueued in their commit, claimed durably before
//! dispatch, settled only by the live claim, reconciled when uncertain,
//! cancelled by undo unless sent, never taken back by a revert once sent,
//! and inert in an environment fork.

use std::sync::{Arc, Mutex};

use worth_id::HomeId;
use worth_relational::{
    CommitOutcome, ConflictReason, DriverOutcome, EffectDriver, EffectIntent, EffectPayload,
    EffectState, Error, HomeConfig, IdempotencyKey, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::InlineBytes;

use super::fixture::{clock, home, label, labelled, open, schema, LABEL};

pub(super) fn intent(operation: u64) -> EffectIntent {
    EffectIntent {
        destination: 3,
        operation,
        payload: EffectPayload::Inline(InlineBytes::from_array(&[1, 2, 3])),
    }
}

/// Answers each dispatch with `outcome` and records the keys it was sent.
pub(super) struct Provider {
    outcome: DriverOutcome,
    pub(super) sent: Mutex<Vec<IdempotencyKey>>,
}

impl EffectDriver for Provider {
    fn dispatch(&self, key: &IdempotencyKey, _: &EffectIntent) -> DriverOutcome {
        self.sent.lock().unwrap().push(*key);
        self.outcome
    }

    fn reconcile(&self, _: &IdempotencyKey) -> DriverOutcome {
        DriverOutcome::Completed
    }
}

pub(super) fn provider(outcome: DriverOutcome) -> Provider {
    Provider {
        outcome,
        sent: Mutex::new(Vec::new()),
    }
}

fn enqueue(home: &worth_relational::Home, operation: u64) -> u64 {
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
        intent(1).key(home.store().home())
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
fn a_claim_from_a_previous_incarnation_cannot_settle() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    let effect = enqueue(&home, 1);
    let claim = home.claim_effect(effect).unwrap();
    drop(home);
    let reopened = open(&disk, schema(), &clock);
    assert!(matches!(
        reopened.settle_effect(claim, DriverOutcome::Completed),
        Err(Error::StaleClaim { .. })
    ));
    assert!(matches!(
        reopened.effect(effect).unwrap().state(),
        EffectState::InFlight { .. }
    ));
    let fresh = reopened.claim_effect(effect).unwrap();
    reopened
        .settle_effect(fresh, DriverOutcome::Completed)
        .unwrap();
}

#[test]
fn a_claim_is_durable_before_it_is_returned() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    let effect = enqueue(&home, 1);
    home.claim_effect(effect).unwrap();
    disk.crash();
    drop(home);
    let reopened = open(&disk, schema(), &clock);
    assert!(matches!(
        reopened.effect(effect).unwrap().state(),
        EffectState::InFlight { .. }
    ));
}

#[test]
fn an_uncertain_effect_is_reconciled_by_its_key() {
    let home = home();
    let effect = enqueue(&home, 1);
    let report = home
        .drive_effects(&provider(DriverOutcome::Uncertain), 10)
        .unwrap();
    assert_eq!(report.uncertain, 1);
    assert_eq!(home.effect(effect).unwrap().state(), EffectState::Uncertain);
    home.drive_effects(&provider(DriverOutcome::Completed), 10)
        .unwrap();
    assert_eq!(home.effect(effect).unwrap().state(), EffectState::Completed);
}

#[test]
fn undo_cancels_pending_effects_and_refuses_once_one_was_sent() {
    let home = home();
    let pending = enqueue(&home, 1);
    home.undo(MAIN, None).unwrap();
    assert_eq!(
        home.effect(pending).unwrap().state(),
        EffectState::Cancelled
    );
    home.redo(MAIN, None).unwrap();
    let sent = enqueue(&home, 2);
    home.drive_effects(&provider(DriverOutcome::Accepted), 10)
        .unwrap();
    assert!(home.effect(sent).unwrap().state().was_sent());
    assert!(matches!(
        home.undo(MAIN, None),
        Err(Error::EffectAlreadySent { .. })
    ));
}

#[test]
fn a_redo_reinstates_the_same_effect_so_a_second_undo_cancels_it_again() {
    let home = home();
    let effect = enqueue(&home, 1);
    home.undo(MAIN, None).unwrap();
    home.redo(MAIN, None).unwrap();
    assert_eq!(home.effect(effect).unwrap().state(), EffectState::Pending);
    assert_eq!(home.effects().unwrap().len(), 1);
    home.undo(MAIN, None).unwrap();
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
    let fork_config = HomeConfig::new(HomeId::from_bytes([8; 16]), clock()).effect_lease_micros(1);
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
    home: &worth_relational::Home,
    meanwhile: impl FnOnce(&worth_relational::Home, worth_id::EntityId),
) -> CommitOutcome {
    let node = labelled(home, "subject", 1);
    let mut tx = home.begin(MAIN, None).unwrap();
    assert!(tx.get(node, LABEL).unwrap().is_some());
    tx.enqueue_effect(intent(1));
    meanwhile(home, node);
    home.commit(tx, None)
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
        home.undo(MAIN, None).unwrap();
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
fn effect_commit(home: &worth_relational::Home, operation: u64) -> (worth_id::CommitId, u64) {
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
    let refused = home.revert_commit(MAIN, commit, None, None).unwrap_err();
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
        .revert_commit(MAIN, commit, None, Some(&mut race))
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
    home.revert_commit(MAIN, commit, None, None).unwrap();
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
            worth_relational::no_note,
        )
        .unwrap();
    let (commit, _) = effect_commit(&home, 1);
    home.drive_effects(&provider(DriverOutcome::Accepted), 10)
        .unwrap();
    home.cherry_pick(fork, commit, None, None).unwrap();
}
