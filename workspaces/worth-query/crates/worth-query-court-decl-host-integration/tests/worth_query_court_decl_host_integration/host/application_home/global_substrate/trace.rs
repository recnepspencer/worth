//! Optional ITF export projects whether each key holds its designated test value.
use serde_json::{json, Value};
use std::path::PathBuf;
use worth_query_host::{ExpectedSubstrateRev, SubstrateSeq};

use super::world::{settings, Reader, WRITTEN};

#[derive(Clone, Copy)]
pub(super) enum Branch {
    Main = 0,
    Existing = 1,
    Sandbox = 2,
}

#[derive(Clone, Copy)]
enum Actor {
    Granted = 0,
    BranchOnly = 1,
}

pub(super) enum Refusal {
    Stale(ExpectedSubstrateRev),
    Unauthorized(Option<ExpectedSubstrateRev>),
    Sandbox,
}

pub(super) struct Trace {
    output: Option<PathBuf>,
    initial: SubstrateSeq,
    states: Vec<Value>,
}

impl Trace {
    pub(super) fn memory(memory: bool, name: &str, initial: ExpectedSubstrateRev) -> Self {
        let output = memory
            .then(|| std::env::var_os("WORTH_GLOBAL_SUBSTRATE_ITF"))
            .flatten()
            .map(|directory| PathBuf::from(directory).join(format!("{name}.itf.json")));
        Self {
            output,
            initial: initial.sequence(),
            states: vec![json!({"#meta": {"index": 0}})],
        }
    }

    pub(super) fn committed(
        &mut self,
        branch: Branch,
        key: usize,
        expected: Option<ExpectedSubstrateRev>,
        sequence: SubstrateSeq,
    ) {
        let expected = self.expected_offset(expected);
        self.push(json!({
            "op": "write", "branch": branch as u8, "actor": Actor::Granted as u8,
            "key": key, "expected": expected, "outcome": "committed",
            "revision": self.relative(sequence), "row0": -1, "row1": -1
        }));
    }

    pub(super) fn snapshot(&mut self, branch: Branch, snapshot: &Reader<'_, '_>) {
        self.observed(
            json!({
                "op": "snapshot", "branch": branch as u8, "actor": Actor::Granted as u8,
                "key": 0, "expected": -1, "outcome": "observed",
            }),
            snapshot,
        );
    }

    pub(super) fn branch_grant(&mut self, snapshot: &Reader<'_, '_>) {
        self.observed(json!({
            "op": "branchGrant", "branch": Branch::Existing as u8, "actor": Actor::BranchOnly as u8,
            "key": 0, "expected": -1, "outcome": "granted",
        }), snapshot);
    }

    pub(super) fn refused(&mut self, refusal: Refusal, key: usize, snapshot: &Reader<'_, '_>) {
        let (branch, actor, expected, outcome) = match refusal {
            Refusal::Stale(rev) => (Branch::Main, Actor::Granted, Some(rev), "stale"),
            Refusal::Unauthorized(rev) => {
                (Branch::Existing, Actor::BranchOnly, rev, "unauthorized")
            }
            Refusal::Sandbox => (Branch::Sandbox, Actor::Granted, None, "sandbox"),
        };
        self.observed(
            json!({
                "op": "write", "branch": branch as u8, "actor": actor as u8, "key": key,
                "expected": self.expected_offset(expected), "outcome": outcome,
            }),
            snapshot,
        );
    }

    fn observed(&mut self, mut state: Value, snapshot: &Reader<'_, '_>) {
        if self.output.is_some() {
            let [left, right] = settings(snapshot);
            state["revision"] = json!(self.relative(snapshot.rev().sequence()));
            state["row0"] = json!(u8::from(left == WRITTEN[0]));
            state["row1"] = json!(u8::from(right == WRITTEN[1]));
            self.push(state);
        }
    }

    fn push(&mut self, mut state: Value) {
        if self.output.is_some() {
            state["#meta"] = json!({"index": self.states.len()});
            self.states.push(state);
        }
    }

    fn relative(&self, sequence: SubstrateSeq) -> u64 {
        sequence.position() - self.initial.position()
    }

    fn expected_offset(&self, expected: Option<ExpectedSubstrateRev>) -> Value {
        expected.map_or_else(|| json!(-1), |rev| json!(self.relative(rev.sequence())))
    }

    pub(super) fn finish(self) {
        if let Some(output) = self.output {
            std::fs::create_dir_all(output.parent().unwrap()).unwrap();
            let trace = json!({"#meta": {"format": "ITF"}, "states": self.states});
            std::fs::write(output, serde_json::to_vec_pretty(&trace).unwrap()).unwrap();
        }
    }
}
