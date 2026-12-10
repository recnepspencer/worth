//! Keyed runs, checked against the retention watermark the driver keeps,
//! and the effect ledger, checked against the reconciliation law: a run
//! of a windowed key issued before the watermark is answered unknown,
//! never run; any other retry replays; an unbounded key is never retired;
//! and a still-uncertain report never returns an effect to pending.

use dst_court::Rng;
use worth_query_host::{
    Acted, Clock, EffectState, Error, Inbound, ReconcileOutcome, Run, RunKey, Timestamp,
};

use super::ops::Answer;
use super::plan::Plan;
use super::program::{Doc, Edit, FiledIn};
use super::world::World;

/// A key some run committed under.
#[derive(Clone, Copy, Debug)]
pub struct Key {
    pub raw: [u8; 32],
    /// When its caller first issued it, in microseconds; `None` unbounded.
    pub issued: Option<i64>,
}

/// One keyed run: a retry of a committed key, or a fresh key issued
/// `age` seconds ago (windowed) or unbounded.
#[derive(Clone, Copy, Debug)]
pub enum KeyRun {
    Retry(usize),
    Fresh { windowed: bool, age: u64, at: u64 },
}

impl KeyRun {
    pub fn draw(rng: &mut Rng, plan: &Plan) -> Self {
        match !plan.keys.is_empty() && rng.chance(1, 2) {
            true => Self::Retry(rng.index(plan.keys.len())),
            false => Self::Fresh {
                windowed: rng.chance(3, 4),
                age: rng.range(0, 30),
                at: plan.ops,
            },
        }
    }

    /// The key this run runs under, at `now` microseconds.
    pub fn key(&self, plan: &Plan, now: i64) -> Key {
        match *self {
            Self::Retry(index) => plan.keys[index],
            Self::Fresh { windowed, age, at } => Key {
                raw: raw(at),
                issued: windowed.then(|| now - (age * 1_000_000) as i64),
            },
        }
    }
}

fn raw(at: u64) -> [u8; 32] {
    let mut raw = [0x4B; 32];
    raw[..8].copy_from_slice(&at.to_be_bytes());
    raw
}

/// Runs `run` as the editor, asserting the watermark decides it.
pub fn run(world: &World, plan: &Plan, run: &KeyRun) -> Answer {
    let now = world.clock.wall().expect("a wall clock").unix_micros();
    let key = run.key(plan, now);
    let run_key = match key.issued {
        Some(issued) => RunKey::windowed(Timestamp::from_unix_micros(issued), key.raw),
        None => RunKey::unbounded(key.raw),
    };
    let folder = world.ids.folders[0];
    let outcome = world.editor.act::<Edit, _>(
        Run::Keyed {
            key: run_key,
            request: key.raw,
        },
        world.editor.principal(),
        None,
        |w| {
            let doc = w.insert(Doc { size: 1, cost: 0 })?;
            w.relate::<FiledIn>(doc, folder)?;
            Ok(doc)
        },
    );
    let retired = key
        .issued
        .is_some_and(|issued| plan.watermark.is_some_and(|mark| issued < mark));
    let retry = matches!(run, KeyRun::Retry(_));
    match (outcome, retired, retry) {
        (Err(Error::IdempotencyUnknown { .. }), true, _) => Answer::Refused("HOST_IDEMPOTENCY_UNKNOWN"),
        (Ok(Acted::Replayed { .. }), false, true) => Answer::Note("replayed".into()),
        (Ok(Acted::Executed(doc, _)), false, false) => Answer::Doc(doc),
        (other, retired, retry) => panic!(
            "watermark consistency: key {key:?} (retired {retired}, retry {retry}) under {:?} answered {}",
            plan.watermark,
            describe(&other)
        ),
    }
}

fn describe<R>(outcome: &Result<Acted<R>, Error>) -> String {
    match outcome {
        Ok(Acted::Executed(..)) => "executed".into(),
        Ok(Acted::Replayed { .. }) => "replayed".into(),
        Ok(Acted::InFlight) => "in flight".into(),
        Ok(Acted::Conflict) => "conflict".into(),
        Ok(Acted::Indeterminate(error)) => format!("indeterminate: {error}"),
        Err(error) => format!("refused: {error}"),
    }
}

/// Drives the effect ledger: claims and completes, claims and leaves in
/// flight, or reconciles a sent effect with a provider's report.
pub fn drive(world: &World, (plan, twin): (&Plan, usize), effect: usize, choice: u8) -> Answer {
    let ledger = world.home.effects();
    if choice < 2 {
        let due = ledger.due_effects(4).expect("due effects");
        let Some(first) = due.first() else {
            return Answer::Note("nothing due".into());
        };
        let claim = ledger
            .claim_effect(first.id())
            .expect("claims a due effect");
        if choice == 0 {
            ledger.complete_effect(claim).expect("completes");
        }
        return Answer::Effect(first.id());
    }
    let Some(id) = plan.effects.get(effect).map(|ids| ids[twin]) else {
        return Answer::Note("no effect".into());
    };
    let report = match choice {
        2 => ReconcileOutcome::Confirmed,
        3 => ReconcileOutcome::ProvenNotExecuted,
        _ => ReconcileOutcome::StillUncertain,
    };
    let before = ledger.effect(id).expect("an effect").state();
    let answered = ledger.reconcile_effect(id, report);
    let after = ledger.effect(id).expect("an effect").state();
    if report == ReconcileOutcome::StillUncertain && before != EffectState::Pending {
        assert_ne!(
            after,
            EffectState::Pending,
            "a still-uncertain report resent effect {id}"
        );
    }
    if before.is_terminal() {
        assert_eq!(after, before, "a report moved settled effect {id}");
    }
    match answered {
        Ok(inbound) => {
            let inbound = match inbound {
                Inbound::Recorded(_) => "recorded".to_owned(),
                other => format!("{other:?}"),
            };
            Answer::Note(format!("{inbound} {before:?} -> {after:?}"))
        }
        Err(error) => Answer::Refused(error.spec().code),
    }
}
