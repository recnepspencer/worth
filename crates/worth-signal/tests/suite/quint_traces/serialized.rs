//! Observe a serialized completion on both sides of the settlement boundary.

use super::{itf, obligation_state, same_as_committed};
use crate::{serial, stamp, Fetch};
use worth_signal::{AsyncPolicy, Batch, Command, Completion, Supersede, Temporal, TickSpan};

const TRACE: &str =
    include_str!("../../../../../proofs/quint/conformance/serialized_rerun.itf.json");

#[test]
fn serialized_rerun_trace_matches_the_committed_model_trace() {
    let policy = AsyncPolicy {
        supersede: Supersede::AfterCurrent,
        stale_while_revalidate: TickSpan::new(7),
        ..AsyncPolicy::once()
    };
    let throttle = Temporal::Throttle {
        window: TickSpan::ONE,
        leading: true,
    };
    let mut f = Fetch::with_pace(policy, 1, Some(throttle));
    let state = |event: &str, arg, ok, f: &Fetch| obligation_state(event, arg, ok, f, false);
    let mut states = vec![state("start", 0, true, &f)];
    f.graph.get(f.readers[0], &serial()).unwrap();
    states.push(state("pull", 1, true, &f));
    f.settle();
    states.push(state("dispatch", 0, true, &f));

    for (attempt, success) in [(0, true), (1, false)] {
        f.now = 2 * attempt + 1;
        let query = 2 + 2 * i64::try_from(attempt).unwrap();
        assert_eq!(f.set(f.query, query), []);
        states.push(state("invalidate", 0, true, &f));
        let outcome = if success {
            Completion::Succeeded(42)
        } else {
            Completion::Failed
        };
        let mut edit = Batch::new();
        edit.complete(f.fetch, f.tokens[&attempt].clone(), outcome)
            .set(f.query, query + 1);
        f.seq += 1;
        f.graph.commit(stamp(f.seq), edit).unwrap();
        states.push(state(
            "complete",
            i64::try_from(attempt).unwrap(),
            success,
            &f,
        ));
        assert_eq!(f.settle(), []);
        states.push(state("defer", 0, true, &f));
        let commands = f.at(f.now + 1);
        assert!(
            matches!(commands.as_slice(), [Command::Start { request, attempt: id, .. }]
            if *request == query + 1 && id.get() == attempt + 1)
        );
        states.push(state("invalidate", 0, true, &f));
    }
    same_as_committed("serialized_rerun.itf.json", TRACE, &itf(&states));
}
