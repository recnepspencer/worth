//! An action that decides on an effect still being live decides inside its
//! own attempt: the ledger row joins the attempt's read set, so a provider
//! settling the effect after the check but before the seal makes the
//! action run again, which refuses it, and nothing it wrote lands.

use worth_query_host::{Acted, Error, Run, Session};
use worth_query_ops::OpsDraftExt;
use worth_query_ops::{
    Dispatch, DriverOutcome, EffectDriver, EffectIntent, Probe, ReconcileOutcome,
};

use super::effects_and_schedules::{intent, ops, ticket, tickets, Edit, Notify, Ops, Ticket};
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
fn follow_up(session: &Session<Ops>, id: u64, race: impl FnOnce()) -> (Result<(), Error>, u32) {
    let (mut race, mut runs) = (Some(race), 0);
    let acted = session.act(Run::fresh(session.principal(), Edit {}), |w, _| {
        runs += 1;
        w.require_current_effect(id, worth_query_host::MAIN)?;
        if let Some(race) = race.take() {
            race();
        }
        let row = Ticket {
            title: text("follow up"),
            sent: 0,
        };
        w.insert(row).map(drop)
    });
    (acted.and_then(Acted::executed).map(drop), runs)
}

pub(super) fn spine(result: Result<(), Error>) -> worth_relational::Error {
    match result.map_err(worth_query_runtime::error_into_inner) {
        Err(worth_query_runtime::ErrorInner::Relational(refused)) => *refused,
        other => panic!("not a spine refusal: {other:?}"),
    }
}

#[test]
fn an_effect_settling_mid_attempt_reruns_and_refuses_the_write() {
    let (home, session, _) = ops(&clock());
    let row = ticket(&session);
    let (_, sent) = session
        .act(Run::fresh(row, Notify {}), |w, _| w.send_effect(intent(1)))
        .and_then(Acted::executed)
        .unwrap();
    let id = sent.effects()[0];
    let (live, runs) = follow_up(&session, id, || {});
    live.unwrap();
    assert_eq!(runs, 1, "a pending effect is live");
    let filed = tickets(&session);
    let (refused, runs) = follow_up(&session, id, || {
        worth_query_ops::OpsHome::new(&home)
            .drive_effects(&Finishes, 1)
            .unwrap();
    });
    let closed = worth_relational::Error::EffectClosed { effect: id };
    assert_eq!(spine(refused), closed);
    assert_eq!(runs, 2, "the settlement conflicts the first attempt");
    assert_eq!(
        tickets(&session),
        filed,
        "nothing the refused attempt wrote lands"
    );
    let unknown = worth_relational::Error::EffectClosed { effect: id + 1 };
    assert_eq!(spine(follow_up(&session, id + 1, || {}).0), unknown);
}
