//! Seeded `worth-dst` runs of a real Home, replayed by SemanticGitTrace.qnt.
//! Flush and Seal are logical markers recorded after the Home call returns.
//! Reopen records a clean Directory close and open with no request in flight.
use worth_dst::{DstRunner, Seed, Spec};

#[path = "../../../../../../specs/quint/semantic_git/trace_rows.rs"]
mod trace_rows;
use trace_rows::row;
pub(crate) use trace_rows::{only, Held, Took};

fn state(runner: &mut DstRunner, took: Took, held: &Held) {
    runner
        .trace()
        .push_json(&row(took, held))
        .expect("a trace state is one JSON object");
}

/// A request the Home answered: what it asked, and what the seal delivered.
pub(crate) fn answered(runner: &mut DstRunner, took: Took, held: Held) {
    let mut rows = Vec::new();
    trace_rows::settled(&mut rows, took, 0, &held);
    for row in rows {
        runner
            .trace()
            .push_json(&row)
            .expect("a trace state is one JSON object");
    }
}

/// A step that commits nothing, such as a reader opening or closing.
pub(crate) fn volatile(runner: &mut DstRunner, took: Took) {
    state(runner, took, &Held::default());
}

/// A read or transport action with an immediate observation.
pub(crate) fn observed(runner: &mut DstRunner, took: Took, held: Held) {
    state(runner, took, &held);
}

/// A Directory Home closed with nothing in flight and opened again.
pub(crate) fn reopened(runner: &mut DstRunner, held: Held) {
    for took in ["Crash", "BeginRecover", "ResolveDropped"] {
        state(runner, only(took), &Held::default());
    }
    state(runner, only("Reopen"), &held);
}

/// Run `scenario` under `seed`, and write its trace where the environment asks.
pub(crate) fn run(name: &str, seed: u64, scenario: impl FnOnce(&mut DstRunner)) {
    let mut scenario = Some(scenario);
    let trace = DstRunner::run(&Spec::new(Seed::new(seed), 0, 1), |_, runner| {
        state(runner, only("init"), &Held::default());
        scenario.take().expect("one step")(runner);
        Ok::<_, std::io::Error>(())
    })
    .expect("the run is recorded");
    let rows = std::str::from_utf8(trace.as_bytes()).expect("a trace is text");
    trace_rows::write(name, &rows.lines().collect::<Vec<_>>());
}
