//! Conformance with the Quint model `proofs/quint/AsyncAndTemporalLifecycle.qnt`:
//! production transitions, written as ITF traces, must equal the traces
//! committed under `proofs/quint/conformance/`, which `tools/quint/run_quint.py
//! trace` replays through the model. Set `WORTH_BLESS_TRACES=1` to rewrite
//! them after an intended change.

use std::num::NonZeroU32;

use worth_signal::{
    AsyncPolicy, AttemptId, Backoff, Event, Gate, ObligationId, ObligationParts, ObligationTable,
    Outcome, Phase, RetryPolicy, Supersede, Temporal, TemporalState, Tick, TickSpan, WaiterId,
};

const OBLIGATION_TRACE: &str =
    include_str!("../../../../proofs/quint/conformance/obligation_lifecycle.itf.json");
const DEBOUNCE_TRACE: &str =
    include_str!("../../../../proofs/quint/conformance/debounce_burst.itf.json");

fn int(value: i64) -> String {
    format!("{{ \"#bigint\": \"{value}\" }}")
}

/// An ITF trace of flat record states, one line per state.
fn itf(states: &[Vec<(&str, String)>]) -> String {
    let lines: Vec<String> = states
        .iter()
        .enumerate()
        .map(|(index, fields)| {
            let fields: Vec<String> = fields
                .iter()
                .map(|(name, value)| format!("\"{name}\": {value}"))
                .collect();
            format!(
                "    {{ \"#meta\": {{ \"index\": {index} }}, {} }}",
                fields.join(", ")
            )
        })
        .collect();
    format!("{{\n  \"#meta\": {{ \"format\": \"ITF\" }},\n  \"vars\": [\"trace\"],\n  \"states\": [\n{}\n  ]\n}}\n", lines.join(",\n"))
}

fn same_as_committed(name: &str, committed: &str, produced: &str) {
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        let path = format!(
            "{}/../../proofs/quint/conformance/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::write(path, produced).expect("bless trace");
        return;
    }
    assert_eq!(
        produced, committed,
        "{name} no longer matches production; replay it through the model and bless"
    );
}

/// The model's view of one record after `event`.
fn obligation_state(
    event: &str,
    arg: i64,
    ok: bool,
    part: &ObligationParts,
) -> Vec<(&'static str, String)> {
    let (phase, running, tries) = match part.phase {
        Phase::Idle => ("Idle", -1, 0),
        Phase::Running {
            attempt,
            try_number,
            ..
        } => ("Running", attempt.get() as i64, try_number),
        Phase::Backoff { failed, .. } => ("Backoff", -1, failed),
        Phase::Ready => ("Ready", -1, 0),
        Phase::Failed { tries } => ("Failed", -1, tries),
        Phase::Cancelled => ("Cancelled", -1, 0),
    };
    let waiters: Vec<String> = part
        .waiters
        .iter()
        .map(|waiter| int(waiter.get() as i64))
        .collect();
    vec![
        ("event", format!("\"{event}\"")),
        ("arg", int(arg)),
        ("ok", ok.to_string()),
        (
            "restart",
            (part.policy.supersede == Supersede::Restart).to_string(),
        ),
        ("phase", format!("\"{phase}\"")),
        ("running", int(running)),
        ("tries", int(i64::from(tries))),
        ("next", int(part.next_attempt as i64)),
        (
            "waiters",
            format!("{{ \"#set\": [{}] }}", waiters.join(", ")),
        ),
        ("published", part.published.to_string()),
        ("stale", part.stale_since.is_some().to_string()),
        ("rerun", part.rerun.to_string()),
        ("staleAccepted", "false".to_string()),
    ]
}

#[test]
fn obligation_lifecycle_trace_matches_the_committed_model_trace() {
    let id = ObligationId::new(1);
    let retry = RetryPolicy {
        max_attempts: NonZeroU32::new(3).expect("nonzero"),
        backoff: Backoff::Fixed(TickSpan::ONE),
    };
    let policy = AsyncPolicy {
        retry,
        timeout: TickSpan::new(5),
        ..AsyncPolicy::once()
    };
    let mut table = ObligationTable::new();
    table.register(id, policy).expect("register");
    let settled = |attempt, ok: bool| Event::Settled {
        attempt: AttemptId::new(attempt),
        outcome: if ok {
            Outcome::Succeeded
        } else {
            Outcome::Failed
        },
    };
    let script: Vec<(Event, &str, i64, bool, u64)> = vec![
        (Event::Invalidate, "invalidate", 0, true, 0),
        (
            Event::Await {
                waiter: WaiterId::new(1),
            },
            "await",
            1,
            true,
            0,
        ),
        (
            Event::Await {
                waiter: WaiterId::new(2),
            },
            "await",
            2,
            true,
            0,
        ),
        (Event::Invalidate, "invalidate", 0, true, 1),
        (settled(0, true), "settle", 0, true, 2),
        (Event::Elapse, "timeout", 0, true, 6),
        (Event::Elapse, "retry", 0, true, 7),
        (settled(2, false), "settle", 2, false, 8),
        (Event::Elapse, "retry", 0, true, 9),
        (settled(3, false), "settle", 3, false, 10),
        (Event::Invalidate, "invalidate", 0, true, 11),
        (
            Event::Release {
                waiter: WaiterId::new(1),
            },
            "release",
            1,
            true,
            12,
        ),
        (
            Event::Release {
                waiter: WaiterId::new(2),
            },
            "release",
            2,
            true,
            12,
        ),
        (
            Event::Await {
                waiter: WaiterId::new(1),
            },
            "await",
            1,
            true,
            13,
        ),
        (settled(5, true), "settle", 5, true, 14),
    ];
    let mut states = vec![obligation_state("start", 0, true, &table.export()[0])];
    for (event, name, arg, ok, now) in script {
        // A refused settlement leaves the record as it was, as in the model.
        let _ = table.apply(id, event, Tick::new(now));
        states.push(obligation_state(name, arg, ok, &table.export()[0]));
    }
    assert_eq!(table.phase(id).expect("phase"), Phase::Ready);
    same_as_committed(
        "obligation_lifecycle.itf.json",
        OBLIGATION_TRACE,
        &itf(&states),
    );
}

#[test]
fn debounce_burst_trace_matches_the_committed_model_trace() {
    let debounce = Temporal::Debounce(TickSpan::new(3).expect("positive"));
    let mut state = TemporalState::default();
    let mut last_change = -1;
    let quiet = vec![
        ("now", int(-1)),
        ("changed", "false".to_string()),
        ("pending", int(-1)),
        ("due", int(-1)),
        ("fired", "false".to_string()),
        ("lastChange", int(-1)),
        ("early", "false".to_string()),
    ];
    let mut states = vec![quiet];
    for (index, (now, changed)) in [
        (0, false),
        (1, true),
        (2, true),
        (5, false),
        (6, false),
        (7, true),
        (10, false),
    ]
    .into_iter()
    .enumerate()
    {
        if changed || index == 0 {
            last_change = now;
        }
        let decision = debounce.decide(state, changed, Tick::new(now as u64));
        state = decision.state();
        let due = match decision.gate() {
            Gate::Deferred { until } => until.get() as i64,
            Gate::Eligible | Gate::Suppressed => -1,
        };
        let pending = state.pending_since().map_or(-1, |since| since.get() as i64);
        states.push(vec![
            ("now", int(now)),
            ("changed", changed.to_string()),
            ("pending", int(pending)),
            ("due", int(due)),
            ("fired", (decision.gate() == Gate::Eligible).to_string()),
            ("lastChange", int(last_change)),
            ("early", "false".to_string()),
        ]);
    }
    same_as_committed("debounce_burst.itf.json", DEBOUNCE_TRACE, &itf(&states));
}
