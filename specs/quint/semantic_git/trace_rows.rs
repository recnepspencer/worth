//! SemanticGitTrace ITF rows shared by the courts that own the runtime calls.
use std::collections::BTreeMap;
use std::fmt::Write as _;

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

impl Took {
    pub(crate) fn edit(branch: &'static str, change: &'static str, value: i64) -> Self {
        Self {
            took: "Edit",
            branch,
            change,
            value,
            ..Self::default()
        }
    }
}

/// What the Home answered and then held. An empty reply or map observes nothing.
#[derive(Default)]
pub(crate) struct Held {
    pub reply: &'static str,
    pub a: BTreeMap<&'static str, i64>,
    pub b: BTreeMap<&'static str, i64>,
    pub counter: BTreeMap<&'static str, i64>,
    pub leases: BTreeMap<u64, &'static str>,
    pub sample: i64,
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

pub(crate) fn row(took: Took, held: &Held) -> String {
    let number = |value: &i64| value.to_string();
    format!(
        "{{\"took\":\"{}\",\"branch\":\"{}\",\"other\":\"{}\",\"who\":\"{}\",\"id\":{},\
         \"value\":{},\"change\":\"{}\",\"reply\":\"{}\",\"a\":{},\"b\":{},\"counter\":{},\
         \"leases\":{},\"sample\":{}}}",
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
        held.sample,
    )
}

pub(crate) fn only(took: &'static str) -> Took {
    Took {
        took,
        ..Took::default()
    }
}

/// Append one settled request and its logical WAL and seal markers.
pub(crate) fn settled(rows: &mut Vec<String>, took: Took, wall: i64, held: &Held) {
    rows.push(row(took, &Held::default()));
    rows.push(row(only("Flush"), &Held::default()));
    rows.push(row(
        Took {
            took: "Seal",
            value: wall,
            ..Took::default()
        },
        held,
    ));
}

pub(crate) fn write(name: &str, states: &[&str]) {
    let Some(dir) = std::env::var_os("WORTH_DST_TRACE_DIR") else {
        return;
    };
    let itf = format!(
        "{{\"#meta\":{{\"format\":\"ITF\"}},\"vars\":[\"took\",\"branch\",\"other\",\"who\",\"id\",\"value\",\"change\",\"reply\",\"a\",\"b\",\"counter\",\"leases\",\"sample\"],\"states\":[\n{}\n]}}\n",
        states.join(",\n")
    );
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("the trace directory");
    std::fs::write(dir.join(format!("semantic_git_{name}.itf.json")), itf)
        .expect("the trace is written");
}
