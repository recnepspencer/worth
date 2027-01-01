//! Conformance with the Quint model `proofs/quint/host/`: real homes are
//! driven through four fixed scripts, a relation-bound Drive (grants,
//! revocations, grant windows, relation moves, the memo, a live fold,
//! pins, a live page and a revocation whose commit outcome is unknown, settled
//! by reopen), a plain Ops home (keyed runs, retirement and the effect
//! ledger, live pages under all four paces, and schedules on two branches),
//! a shared query with an interrupt during delivery, and `fork_schedules`
//! with a pause during a firing and separate provider opt-in.
//! Each ITF trace must equal the file committed beside the model, which
//! `run_quint.py trace` replays through `HostSessionTrace`, `WatchDeliveryTrace`
//! or `ForkSchedules`. Set `WORTH_BLESS_TRACES=1` to rewrite them after
//! an intended change.

use worth_query_ops::OpsLiveExt;
mod delivery;
mod drive;
mod fork_schedules;
mod ops;
mod readings;
mod recorded;
mod scripts;
mod standing_release;

use worth_query_decl::lowering::WorthQuery;
use worth_query_host::{Pace, TickSpan};

use super::fixture::{Held, Seen};

/// Principal ids as the model numbers them.
const ALICE: i64 = 0;
const BOB: i64 = 1;
const EDITOR: i64 = 2;

/// The model's clock unit: 100 ms.
const TICK_MICROS: i64 = 100_000;

/// One operation as the model names it: who performs it, and its three
/// integer parameters.
#[derive(Clone, Copy)]
struct Op {
    op: &'static str,
    who: i64,
    args: (i64, i64, i64),
}

fn op(op: &'static str, who: i64, args: (i64, i64, i64)) -> Op {
    Op { op, who, args }
}

/// What the home answered: an outcome and two values, as the model's
/// `last` names them.
type Answer = (&'static str, i64, i64);

/// A trace of flat `HostSessionTrace` states, one per operation.
struct Trace {
    states: Vec<String>,
}

impl Trace {
    fn new() -> Self {
        let mut trace = Self { states: Vec::new() };
        trace.push(op("start", 0, (0, 0, 0)), ("ok", 0, 0));
        trace
    }

    fn push(&mut self, op: Op, (outcome, v1, v2): Answer) {
        let (a, b, c) = op.args;
        let fields = [
            ("op", format!("\"{}\"", op.op)),
            ("who", int(op.who)),
            ("a", int(a)),
            ("b", int(b)),
            ("c", int(c)),
            ("outcome", format!("\"{outcome}\"")),
            ("v1", int(v1)),
            ("v2", int(v2)),
        ];
        let fields: Vec<String> = (fields.iter())
            .map(|(name, value)| format!("\"{name}\": {value}"))
            .collect();
        let index = self.states.len();
        self.states.push(format!(
            "    {{ \"#meta\": {{ \"index\": {index} }}, {} }}",
            fields.join(", ")
        ));
    }

    fn render(&self) -> String {
        format!(
            "{{\n  \"#meta\": {{ \"format\": \"ITF\" }},\n  \"vars\": [\"trace\"],\n  \"states\": [\n{}\n  ]\n}}\n",
            self.states.join(",\n")
        )
    }
}

/// The model's policy codes: immediate, debounce, leading and trailing
/// throttle, each window 1 s.
fn pace(code: i64) -> Pace {
    let window = TickSpan::new(1_000_000).unwrap();
    match code {
        0 => Pace::immediate(),
        1 => Pace::debounce(window),
        2 => Pace::throttle(window, true),
        _ => Pace::throttle(window, false),
    }
}

/// One poll: whether it delivered a frame, the row count of the page the
/// frames built, and how many times the live page has evaluated.
fn poll<P, Q: WorthQuery>(live: &mut Held<P, Q>) -> Answer {
    let seen = live.poll();
    let evaluations = i64::try_from(live.stats().evaluations).unwrap();
    match seen {
        Seen::Rows(rows) => ("changed", i64::try_from(rows).unwrap(), evaluations),
        Seen::Pending => ("pending", 0, evaluations),
        Seen::Quiet => ("quiet", 0, evaluations),
    }
}

fn int(value: i64) -> String {
    format!("{{ \"#bigint\": \"{value}\" }}")
}

fn flag(value: bool) -> i64 {
    i64::from(value)
}

pub(super) fn same_as_committed(name: &str, committed: &str, produced: &str) {
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        let path = format!(
            "{}/../../proofs/quint/host/{name}",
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
