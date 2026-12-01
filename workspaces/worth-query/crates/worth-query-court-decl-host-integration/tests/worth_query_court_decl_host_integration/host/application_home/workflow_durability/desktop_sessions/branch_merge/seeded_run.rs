//! Seeded runs of two branches against a reference model, each a trace of the model
//! in specs/quint/workflow_merge.
//!
//! With `WORTH_DST_TRACE_DIR=<dir>` each run is written to
//! `<dir>/workflow_merge_<seed>.itf.json`, which `tools/quint/run_quint.py trace`
//! replays through `WorkflowMergeTrace.qnt`.
use std::collections::{BTreeMap, BTreeSet};

use worth_dst::{DstRunner, Seed, Spec};

use super::*;

mod reference_model;

use reference_model::{Conflict, Merge, Model, COMMITS, ECO, MAIN};

const NAMES: [&str; 2] = ["main", "eco"];
/// The field's two values. The first is the one it is seeded with.
const RETENTIONS: [u64; 2] = [7, 9];
const STEPS: usize = 14;

#[derive(Clone, Copy, Debug)]
enum Action {
    Fork,
    Enroll(usize),
    Propose(usize, u64),
    /// Propose, assess and approve, as two stages of the model.
    Approve(usize, u64),
    Edit(usize),
    Merge {
        into: usize,
        from: usize,
    },
    Reopen,
}

/// What the model allows next.
fn enabled(model: &Model) -> Vec<Action> {
    let branches: &[usize] = if model.cut { &[MAIN, ECO] } else { &[MAIN] };
    let mut actions = vec![Action::Reopen];
    if model.cut {
        actions.extend([(MAIN, ECO), (ECO, MAIN)].map(|(into, from)| Action::Merge { into, from }));
    } else {
        actions.push(Action::Fork);
    }
    // A merge and an approval are two commits' room of the model's bound.
    if model.clock + 2 >= COMMITS {
        return actions;
    }
    for branch in branches.iter().copied() {
        actions.push(Action::Edit(branch));
        if model.tips[branch].instances.is_empty() {
            actions.push(Action::Enroll(branch));
        }
        for id in model.running(branch, 1) {
            actions.extend([Action::Propose(branch, id), Action::Approve(branch, id)]);
        }
    }
    actions
}

/// A Home the model is compared with, and the trace of it.
struct Run {
    lane: Lane,
    model: Model,
    enrolled: BTreeMap<u64, Enrolled>,
    key: u64,
    states: Vec<String>,
}

impl Run {
    fn branch(&self, of: usize) -> Branch {
        match of {
            MAIN => self.lane.main(),
            _ => self.lane.branch("eco"),
        }
    }

    fn key(&mut self) -> u64 {
        self.key += 100;
        self.key
    }

    fn running(&self, branch: usize, id: u64) -> Enrolled {
        self.lane
            .running_on(self.branch(branch), &self.enrolled[&id])
    }

    fn take(mut self, action: Action) -> Self {
        let key = self.key();
        match action {
            Action::Fork => {
                self.lane.cut("eco");
                self.model.fork();
                self.record("Fork", MAIN, 0, &[]);
            }
            Action::Enroll(branch) => {
                let enrolled = self.lane.enroll(self.branch(branch), key);
                let id = self.model.enroll(branch);
                self.enrolled.insert(id, enrolled);
                self.record("Enroll", branch, id, &[]);
            }
            Action::Propose(branch, id) => {
                self.lane.propose(&self.running(branch, id), key);
                self.model.advance(branch, id);
                self.record("AdvanceStage", branch, id, &[]);
            }
            Action::Approve(branch, id) => {
                self.lane.approve(&self.running(branch, id), key);
                self.model.advance(branch, id);
                self.push("AdvanceStage", branch, id, &[]);
                self.model.approve(branch, id);
                self.record("ApproveWithEvidence", branch, id, &[]);
            }
            Action::Edit(branch) => {
                self.model.edit(branch);
                let value = RETENTIONS[self.model.tips[branch].value as usize];
                self.lane.set_retention(self.branch(branch), value, key);
                self.record("EditDependedField", branch, 0, &[]);
            }
            Action::Merge { into, from } => self.merge(into, from),
            Action::Reopen => {
                // A reference to a running instance is of one opening.
                self.lane = self.lane.reopened();
                self.record("CrashAndReopen", MAIN, 0, &[]);
            }
        }
        self
    }

    fn merge(&mut self, into: usize, from: usize) {
        let before = self.model.clone();
        let expected = self.model.merge(into, from);
        let merged = self.lane.merge(self.branch(into), self.branch(from));
        match merged.expect("the merge is decided") {
            MergeOutcome::AlreadyCurrent => {
                assert_eq!(expected, Merge::AlreadyCurrent);
                self.record("AlreadyCurrent", into, 0, &[]);
            }
            MergeOutcome::Conflicted(preview) => {
                let named =
                    |conflict: &worth_query_host::facade::branches::MergeConflict| match conflict
                        .kind()
                    {
                        ConflictKind::WorkflowDiverged => Conflict::Diverged,
                        ConflictKind::WorkflowEvidenceStale => Conflict::Stale,
                        other => panic!("a conflict no model names: {other:?}"),
                    };
                let conflicts: BTreeSet<_> = preview.conflicts().iter().map(named).collect();
                assert_eq!(expected, Merge::Conflicted(conflicts.clone()));
                let conflicts: Vec<_> = conflicts.into_iter().collect();
                self.record("Conflicted", into, 0, &conflicts);
            }
            MergeOutcome::Merged { .. } => {
                assert_eq!(expected, Merge::Merged);
                let after = std::mem::replace(&mut self.model, before);
                self.push("PrepareMerge", into, 0, &[]);
                self.model = after;
                self.record("PublishMerge", into, 0, &[]);
            }
        }
    }

    /// Compare the Home with the model, and trace the step that led there.
    fn record(&mut self, took: &str, branch: usize, id: u64, conflicts: &[Conflict]) {
        for of in if self.model.cut {
            vec![MAIN, ECO]
        } else {
            vec![MAIN]
        } {
            let branch = self.branch(of);
            let tip = &self.model.tips[of];
            let value = document::readback::read_retention(self.lane.home.primary_graph(), branch);
            assert_eq!(value, RETENTIONS[tip.value as usize], "after {took}");
            for (id, instance) in &tip.instances {
                let held = self.lane.frontier(branch, &self.enrolled[id].original);
                let ran = match held.history {
                    0 => 1,
                    1 => 2,
                    _ => 3,
                };
                assert_eq!(ran, instance.steps.len(), "{} after {took}", NAMES[of]);
            }
        }
        self.push(took, branch, id, conflicts);
    }

    fn push(&mut self, took: &str, branch: usize, id: u64, conflicts: &[Conflict]) {
        let conflicts = conflicts.iter().map(|conflict| match conflict {
            Conflict::Diverged => "\"diverged\"",
            Conflict::Stale => "\"stale\"",
        });
        let conflicts = conflicts.collect::<Vec<_>>().join(",");
        let each = |of: &dyn Fn(usize) -> String| {
            let named = |at: usize| format!("[\"{}\",{}]", NAMES[at], of(at));
            [MAIN, ECO].map(named).join(",")
        };
        let values = each(&|at| self.model.tips[at].value.to_string());
        let steps = each(&|at| {
            let of = |(id, held): (&u64, &reference_model::Instance)| {
                format!("[{id},{}]", held.steps.len())
            };
            let steps: Vec<_> = self.model.tips[at].instances.iter().map(of).collect();
            format!("{{\"#map\":[{}]}}", steps.join(","))
        });
        let value = self.model.tips[branch].value;
        self.states.push(format!(
            "{{\"took\":\"{took}\",\"branch\":\"{}\",\"other\":\"{}\",\"id\":{id},\
             \"value\":{value},\"conflicts\":{{\"#set\":[{conflicts}]}},\
             \"values\":{{\"#map\":[{values}]}},\"steps\":{{\"#map\":[{steps}]}}}}",
            NAMES[branch],
            NAMES[1 - branch],
        ));
    }
}

/// One run, and the actions and conflicts it reached.
fn run(seed: u64, location: Location) -> BTreeSet<String> {
    let mut run = Run {
        lane: Lane::open(location),
        model: Model::new(),
        enrolled: BTreeMap::new(),
        key: 60_000,
        states: Vec::new(),
    };
    run.push("init", MAIN, 0, &[]);
    let mut run = Some(run);
    DstRunner::run(&Spec::new(Seed::new(seed), 0, 1), |_, runner| {
        for _ in 0..STEPS {
            let mut now = run.take().expect("the run is between steps");
            let action = runner.rng().pick(&enabled(&now.model));
            if now.model.clock + 1 < COMMITS {
                now = now.take(action);
            }
            run = Some(now);
        }
        Ok::<_, std::io::Error>(())
    })
    .expect("the run is recorded");
    let run = run.expect("the run is between steps");
    let field = |state: &String, key: &str| {
        let at = state.find(key).expect("every state has the field") + key.len();
        state[at..]
            .split(['"', ']'])
            .next()
            .unwrap_or_default()
            .to_owned()
    };
    let reached = run.states.iter().flat_map(|state| {
        let conflicts = state.split("\"#set\":[").nth(1).unwrap_or_default();
        let conflicts = conflicts.split(']').next().unwrap_or_default().to_owned();
        [field(state, "\"took\":\""), conflicts]
    });
    let reached = reached.collect();
    if let Some(dir) = std::env::var_os("WORTH_DST_TRACE_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let trace = format!(
            "{{\"#meta\":{{\"format\":\"ITF\"}},\"vars\":[\"took\",\"branch\",\"other\",\"id\",\
             \"value\",\"conflicts\",\"values\",\"steps\"],\"states\":[\n{}\n]}}\n",
            run.states.join(",\n")
        );
        std::fs::write(dir.join(format!("workflow_merge_{seed}.itf.json")), trace).unwrap();
    }
    run.lane.close();
    reached
}

#[test]
fn seeded_runs_of_two_branches_do_what_the_model_does() {
    let mut reached = BTreeSet::new();
    for seed in 1..=4 {
        let location = match seed % 2 {
            0 => Location::MemoryOnly,
            _ => Location::Directory(super::super::super::super::fixture::location()),
        };
        reached.extend(run(seed, location));
    }
    for expected in [
        "Fork",
        "Enroll",
        "AdvanceStage",
        "ApproveWithEvidence",
        "EditDependedField",
        "PublishMerge",
        "AlreadyCurrent",
        "CrashAndReopen",
        "\"diverged\"",
        "\"stale\"",
    ] {
        assert!(
            reached.contains(expected),
            "{expected} is reached: {reached:?}"
        );
    }
}
