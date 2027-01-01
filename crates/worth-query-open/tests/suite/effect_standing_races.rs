//! An action that decides on an effect still being live decides inside its
//! own attempt: the ledger row joins the attempt's read set, so a provider
//! settling the effect after the check but before the seal makes the
//! action run again, which refuses it, and nothing it wrote lands.

use std::sync::atomic::Ordering;
use worth_query_host::{Error, Session};
use worth_query_ops::{
    Dispatch, DriverOutcome, EffectDriver, EffectIntent, Probe, ReconcileOutcome,
};

use super::effects_and_schedules::{
    ops_with_hooks, ticket, tickets, Edit, Ops, OpsEditOp, OpsHooks, OpsNotifyOp, SendEffect,
};
use super::fixture::{clock, text};

/// A provider that finishes every effect it is sent.
pub(super) struct Finishes;

impl EffectDriver for Finishes {
    fn dispatch(&self, _: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        DriverOutcome::Completed
    }

    fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
        ReconcileOutcome::ProvenNotExecuted
    }
}

/// Files a follow-up ticket while effect `id` is live; `race` lands
/// between the check and the seal of the first attempt. Answers the
/// outcome and how many attempts ran.
fn follow_up(
    session: &Session<Ops>,
    hooks: &OpsHooks,
    id: u64,
    race: Option<impl FnOnce() + Send>,
) -> (Result<(), Error>, u32) {
    hooks.edit_runs.store(0, Ordering::SeqCst);
    let pause = race.is_some();
    let input = Edit {
        ops: worth_query_decl::BoundedVec::new(vec![
            OpsEditOp::RequireCurrentEffect {
                effect: id,
                branch: worth_query_host::MAIN.get(),
                pause,
            },
            OpsEditOp::InsertTicket {
                title: text("follow up"),
                sent: 0,
            },
        ])
        .unwrap(),
    };
    let acted = match race {
        None => session.act(input),
        Some(race) => std::thread::scope(|scope| {
            let running = scope.spawn(|| session.act(input));
            hooks.edit_pause.wait_entered();
            race();
            hooks.edit_pause.release();
            running.join().unwrap()
        }),
    };
    let runs = hooks.edit_runs.load(Ordering::SeqCst) as u32;
    (acted.map(drop).map_err(worth_query_host::Error::from), runs)
}

pub(super) fn spine(result: Result<(), Error>) -> worth_relational::Error {
    match result.map_err(worth_query_runtime::error_into_inner) {
        Err(worth_query_runtime::ErrorInner::Relational(refused)) => *refused,
        other => panic!("not a spine refusal: {other:?}"),
    }
}

#[test]
fn an_effect_settling_mid_attempt_reruns_and_refuses_the_write() {
    let hooks = OpsHooks::default();
    let (home, session, _) = ops_with_hooks(&clock(), hooks.clone());
    let _row = ticket(&session);
    let (_, sent) = session
        .observe_publication(|session| {
            session.act(SendEffect::one(OpsNotifyOp::SendOpsEffect { operation: 1 }))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    let id = sent.effects()[0];
    let (live, runs) = follow_up(&session, &hooks, id, None::<fn()>);
    live.unwrap();
    assert_eq!(runs, 1, "a pending effect is live");
    let filed = tickets(&session);
    let (refused, runs) = follow_up(
        &session,
        &hooks,
        id,
        Some(|| {
            worth_query_ops::OpsHome::new(&home)
                .drive_effects(&Finishes, 1)
                .unwrap();
        }),
    );
    let closed = worth_relational::Error::EffectClosed { effect: id };
    assert_eq!(spine(refused), closed);
    assert_eq!(runs, 2, "the settlement conflicts the first attempt");
    assert_eq!(
        tickets(&session),
        filed,
        "nothing the refused attempt wrote lands"
    );
    let unknown = worth_relational::Error::EffectClosed { effect: id + 1 };
    assert_eq!(
        spine(follow_up(&session, &hooks, id + 1, None::<fn()>).0),
        unknown
    );
}
