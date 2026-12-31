//! Keyed runs, checked against the retention watermark the driver keeps,
//! and the effect ledger, checked against the reconciliation law: a run
//! of a windowed key issued before the watermark is answered unknown,
//! never run; any other retry replays; an unbounded key is never retired;
//! and a still-uncertain report never returns an effect to pending.

use dst_court::Rng;
use worth_query_decl::Timestamp;
use worth_query_host::{Acted, Draft, Error, PreparedPreview, Run, RunKey};
use worth_query_open::Clock;
use worth_query_ops::EffectState;
use worth_query_ops::{
    Dispatch, DriverOutcome, EffectDriver, EffectIntent, Inbound, Probe, ReconcileOutcome,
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
    let mode = Some(run_key.with_request(key.raw));
    let editor = world.editor.principal();
    let write = |w: &mut Draft<'_, _, Edit>| {
        let doc = w.insert(Doc { size: 1, cost: 0 })?;
        w.relate::<FiledIn>(doc, folder)?;
        Ok(doc)
    };
    // Every other operation settles the run as a preview, then publishes it.
    // A retry so meets keys committed at its own door and at the other.
    let outcome = if plan.ops.is_multiple_of(2) {
        world.editor.act(
            {
                let request = Run::fresh(editor, Edit {});
                match mode {
                    Some(key) => request.with_request_key(key),
                    None => request,
                }
            },
            |draft, _| write(draft),
        )
    } else {
        let prepared = (world.editor).prepare_preview::<_, _, _>(
            {
                let request = Run::fresh(editor, Edit {});
                match mode {
                    Some(key) => request.with_request_key(key),
                    None => request,
                }
            },
            |draft, _| write(draft),
            |_, _| Ok(()),
        );
        prepared.and_then(|prepared| match prepared {
            PreparedPreview::Settled((), staged) => world.editor.publish_preview(staged),
            PreparedPreview::Answered(acted) => Ok(acted),
        })
    };
    let retired = key
        .issued
        .is_some_and(|issued| plan.watermark.is_some_and(|mark| issued < mark));
    let retry = matches!(run, KeyRun::Retry(_));
    match (outcome, retired, retry) {
        (Err(ref e), true, _) if e.code() == "HOST_IDEMPOTENCY_UNKNOWN" => {
            Answer::Refused("HOST_IDEMPOTENCY_UNKNOWN")
        }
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
        Ok(Acted::Withheld) => "withheld".into(),
        Ok(Acted::Indeterminate(error)) => format!("indeterminate: {error}"),
        Err(error) => format!("refused: {error}"),
    }
}

struct Provider(u8);
impl EffectDriver for Provider {
    fn dispatch(&self, _: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        if self.0 == 0 {
            DriverOutcome::Completed
        } else {
            DriverOutcome::Accepted
        }
    }
    fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
        ReconcileOutcome::StillUncertain
    }
}
/// Drive a single admitted turn or authenticate a provider report.
pub fn drive(world: &World, (plan, twin): (&Plan, usize), effect: usize, choice: u8) -> Answer {
    let ledger = &world.home;
    if choice < 2 {
        let due = worth_query_ops::OpsHome::new(ledger)
            .due_effects(1)
            .expect("due");
        let report = worth_query_ops::OpsHome::new(ledger)
            .drive_effects(&Provider(choice), 1)
            .expect("drive");
        if report.dispatched == 1 {
            return Answer::Effect(due[0].id());
        }
        return Answer::Note(format!("{} questions", report.reconciled));
    }
    let Some(id) = plan.effects.get(effect).map(|ids| ids[twin]) else {
        return Answer::Note("no effect".into());
    };
    let report = match choice {
        2 => ReconcileOutcome::Confirmed,
        3 => ReconcileOutcome::ProvenNotExecuted,
        _ => ReconcileOutcome::StillUncertain,
    };
    let before = worth_query_ops::OpsHome::new(ledger)
        .effect(id)
        .expect("an effect")
        .state();
    let key = worth_query_ops::OpsHome::new(ledger)
        .effect(id)
        .expect("intent")
        .intent()
        .key(super::program::HOME);
    let pin = worth_query_ops::OpsHome::new(ledger)
        .effect_pin(id, &key)
        .expect("pin");
    let answered = worth_query_ops::OpsHome::new(ledger).report_effect(pin, report);
    let after = worth_query_ops::OpsHome::new(ledger)
        .effect(id)
        .expect("an effect")
        .state();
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
