//! Record the reviewed target, the observed probe hits, and the returned head.
use super::*;
use serde_json::{json, Value};

pub(super) struct Trace {
    directory: std::path::PathBuf,
    trial: Value,
    before_depth: u64,
    before_output: u64,
}

impl Trace {
    pub(super) fn start(
        session: &Session<'_>,
        side: &Session<'_>,
        basis: &str,
        probe: u64,
    ) -> Option<Self> {
        let directory = std::env::var_os("WORTH_DST_TRACE_DIR")?.into();
        let before = part(session, 2);
        let before_output = footprint(session, 2).unwrap();
        Some(Self {
            directory,
            before_depth: before.depth,
            before_output,
            trial: json!({
                "basis": basis, "probe": probe, "beforeWidth": before.width,
                "beforeDepth": before.depth, "beforeOutput": before_output,
                "candidateDepth": part(side, 2).depth,
            }),
        })
    }

    pub(super) fn finish(self, name: &str, session: &Session<'_>, commits: usize) {
        let hits = HITS.with_borrow(Clone::clone);
        let state = |took: &str, head_depth, head_output, commits| {
            let mut row = self.trial.clone();
            row["allowed"] = json!(name != "refusal");
            row["took"] = json!(took);
            row["hits"] = json!(hits);
            row["headDepth"] = json!(head_depth);
            row["headOutput"] = json!(head_output);
            row["commits"] = json!(commits);
            row
        };
        let trace = json!({
            "#meta": { "format": "ITF" },
            "vars": ["took", "basis", "beforeWidth", "beforeDepth", "beforeOutput",
                "candidateDepth", "probe", "allowed", "hits", "headDepth", "headOutput", "commits"],
            "states": [
                {"took": "Init"},
                state("Read", self.before_depth, self.before_output, 0),
                state("Return", part(session, 2).depth, footprint(session, 2).unwrap(), commits),
            ],
        });
        std::fs::create_dir_all(&self.directory).unwrap();
        std::fs::write(
            self.directory
                .join(format!("managed_index_settlement_{name}.itf.json")),
            trace.to_string(),
        )
        .unwrap();
    }
}
