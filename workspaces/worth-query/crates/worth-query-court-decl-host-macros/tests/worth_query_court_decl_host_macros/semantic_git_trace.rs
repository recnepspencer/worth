//! Seeded `worth-dst` runs of a real Home, each a trace of
//! specs/quint/semantic_git/SemanticGitTrace.qnt.
//!
//! A request the Home answered is three states of the model: the request, the WAL
//! barrier, and the seal that delivers its reply. A Directory Home closed and
//! opened again is a crash whose recovery drops nothing in flight, then reopen.
//!
//! With `WORTH_DST_TRACE_DIR=<dir>` each run is written to
//! `<dir>/semantic_git_<name>.itf.json`, which
//! `tools/quint/run_quint.py trace specs/quint/semantic_git/SemanticGitTrace.qnt`
//! replays.
use std::collections::BTreeMap;
use std::fmt::Write as _;

use worth_dst::{DstRunner, Seed, Spec};

/// One action of the model and its arguments.
#[derive(Clone, Copy, Default)]
pub(crate) struct Took {
    pub took: &'static str,
    pub branch: &'static str,
    pub other: &'static str,
    pub who: &'static str,
    pub id: u64,
    pub value: i64,
    pub change: &'static str,
}

/// What the Home answered and then held. An empty reply or map observes nothing.
#[derive(Default)]
pub(crate) struct Held {
    pub reply: &'static str,
    pub a: BTreeMap<&'static str, i64>,
    pub b: BTreeMap<&'static str, i64>,
    pub counter: BTreeMap<&'static str, i64>,
    pub leases: BTreeMap<u64, &'static str>,
}

impl Held {
    pub fn reply(reply: &'static str) -> Self {
        Self {
            reply,
            ..Self::default()
        }
    }
}

fn map<K: std::fmt::Display, V>(entries: &BTreeMap<K, V>, value: impl Fn(&V) -> String) -> String {
    let mut text = String::from("{\"#map\":[");
    for (index, (key, held)) in entries.iter().enumerate() {
        let comma = if index == 0 { "" } else { "," };
        write!(text, "{comma}[\"{key}\",{}]", value(held)).unwrap();
    }
    text.push_str("]}");
    text
}

/// A lease map keys forks by number, not by name.
fn leases(entries: &BTreeMap<u64, &'static str>) -> String {
    let rows: Vec<_> = entries
        .iter()
        .map(|(fork, lease)| format!("[{fork},\"{lease}\"]"))
        .collect();
    format!("{{\"#map\":[{}]}}", rows.join(","))
}

fn state(runner: &mut DstRunner, took: Took, held: &Held) {
    let number = |value: &i64| value.to_string();
    let row = format!(
        "{{\"took\":\"{}\",\"branch\":\"{}\",\"other\":\"{}\",\"who\":\"{}\",\"id\":{},\
         \"value\":{},\"change\":\"{}\",\"reply\":\"{}\",\"a\":{},\"b\":{},\"counter\":{},\
         \"leases\":{}}}",
        took.took,
        took.branch,
        took.other,
        took.who,
        took.id,
        took.value,
        took.change,
        held.reply,
        map(&held.a, number),
        map(&held.b, number),
        map(&held.counter, number),
        leases(&held.leases),
    );
    runner
        .trace()
        .push_json(&row)
        .expect("a trace state is one JSON object");
}

fn only(took: &'static str) -> Took {
    Took {
        took,
        ..Took::default()
    }
}

/// A request the Home answered: what it asked, and what the seal delivered.
pub(crate) fn answered(runner: &mut DstRunner, took: Took, held: Held) {
    state(runner, took, &Held::default());
    state(runner, only("Flush"), &Held::default());
    state(runner, only("Seal"), &held);
}

/// A step that commits nothing, such as a reader opening or closing.
pub(crate) fn volatile(runner: &mut DstRunner, took: Took) {
    state(runner, took, &Held::default());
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
    let Some(dir) = std::env::var_os("WORTH_DST_TRACE_DIR") else {
        return;
    };
    let rows = String::from_utf8(trace.as_bytes().to_vec()).expect("a trace is text");
    let states: Vec<_> = rows.lines().collect();
    let itf = format!(
        "{{\"#meta\":{{\"format\":\"ITF\"}},\"vars\":[\"took\",\"branch\",\"other\",\"who\",\
         \"id\",\"value\",\"change\",\"reply\",\"a\",\"b\",\"counter\",\"leases\"],\
         \"states\":[\n{}\n]}}\n",
        states.join(",\n")
    );
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("the trace directory");
    std::fs::write(dir.join(format!("semantic_git_{name}.itf.json")), itf)
        .expect("the trace is written");
}
