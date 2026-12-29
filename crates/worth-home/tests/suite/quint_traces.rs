//! Conformance with the relational and whole-system Quint models.
//! Fixed scripts drive a real home. Its ITF traces must equal the
//! files committed under `proofs/quint/`, which `run_quint.py
//! trace` replays through their trace modules. Set
//! `WORTH_BLESS_TRACES=1` to rewrite them after an intended change.

mod authority_expiry;
mod column_spill;
mod declaration_binding;
mod effect_custody;
mod effects;
mod group_draft;
mod group_floor;
mod groups;
mod history_heads;
mod incarnation_wire;
mod publication_time;

use worth_home::{CommitOutcome, Dispatch, EffectDriver, ForkNote, Home, MergeOptions, Probe};
use worth_id::{BranchId, EntityId};
use worth_relational::{
    ConflictReason, DriverOutcome, DurabilityPolicy, EffectIntent, EffectPayload, EffectState,
    Error, ReconcileOutcome, Tx, MAIN,
};
use worth_value::{InlineBytes, Value};

use super::fixture::{home, label, labelled, LABEL};

const SEMANTIC_GIT: &str =
    include_str!("../../../../proofs/quint/conformance/semantic_git.itf.json");
const WORKSPACE_UNDO: &str =
    include_str!("../../../../proofs/quint/conformance/workspace_undo.itf.json");

pub(super) fn int(value: i64) -> String {
    format!("{{ \"#bigint\": \"{value}\" }}")
}

pub(super) fn string(value: &str) -> String {
    format!("\"{value}\"")
}

/// An ITF trace of flat record states, one line per state.
pub(super) fn itf(states: &[Vec<(&str, String)>]) -> String {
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
    format!(
        "{{\n  \"#meta\": {{ \"format\": \"ITF\" }},\n  \"vars\": [\"trace\"],\n  \"states\": [\n{}\n  ]\n}}\n",
        lines.join(",\n")
    )
}

pub(super) fn same_as_committed(name: &str, committed: &str, produced: &str) {
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        let path = format!("{}/../../proofs/quint/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::write(path, produced).expect("bless trace");
        return;
    }
    assert_eq!(
        produced, committed,
        "{name} no longer matches production; replay it through the model and bless"
    );
}

fn counter(tx: &mut Tx, key: EntityId) -> i64 {
    match tx.get(key, LABEL).unwrap().as_deref() {
        Some([_, Value::Int(value)]) => *value,
        other => panic!("a counter, not {other:?}"),
    }
}

/// Reads `key`'s counter and writes it incremented.
fn increment(tx: &mut Tx, key: EntityId) -> Result<(), Error> {
    let value = counter(tx, key);
    let name = match tx.get(key, LABEL)?.as_deref() {
        Some([name, _]) => name.clone(),
        _ => return Err(Error::Schema("a counter")),
    };
    tx.put(key, LABEL, vec![name, Value::Int(value + 1)])
}

fn outcome(committed: CommitOutcome) -> &'static str {
    match committed {
        CommitOutcome::Committed(_) => "ok",
        CommitOutcome::ProvenNoEffect(Error::Conflict(
            ConflictReason::ReadSetChanged | ConflictReason::WriteWrite,
        )) => "stale",
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::Rewound)) => "rewound",
        other => panic!("the script expects no other outcome: {other:?}"),
    }
}

/// The semantic-git script: `(op, key, transaction)`.
const SCRIPT: [(&str, i64, i64); 22] = [
    ("prepare", 1, 1),
    ("act", 1, 0),
    ("commit", 0, 1),
    ("prepare", 2, 1),
    ("act", 1, 0),
    ("commit", 0, 1),
    ("prepare", 2, 2),
    ("act", 1, 0),
    ("undo", 0, 0),
    ("commit", 0, 2),
    ("redo", 0, 0),
    ("fork", 0, 0),
    ("fact", 2, 0),
    ("act", 1, 0),
    ("merge", 0, 0),
    ("fork", 0, 0),
    ("fact", 1, 0),
    ("fact", 1, 0),
    ("act", 1, 0),
    ("merge", 0, 0),
    ("undo", 0, 0),
    ("merge", 0, 0),
];

struct Git {
    home: Home,
    keys: [EntityId; 2],
    prepared: [Option<Tx>; 2],
    fork: Option<BranchId>,
}

impl Git {
    fn values(&self, branch: BranchId) -> [i64; 2] {
        let mut tx = self.home.begin(branch, None).unwrap();
        self.keys.map(|key| counter(&mut tx, key))
    }

    fn run(&mut self, op: &str, key: i64, t: i64) -> &'static str {
        let key = self.keys[(key.max(1) - 1) as usize];
        let slot = (t.max(1) - 1) as usize;
        match op {
            "act" => {
                self.home.act(MAIN, |tx| increment(tx, key)).unwrap();
                "ok"
            }
            "prepare" => {
                let mut tx = self.home.begin(MAIN, None).unwrap();
                increment(&mut tx, key).unwrap();
                self.prepared[slot] = Some(tx);
                "ok"
            }
            "commit" => outcome(self.home.commit(self.prepared[slot].take().unwrap())),
            "undo" => self
                .home
                .undo(&self.home.expected_head(MAIN).unwrap(), None)
                .map_or("none", |_| "ok"),
            "redo" => self
                .home
                .expected_head(MAIN)
                .and_then(|head| self.home.redo(&head, &head, None))
                .map_or("none", |_| "ok"),
            "fork" => {
                self.fork = Some(
                    self.home
                        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
                        .unwrap(),
                );
                "ok"
            }
            "fact" => {
                let fork = self.fork.unwrap();
                self.home.act(fork, |tx| increment(tx, key)).unwrap();
                "ok"
            }
            _ => match self.home.merge_branch(
                MAIN,
                self.fork.unwrap(),
                &MergeOptions::default(),
                None,
            ) {
                Ok(receipt) if receipt.changed() => "ok",
                Ok(_) => "none",
                Err(Error::MergeConflicts { .. }) => "conflict",
                Err(other) => panic!("the merge failed: {other}"),
            },
        }
    }

    fn state(&self, op: &str, key: i64, t: i64, outcome: &str) -> Vec<(&'static str, String)> {
        let [v1, v2] = self.values(MAIN);
        let [f1, f2] = self.fork.map_or([0, 0], |fork| self.values(fork));
        vec![
            ("op", string(op)),
            ("key", int(key)),
            ("tx", int(t)),
            ("outcome", string(outcome)),
            ("v1", int(v1)),
            ("v2", int(v2)),
            ("f1", int(f1)),
            ("f2", int(f2)),
        ]
    }
}

#[test]
fn semantic_git_history_matches_the_quint_trace() {
    let home = home();
    let keys = [labelled(&home, "k1", 0), labelled(&home, "k2", 0)];
    let mut git = Git {
        home,
        keys,
        prepared: [None, None],
        fork: None,
    };
    let mut states = vec![git.state("open", 0, 0, "none")];
    for (op, key, t) in SCRIPT {
        let done = git.run(op, key, t);
        states.push(git.state(op, key, t, done));
    }
    same_as_committed(
        "conformance/semantic_git.itf.json",
        SEMANTIC_GIT,
        &itf(&states),
    );
}

/// Completes everything it is sent.
struct Provider;

impl EffectDriver for Provider {
    fn dispatch(&self, _: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        DriverOutcome::Completed
    }

    fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
        ReconcileOutcome::Confirmed
    }
}

/// The workspace-undo script: `(op, undo group, enqueues an effect)`.
const UNDO_SCRIPT: [(&str, i64, bool); 16] = [
    ("commit", 1, true),
    ("commit", 1, false),
    ("commit", 2, true),
    ("undo", 0, false),
    ("redo", 0, false),
    ("undo", 0, false),
    ("undo", 0, false),
    ("drive", 0, false),
    ("redo", 0, false),
    ("redo", 0, false),
    ("drive", 0, false),
    ("undo", 0, false),
    ("commit", 1, true),
    ("undo", 0, false),
    ("redo", 0, false),
    ("redo", 0, false),
];

fn undo_state(
    home: &Home,
    made: &[EntityId],
    step: (&str, i64, bool),
    outcome: &str,
) -> Vec<(&'static str, String)> {
    let mut tx = home.begin(MAIN, None).unwrap();
    let depth = made
        .iter()
        .filter(|node| tx.exists(**node).unwrap())
        .count();
    let effects = home.effects().unwrap();
    let count = |wanted: fn(EffectState) -> bool| {
        int(effects
            .iter()
            .filter(|record| wanted(record.state()))
            .count() as i64)
    };
    vec![
        ("op", string(step.0)),
        ("group", int(step.1)),
        ("effect", step.2.to_string()),
        ("outcome", string(outcome)),
        ("depth", int(depth as i64)),
        ("pending", count(|state| state == EffectState::Pending)),
        ("sent", count(|state| state == EffectState::Completed)),
        ("cancelled", count(|state| state == EffectState::Cancelled)),
    ]
}

#[test]
fn workspace_undo_matches_the_quint_trace() {
    let home = home();
    let mut made = Vec::new();
    let mut states = vec![undo_state(&home, &made, ("open", 0, false), "none")];
    for step in UNDO_SCRIPT {
        let (op, group, effect) = step;
        let done = match op {
            "commit" => {
                let ordinal = made.len() as u64;
                let node = home
                    .act(MAIN, |tx| {
                        tx.set_undo_group(group as u64);
                        if effect {
                            tx.enqueue_effect(EffectIntent {
                                destination: 1,
                                operation: ordinal,
                                payload: EffectPayload::Inline(InlineBytes::from_array(&[1])),
                                max_sends: None,
                            });
                        }
                        Ok(label(tx, &format!("c{ordinal}"), 0))
                    })
                    .unwrap()
                    .0;
                made.push(node);
                "ok"
            }
            "undo" => match home.undo(&home.expected_head(MAIN).unwrap(), None) {
                Ok(_) => "ok",
                Err(Error::NothingToUndo) => "none",
                Err(Error::EffectAlreadySent { .. }) => "sent",
                Err(other) => panic!("the undo failed: {other}"),
            },
            "redo" => home
                .expected_head(MAIN)
                .and_then(|head| home.redo(&head, &head, None))
                .map_or("none", |_| "ok"),
            _ => {
                home.drive_effects(&Provider, 16).unwrap();
                "ok"
            }
        };
        states.push(undo_state(&home, &made, step, done));
    }
    same_as_committed(
        "conformance/workspace_undo.itf.json",
        WORKSPACE_UNDO,
        &itf(&states),
    );
}

mod scope_move;

#[test]
fn gesture_recovery_preserves_the_durable_heads_across_repeated_crashes() {
    use super::fixture::{clock, open, schema};
    use worth_store::RamDisk;

    const TRACE: &str =
        include_str!("../../../../proofs/quint/conformance/gesture_recovery.itf.json");
    let (disk, clock) = (RamDisk::new(), clock());
    let mut home = open(&disk, schema(), &clock);
    let row = labelled(&home, "part", 0);
    let mut states = Vec::new();
    let mut observe = |home: &Home, op, fork: Option<BranchId>| {
        let read = |branch| counter(&mut home.begin(branch, None).unwrap(), row);
        let preview = home.branch(MAIN).unwrap().gesture().map_or(-1, read);
        states.push(vec![
            ("op", string(op)),
            ("parent", int(read(MAIN))),
            ("other", int(fork.map_or(-1, read))),
            ("preview", int(preview)),
            (
                "holders",
                int(home.census().unwrap().workspace_gestures as i64),
            ),
        ]);
    };
    observe(&home, "open", None);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    observe(&home, "fork", Some(fork));
    for flush in ["commit", "checkpoint"] {
        let gesture = home.begin_gesture(MAIN, None).unwrap();
        observe(&home, "beginGesture", Some(fork));
        home.act(gesture, |tx| increment(tx, row)).unwrap();
        observe(&home, "drag", Some(fork));
        if flush == "commit" {
            home.act(fork, |tx| increment(tx, row)).unwrap();
        } else {
            home.checkpoint().unwrap();
        }
        observe(&home, flush, Some(fork));
        drop(home);
        disk.crash();
        home = open(&disk, schema(), &clock);
        observe(&home, "crash", Some(fork));
        assert!(home.branch(gesture).is_err());
    }
    drop(home);
    disk.crash();
    observe(&open(&disk, schema(), &clock), "crash", Some(fork));
    same_as_committed(
        "conformance/gesture_recovery.itf.json",
        TRACE,
        &itf(&states),
    );
}
