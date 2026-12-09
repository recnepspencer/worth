//! A home's lifecycle and program evolution: a close that fences new
//! holders and names every one it waits for by role, effect claims that
//! still drain while it closes, a program transition only its declared
//! capability may run — atomic, revalidated, and leaving the effects of a
//! retired action settleable — a work budget that stops settlement as an
//! execution stop, and an empty spatial probe that still re-evaluates.

use std::sync::Arc;
use std::time::Duration;

use cad_graph_court::READER;
use worth_authz::{Grant, GrantTarget, Rights};
use worth_exec::ExecutionBudget;
use worth_id::{EntityId, TableId};
use worth_ptree::Aabb;
use worth_relational::{
    DriverOutcome, EffectDriver, EffectIntent, EffectPayload, EffectState, Error, HolderCensus,
    IdempotencyKey, Inbound, ReconcileOutcome, ScheduleSpec, Tx, WalkDirection, MAIN,
};
use worth_signal::{MissedTicks, Temporal, TickSpan};
use worth_value::{InlineBytes, Value};

use super::part_graph::{blank, part, root_of, Parts, BOX, LINK, PART, SEEN, SHAPE, TRANSITION};

const OPERATOR: EntityId = EntityId::new(TableId::new(93), 1, 0);
const STAMP: u64 = 7;

struct Unsure;

impl EffectDriver for Unsure {
    fn dispatch(&self, _: &IdempotencyKey, _: &EffectIntent) -> DriverOutcome {
        DriverOutcome::Uncertain
    }

    fn reconcile(&self, _: &IdempotencyKey) -> DriverOutcome {
        DriverOutcome::Uncertain
    }
}

fn intent() -> EffectIntent {
    EffectIntent {
        destination: 3,
        operation: 1,
        payload: EffectPayload::Inline(InlineBytes::from_array(&[1])),
    }
}

fn shape(tx: &mut Tx, part: EntityId, value: i64) -> Result<(), Error> {
    tx.put(part, SHAPE, vec![Value::Int(value)])
}

#[test]
fn a_closing_home_refuses_new_holders_and_names_every_one_it_waits_for() {
    let parts = Parts::new(blank());
    let tx = parts.home.begin(MAIN).unwrap();
    let view = parts.home.view(MAIN, READER).unwrap();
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
    match parts.home.close() {
        Err(Error::HoldersRemain(census)) => assert_eq!(census, waiting),
        other => panic!("the close must wait for its holders, got {other:?}"),
    }
    assert!(parts.home.is_closing());
    assert!(matches!(parts.home.begin(MAIN), Err(Error::HomeClosed)));
    assert!(matches!(
        parts.home.view(MAIN, READER),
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
    parts.home.close().unwrap();
    parts.home.close().unwrap();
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
    let claim = parts.home.claim_effect(effect).unwrap();
    match parts.home.close() {
        Err(Error::HoldersRemain(census)) => assert_eq!(census.in_flight_effects, 1),
        other => panic!("a claimed effect holds the home open, got {other:?}"),
    }
    parts
        .home
        .settle_effect(claim, DriverOutcome::Completed)
        .unwrap();
    assert_eq!(
        parts.home.effect(effect).unwrap().state(),
        EffectState::Completed
    );
    parts.home.close().unwrap();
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
    parts.act(|tx| {
        tx.set_principal(OPERATOR, true)?;
        tx.grant(&Grant::allow(
            EntityId::new(TableId::new(92), 1, 0),
            OPERATOR,
            Rights::of(&[TRANSITION]),
            GrantTarget::Branch(MAIN),
        ))
    });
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
    let view = parts.home.view(MAIN, READER).unwrap();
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
    let pin = parts.home.effect_pin(effect).unwrap();
    let report = parts.home.complete_effect(pin, ReconcileOutcome::Confirmed);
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
    let mut tx = parts.home.begin(MAIN).unwrap();
    tx.set_budget(ExecutionBudget::new(Some(0), None));
    let label = tx.create(super::part_graph::LABEL, 1, SEEN).unwrap();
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
        Ok(reads.spatial_in(PROBED, BOX, &query)?.len() as i64)
    }));
    let root = parts.parts(1)[0];
    let label = parts.label(root);
    assert_eq!(parts.shown(label), 0);
    let boxed = |cluster: u64, at: i64| {
        parts.act(|tx| {
            let part = tx.create(PART, cluster, SEEN)?;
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
