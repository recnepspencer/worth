//! A home's lifecycle and program evolution: a close that fences new
//! holders and names every one it waits for by role, effect claims that
//! still drain while it closes, a program transition only its declared
//! capability may run — atomic, revalidated, and leaving the effects of a
//! retired action settleable — a work budget that stops settlement as an
//! execution stop, and an empty spatial probe that still re-evaluates.
//! Once closed, nothing of any kind publishes.

use std::sync::Arc;
use std::time::Duration;

use cad_graph_court::READER;
use worth_authz::{Grant, GrantTarget, Rights};
use worth_exec::ExecutionBudget;
use worth_id::{EntityId, TableId};
use worth_ptree::Aabb;
use worth_relational::{
    no_note, DriverOutcome, DurabilityPolicy, EffectDriver, EffectIntent, EffectPayload,
    EffectState, Error, HolderCensus, Inbound, ReconcileOutcome, ScheduleSpec, Sharing, Tx,
    WalkDirection, MAIN,
};
use worth_signal::{MissedTicks, Temporal, TickSpan};
use worth_value::{InlineBytes, Value};

use super::part_graph::{
    blank, part, root_of, Parts, BOX, LINK, PART, PARTS_IN, SEEN, SHAPE, TRANSITION,
};

const OPERATOR: EntityId = EntityId::new(TableId::new(93), 1, 0);
const STAMP: u64 = 7;

struct Unsure;

impl EffectDriver for Unsure {
    fn dispatch(&self, _: &worth_relational::Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        DriverOutcome::Uncertain
    }

    fn reconcile(&self, _: &worth_relational::Probe<'_>) -> worth_relational::ReconcileOutcome {
        worth_relational::ReconcileOutcome::StillUncertain
    }
}

/// A provider that must never be asked anything.
struct Untouched;

impl EffectDriver for Untouched {
    fn dispatch(&self, _: &worth_relational::Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        panic!("a closing home sent an effect")
    }

    fn reconcile(&self, _: &worth_relational::Probe<'_>) -> worth_relational::ReconcileOutcome {
        panic!("a closing home asked a provider to reconcile")
    }
}

fn intent() -> EffectIntent {
    EffectIntent {
        destination: 3,
        operation: 1,
        payload: EffectPayload::Inline(InlineBytes::from_array(&[1])),
    }
}

/// Lets `OPERATOR` run program transitions on `MAIN`.
fn operator(parts: &Parts) {
    parts.act(|tx| {
        tx.set_principal(OPERATOR, true)?;
        tx.grant(&Grant::allow(
            EntityId::new(TableId::new(92), 1, 0),
            OPERATOR,
            Rights::of(&[TRANSITION]),
            GrantTarget::Branch(MAIN),
        ))
    });
}

/// Commits an enqueued effect; answers its id.
fn enqueue(parts: &Parts, operation: u64) -> u64 {
    let receipt = parts.home.act(MAIN, |tx| {
        part(tx, SEEN)?;
        tx.enqueue_effect(EffectIntent {
            operation,
            ..intent()
        });
        Ok(())
    });
    receipt.unwrap().1.effects()[0]
}

fn shape(tx: &mut Tx, part: EntityId, value: i64) -> Result<(), Error> {
    tx.put(part, SHAPE, vec![Value::Int(value)])
}

#[test]
fn a_closing_home_refuses_new_holders_and_names_every_one_it_waits_for() {
    let parts = Parts::new(blank());
    let tx = parts.home.begin(MAIN, None).unwrap();
    let view = parts.home.view(MAIN, READER, None).unwrap();
    let subscription = parts.home.subscribe(MAIN, READER).unwrap();
    let gesture = parts.home.begin_gesture(MAIN).unwrap();
    let blob = parts.home.stage_blob().unwrap();
    let waiting = HolderCensus {
        sessions: 1,
        pinned_snapshots: 1,
        workspace_gestures: 1,
        live_subscriptions: 1,
        blob_staging_leases: 1,
        in_flight_effects: 0,
    };
    match parts.home.close(worth_relational::no_record) {
        Err(Error::HoldersRemain(census)) => assert_eq!(census, waiting),
        other => panic!("the close must wait for its holders, got {other:?}"),
    }
    assert!(parts.home.is_closing());
    assert!(matches!(
        parts.home.begin(MAIN, None),
        Err(Error::HomeClosed)
    ));
    assert!(matches!(
        parts.home.view(MAIN, READER, None),
        Err(Error::HomeClosed)
    ));
    assert!(matches!(
        parts.home.subscribe(MAIN, READER),
        Err(Error::HomeClosed)
    ));
    assert!(matches!(
        parts.home.begin_gesture(MAIN),
        Err(Error::HomeClosed)
    ));
    assert!(matches!(parts.home.stage_blob(), Err(Error::HomeClosed)));
    assert!(matches!(
        parts.home.commit(tx).into_result(),
        Err(Error::HomeClosed)
    ));
    drop((view, subscription));
    parts.home.cancel_gesture(gesture).unwrap();
    blob.abort().unwrap();
    assert_eq!(parts.home.census().unwrap(), HolderCensus::default());
    parts.home.close(worth_relational::no_record).unwrap();
    parts.home.close(worth_relational::no_record).unwrap();
}

#[test]
fn a_closing_home_still_settles_the_effect_it_claimed_before_closing() {
    let parts = Parts::new(blank());
    let effect = parts.home.act(MAIN, |tx| {
        part(tx, SEEN)?;
        tx.enqueue_effect(intent());
        Ok(())
    });
    let effect = effect.unwrap().1.effects()[0];
    let pin = super::effect_reports::abandon(&parts.home);
    match parts.home.close(worth_relational::no_record) {
        Err(Error::HoldersRemain(census)) => assert_eq!(census.in_flight_effects, 1),
        other => panic!("a claimed effect holds the home open, got {other:?}"),
    }
    parts.home.report(pin, ReconcileOutcome::Confirmed).unwrap();
    assert_eq!(
        parts.home.effect(effect).unwrap().state(),
        EffectState::Completed
    );
    parts.home.close(worth_relational::no_record).unwrap();
}

#[test]
fn a_program_transition_needs_its_declared_capability_and_refused_leaves_no_trace() {
    let parts = Parts::new(blank());
    let target = parts.parts(1)[0];
    let head = parts.home.branch(MAIN).unwrap().head();
    let refused = parts
        .home
        .with_program_transition(OPERATOR, MAIN, |tx| shape(tx, target, 2));
    assert!(matches!(refused, Err(Error::Authz(_))));
    assert_eq!(parts.home.branch(MAIN).unwrap().head(), head);
    operator(&parts);
    let broken = parts.home.with_program_transition(OPERATOR, MAIN, |tx| {
        shape(tx, target, 3)?;
        tx.relate(LINK, target, EntityId::new(PART, 999, 0))
    });
    assert!(broken.is_err(), "a migration breaking a law refuses whole");
    let (_, receipt) = parts
        .home
        .with_program_transition(OPERATOR, MAIN, |tx| shape(tx, target, 4))
        .unwrap();
    assert!(receipt.changed());
    let view = parts.home.view(MAIN, READER, None).unwrap();
    assert_eq!(
        view.get(target, SHAPE).unwrap().unwrap().fields()[0].value(),
        Some(&Value::Int(4))
    );
}

#[test]
fn an_effect_enqueued_by_an_action_a_transition_retired_still_completes() {
    let parts = Parts::new(blank());
    let target = parts.parts(1)[0];
    parts
        .home
        .register_action(STAMP, move |tx, _| {
            tx.enqueue_effect(intent());
            shape(tx, target, 9)
        })
        .unwrap();
    let period = TickSpan::new(1_000_000).unwrap();
    let every = Temporal::Interval {
        period,
        missed: MissedTicks::CollapseToOne,
    };
    let schedule = ScheduleSpec::new(EntityId::new(TableId::new(91), 1, 0), every, STAMP);
    parts.act(|tx| tx.define_schedule(schedule));
    parts.home.fire_due(MAIN).unwrap();
    parts.clock.advance(Duration::from_secs(1)).unwrap();
    let fired = parts.home.fire_due(MAIN).unwrap();
    let effect = fired[0].receipt.effects()[0];
    parts.home.drive_effects(&Unsure, 4).unwrap();
    assert!(parts.home.retire_action(STAMP).unwrap());
    let pin = parts
        .home
        .effect_pin(effect, &intent().key(parts.home.store().home()))
        .unwrap();
    let report = parts.home.report(pin, ReconcileOutcome::Confirmed);
    assert!(matches!(report.unwrap(), Inbound::Recorded(_)));
    assert_eq!(
        parts.home.effect(effect).unwrap().state(),
        EffectState::Completed
    );
}

#[test]
fn an_exhausted_work_budget_refuses_the_commit_as_an_execution_stop() {
    let parts = Parts::new(Arc::new(|reads, label| {
        let root = root_of(reads, label)?;
        Ok(reads.walk(LINK, WalkDirection::Out, root)?.len() as i64)
    }));
    let root = parts.parts(1)[0];
    let mut tx = parts.home.begin(MAIN, None).unwrap();
    tx.set_budget(ExecutionBudget::new(Some(0), None));
    let label = (super::part_graph::LABELS_IN.create(&mut tx, 0, SEEN)).unwrap();
    tx.put(label, super::part_graph::ROOT, vec![Value::Entity(root)])
        .unwrap();
    let error = parts.home.commit(tx).into_result().unwrap_err();
    assert!(error.stop().is_some(), "a stop, not a refusal: {error:?}");
    assert!(!matches!(error, Error::Producer(_)));
}

#[test]
fn an_empty_spatial_probe_reevaluates_when_a_matching_box_arrives_in_its_cluster() {
    const PROBED: u64 = 5;
    let query = Aabb::new([0, 0, 0], [10, 10, 10]).unwrap();
    let parts = Parts::new(Arc::new(move |reads, label| {
        root_of(reads, label)?;
        Ok(reads.spatial(PROBED, BOX, &query)?.len() as i64)
    }));
    let root = parts.parts(1)[0];
    let label = parts.label_in(root, PROBED);
    assert_eq!(parts.shown(label), 0);
    let boxed = |cluster: u64, at: i64| {
        parts.act(|tx| {
            let part = PARTS_IN.create(tx, cluster, SEEN)?;
            let corners = [at, at, at, at + 2, at + 2, at + 2];
            tx.put(part, BOX, corners.into_iter().map(Value::Int).collect())
        })
    };
    let before = parts.calls();
    boxed(PROBED + 1, 1);
    assert_eq!(parts.calls(), before, "another cluster is not read");
    boxed(PROBED, 1);
    assert_eq!(parts.calls(), before + 1);
    assert_eq!(parts.shown(label), 1);
}

fn refused<T>(result: Result<T, Error>) {
    match result {
        Err(Error::HomeClosed) => {}
        Err(other) => panic!("refused for another reason: {other:?}"),
        Ok(_) => panic!("admitted after close"),
    }
}

#[test]
fn a_closed_home_publishes_nothing_of_any_kind() {
    let parts = Parts::new(blank());
    let target = parts.parts(1)[0];
    let effect = enqueue(&parts, 1);
    // Durable: a clean close discards a memory-only fork itself.
    let fork = parts
        .home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    parts.home.close(worth_relational::no_record).unwrap();
    let head = parts.home.branch(MAIN).unwrap().head();
    refused(parts.home.undo(MAIN, None));
    refused(parts.home.redo(MAIN, None));
    refused(parts.home.fork(MAIN, DurabilityPolicy::MemoryOnly, no_note));
    refused(parts.home.set_sharing(MAIN, Sharing::Private, None));
    refused(
        parts
            .home
            .delete_branch(fork, None, |_| Ok::<_, worth_relational::Error>(())),
    );
    refused(parts.home.tag_frontier_expected(target, None, head));
    refused(parts.home.drive_effects(&Untouched, 1));
    refused(parts.home.begin_gesture(MAIN));
    refused(parts.home.subscribe(MAIN, READER));
    refused(parts.home.stage_blob());
    refused(parts.home.begin(MAIN, None));
    assert_eq!(parts.home.branch(MAIN).unwrap().head(), head);
    assert_eq!(
        parts.home.effect(effect).unwrap().state(),
        EffectState::Pending
    );
    assert!(
        parts.home.branch(fork).is_ok(),
        "the fork outlives the refused delete"
    );
}

#[test]
fn a_closing_home_drains_a_provider_report_for_an_effect_in_flight_then_seals() {
    let parts = Parts::new(blank());
    let (effect, other) = (enqueue(&parts, 1), enqueue(&parts, 2));
    let pin = super::effect_reports::abandon(&parts.home);
    match parts.home.close(worth_relational::no_record) {
        Err(Error::HoldersRemain(census)) => assert_eq!(census.in_flight_effects, 1),
        other => panic!("an effect in flight holds the home open, got {other:?}"),
    }
    refused(parts.home.drive_effects(&Untouched, 1));
    assert_eq!(
        parts.home.effect(other).unwrap().state(),
        EffectState::Pending
    );
    let report = parts.home.report(pin, ReconcileOutcome::Confirmed);
    assert!(matches!(report.unwrap(), Inbound::Recorded(_)));
    assert_eq!(
        parts.home.effect(effect).unwrap().state(),
        EffectState::Completed
    );
    parts.home.close(worth_relational::no_record).unwrap();
    refused(parts.home.report(pin, ReconcileOutcome::Confirmed));
}

#[test]
fn a_closing_or_closed_home_asks_no_provider_anything() {
    let parts = Parts::new(blank());
    let (uncertain, held) = (enqueue(&parts, 1), enqueue(&parts, 2));
    parts.home.drive_effects(&Unsure, 1).unwrap();
    let pin = super::effect_reports::abandon(&parts.home);
    assert_eq!(pin.effect(), held);
    assert!(matches!(
        parts.home.close(worth_relational::no_record),
        Err(Error::HoldersRemain(_))
    ));
    refused(parts.home.drive_effects(&Untouched, 4));

    parts.home.report(pin, ReconcileOutcome::Confirmed).unwrap();
    parts.home.close(worth_relational::no_record).unwrap();
    refused(parts.home.drive_effects(&Untouched, 4));
    assert_eq!(
        parts.home.effect(uncertain).unwrap().state(),
        EffectState::Uncertain
    );
}

#[test]
fn a_program_transition_receipt_reports_the_outputs_it_settled() {
    let parts = Parts::new(Arc::new(|reads, label| {
        let root = root_of(reads, label)?;
        Ok(reads.walk(LINK, WalkDirection::Out, root)?.len() as i64)
    }));
    let nodes = parts.parts(2);
    let label = parts.label(nodes[0]);
    operator(&parts);
    let (_, receipt) = parts
        .home
        .with_program_transition(OPERATOR, MAIN, |tx| tx.relate(LINK, nodes[0], nodes[1]))
        .unwrap();
    assert_eq!(receipt.derived().evaluated, 1);
    assert!(!receipt.stages().is_empty());
    assert_eq!(parts.shown(label), 2);
}
