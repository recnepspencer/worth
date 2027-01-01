use super::*;
use worth_query_ops::ReadHeadOpsExt;

/// The model of `StoppedAttempt.lean` proves how a job ends (0 an answer, 1 a
/// local refusal, 2 the request's stop) and how many of its three demands
/// are kept, by what the innermost child met.
#[test]
fn a_childs_refusal_replays_the_proved_memo_vector() {
    let lean = include_str!(
        "../../../../../../proofs/lean/composition/stopped_attempt/StoppedAttempt.lean"
    );
    let mut observed = Vec::new();
    for typed in [false, true] {
        for (meets, units) in [
            (Meets::Charge, AMPLE),
            (Meets::Charge, TIGHT),
            (Meets::Cancel, AMPLE),
            (Meets::NestedScope, AMPLE),
            (Meets::HiddenCharge, TIGHT),
        ] {
            let asker = asker();
            let token = asker.hand.cancel.token();
            let job = asker
                .session
                .pin()
                .unwrap()
                .compute_job(bytes(units), token)
                .unwrap();
            let ended = job.run(|ctx| quoted(ctx, typed, meets));
            observed.push(match ended.map_err(|refused| refused.interruption()) {
                Ok(_) => 0,
                Err(Some(worth_query_host::Interruption::NestedBudgetExceeded)) => 1,
                Err(Some(_)) => 2,
                Err(None) => panic!("the child refused for no stop"),
            });
            observed.push(asker.resident() as u64);
        }
    }
    assert_eq!(observed, numbers(definition(lean, "memoVector")));
}

#[test]
fn a_siblings_nested_refusal_leaves_the_grandchild_cached() {
    let asker = asker();
    let token = asker.hand.cancel.token();
    let job = asker
        .session
        .pin()
        .unwrap()
        .compute_job(bytes(8), token)
        .unwrap();
    let (answer, spent) = job
        .run(|ctx| ctx.ask::<Overlapping>(&Overlap::Both))
        .unwrap();
    assert_eq!(answered(answer), CHILD);
    assert_eq!(asker.hand.runs.load(Ordering::SeqCst), 1);
    // One for each of the four recipes, and the grandchild's own three.
    assert_eq!(spent.work_units(), 4 + 3);
}

#[test]
fn top_level_siblings_overlap_and_return_in_input_order() {
    let asker = asker();
    let job = asker
        .session
        .pin()
        .unwrap()
        .compute_job(bytes(AMPLE), asker.hand.cancel.token())
        .unwrap();
    // Charges and Overruns rendezvous on both sides of the nested refusal.
    let (answers, _) = job
        .run(|ctx| {
            ctx.ask_each::<Overlapping>(&[Overlap::Twice, Overlap::Overruns, Overlap::Twice])
        })
        .unwrap();
    assert_eq!(
        answers.into_iter().map(answered).collect::<Vec<_>>(),
        [CHILD, 0, CHILD]
    );
    assert_eq!(asker.hand.runs.load(Ordering::SeqCst), 1);
}

#[test]
fn competing_job_stops_keep_the_first() {
    let lean = include_str!(
        "../../../../../../proofs/lean/composition/stopped_attempt/StoppedAttempt.lean"
    );
    let mut observed = Vec::new();
    for cancel_first in [false, true] {
        let asker = asker();
        let cancel = &asker.hand.cancel;
        let job = asker
            .session
            .pin()
            .unwrap()
            .compute_job(bytes(TIGHT), cancel.token())
            .unwrap();
        let result = job.run(|ctx| {
            if cancel_first {
                cancel.cancel();
            }
            drop(ctx.charge(6, 0));
            cancel.cancel();
            drop(ctx.charge(6, 0));
            Ok(())
        });
        observed.push(match result.unwrap_err().interruption() {
            Some(worth_query_host::Interruption::BudgetExceeded) => 1,
            Some(worth_query_host::Interruption::Cancelled) => 2,
            other => panic!("unexpected stop {other:?}"),
        });
    }
    assert_eq!(observed, numbers(definition(lean, "competingVector")));
}
