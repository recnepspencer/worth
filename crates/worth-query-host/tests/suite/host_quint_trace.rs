//! Conformance with the Quint model `proofs/quint/host/`: real homes are
//! driven through two fixed scripts, a relation-bound Drive (grants,
//! revocations, grant windows, relation moves, the memo, live aggregates,
//! pins, a watch and a revocation whose commit outcome is unknown, settled
//! by reopen) and a plain Ops home (keyed runs, retirement and the effect
//! ledger, watches under all four policies, and schedules on two branches).
//! Each ITF trace must equal the file committed beside the model, which
//! `run_quint.py trace` replays through `HostSessionTrace`. Set
//! `WORTH_BLESS_TRACES=1` to rewrite them after an intended change.

mod drive;
mod ops;
mod scripts;

use worth_query_decl::WorthQuery;
use worth_query_host::{QueryWatch, TickSpan, WatchDelivery, WatchPolicy};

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
fn policy(code: i64) -> WatchPolicy {
    let window = TickSpan::new(1_000_000).unwrap();
    match code {
        0 => WatchPolicy::immediate(),
        1 => WatchPolicy::debounce(window),
        2 => WatchPolicy::throttle(window, true),
        _ => WatchPolicy::throttle(window, false),
    }
}

/// One poll: what it delivered, the page's row count, and how many times
/// the watch has evaluated.
fn poll<P, Q: WorthQuery>(watch: &mut QueryWatch<P, Q>) -> Answer {
    let delivery = watch.poll().unwrap();
    let evaluations = i64::try_from(watch.evaluations()).unwrap();
    match delivery {
        WatchDelivery::Changed(page) => {
            let rows = i64::try_from(page.rows().len()).unwrap();
            ("changed", rows, evaluations)
        }
        WatchDelivery::Pending { .. } => ("pending", 0, evaluations),
        WatchDelivery::Quiet => ("quiet", 0, evaluations),
    }
}

fn int(value: i64) -> String {
    format!("{{ \"#bigint\": \"{value}\" }}")
}

fn flag(value: bool) -> i64 {
    i64::from(value)
}

fn same_as_committed(name: &str, committed: &str, produced: &str) {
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
