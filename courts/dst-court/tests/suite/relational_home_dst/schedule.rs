//! Schedules: one interval schedule on `MAIN`, each occurrence firing at
//! most once even across undo and reopen.

use dst_court::Trace;
use worth_id::{BranchId, EntityId};
use worth_relational::{ScheduleSpec, MAIN};
use worth_signal::{MissedTicks, Temporal, TickSpan};
use worth_value::Clock;

use super::edits::{apply, apply_model, Act};
use super::model::Front;
use super::{
    attempt, commit_of, int, landed, must, Crash, Sim, ACTION, ALARM, FIRED, PUBLIC, SCHEDULE,
    UNSEEN,
};

/// A schedule's period: a few steps of the simulated clock.
const PERIOD: u64 = 5_000;

/// Defines the simulation's one schedule on `MAIN`, beside the alarm its
/// action sets to each occurrence's ordinal.
pub(super) fn schedule(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    if sim.model.schedule.is_some() {
        return fire(sim, step, trace);
    }
    let alarm = sim.entity(ALARM);
    let id = EntityId::new(SCHEDULE, alarm.slot(), 0);
    let act = Act::Insert {
        entity: alarm,
        owner: None,
        scope: PUBLIC,
        aspects: vec![(FIRED, int(0))],
    };
    let mut rows = (**sim.model.rows(MAIN)).clone();
    apply_model(&mut rows, &act);
    trace.op(step, format_args!("define schedule {id:?} with {alarm:?}"));
    let mut after = sim.model.clone();
    after.schedule = Some(id);
    after.advance(MAIN, UNSEEN, rows.clone(), Vec::new(), None, None);
    let mut tx = must(sim.home().begin(MAIN, None), "begin")?;
    must(apply(&mut tx, &act), "alarm")?;
    let temporal = Temporal::Interval {
        period: TickSpan::new(PERIOD).expect("a period"),
        missed: MissedTicks::CollapseToOne,
    };
    must(
        tx.define_schedule(ScheduleSpec::new(id, temporal, ACTION)),
        "define_schedule",
    )?;
    let receipt = landed(sim.home().commit(tx), &after)?
        .unwrap_or_else(|error| panic!("schedule refused: {error:?}"));
    sim.model.schedule = Some(id);
    sim.model
        .land(MAIN, commit_of(&receipt), rows, Vec::new(), None);
    Ok(MAIN)
}

/// Only the defining commit inserts the alarm. Its presence tracks the
/// schedule row across history, independently of later writes to FIRED.
pub(super) fn transfers_definition(sim: &Sim, target: BranchId, rows: &super::model::Rows) -> bool {
    sim.model.schedule.is_some_and(|id| {
        let key = (EntityId::new(ALARM, id.slot(), 0), super::model::DIR);
        sim.model.rows(target).contains_key(&key) != rows.contains_key(&key)
    })
}

/// What one candidate frontier does at `now`: the ordinal it fires, if
/// any, and the frontier after.
fn predict(front: Option<Front>, now: u64) -> (Option<u64>, Option<Front>) {
    match front {
        None => (
            None,
            Some(Front {
                activation: now,
                fired: 0,
                due: now + PERIOD,
            }),
        ),
        Some(front) if now >= front.due => {
            let due = front.due + PERIOD * ((now - front.due) / PERIOD + 1);
            (
                Some(front.fired + 1),
                Some(Front {
                    fired: front.fired + 1,
                    due,
                    ..front
                }),
            )
        }
        same => (None, same),
    }
}

/// Fires `MAIN`'s schedule if its head holds the definition: activated on
/// first sight, then once per elapsed period by a frontier no undo, merge
/// or reopen rewinds.
pub(super) fn fire(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let wall = sim.clock.wall().expect("the manual clock reads");
    let now = u64::try_from(wall.unix_micros()).unwrap_or(0);
    let rows = sim.model.rows(MAIN).clone();
    let alarm = sim
        .model
        .schedule
        .map(|id| EntityId::new(ALARM, id.slot(), 0))
        .filter(|alarm| rows.contains_key(&(*alarm, 0)));
    let predictions: Vec<(Option<u64>, Option<Front>)> = match alarm {
        Some(_) => sim
            .model
            .frontiers
            .iter()
            .map(|front| predict(*front, now))
            .collect(),
        None => sim
            .model
            .frontiers
            .iter()
            .map(|front| (None, *front))
            .collect(),
    };
    trace.op(
        step,
        format_args!(
            "fire_due on MAIN at {now}: alarm={alarm:?} frontiers={:?} predict={predictions:?}",
            sim.model.frontiers
        ),
    );
    let mut uncertain = sim.model.clone();
    uncertain
        .frontiers
        .extend(predictions.iter().map(|(_, next)| *next));
    uncertain.frontiers.sort();
    uncertain.frontiers.dedup();
    let mut afters = Vec::new();
    if let Some((alarm, ordinal)) = alarm.zip(predictions.iter().find_map(|(fires, _)| *fires)) {
        let mut next = (*rows).clone();
        next.insert((alarm, FIRED.get()), int(ordinal as i64));
        let mut fired = uncertain.clone();
        fired.advance(MAIN, UNSEEN, next, Vec::new(), None, None);
        afters.push(fired);
    }
    let fired = match attempt(sim.home().fire_due(MAIN)) {
        Ok(fired) => fired.unwrap_or_else(|error| panic!("fire_due refused: {error:?}")),
        Err(_) => {
            // An activation is a home-only write: whether it landed is
            // decided only by the next firing.
            sim.model.frontiers = uncertain.frontiers;
            return Err(Crash {
                afters,
                loose: false,
                regrant: None,
            });
        }
    };
    assert!(
        fired.len() <= 1,
        "one schedule fired {} occurrences in one call",
        fired.len()
    );
    let observed = fired.first().map(|fired| {
        assert_eq!(
            fired.occurrence.schedule(),
            sim.model.schedule.expect("a defined schedule"),
            "the schedule that fired"
        );
        assert_eq!(
            fired.occurrence.tick().get(),
            now,
            "an occurrence fires at the call's tick"
        );
        assert!(
            fired.refused.is_none(),
            "a system schedule was refused: {:?}",
            fired.refused
        );
        fired.occurrence.ordinal()
    });
    let kept: Vec<Option<Front>> = predictions
        .iter()
        .filter(|(fires, _)| *fires == observed)
        .map(|(_, next)| *next)
        .collect();
    assert!(
        !kept.is_empty(),
        "fire_due fired {observed:?}; the frontier candidates predicted {predictions:?}"
    );
    sim.model.frontiers = kept;
    sim.model.frontiers.sort();
    sim.model.frontiers.dedup();
    if let (Some(fired), Some(alarm), Some(ordinal)) = (fired.first(), alarm, observed) {
        let mut next = (*rows).clone();
        next.insert((alarm, FIRED.get()), int(ordinal as i64));
        sim.model
            .land(MAIN, commit_of(&fired.receipt), next, Vec::new(), None);
    }
    Ok(MAIN)
}
