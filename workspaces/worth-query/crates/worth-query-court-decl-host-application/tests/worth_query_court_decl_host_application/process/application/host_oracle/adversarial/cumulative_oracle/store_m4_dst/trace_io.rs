//! Exact NDJSON schema encoder and TLC trace validator for
//! `specs/tla/store_m4/StoreM4ScaleReclaimTrace.tla`.
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

pub(super) use super::trace_project::project_seeded_barriers_to_tlc_trace;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct TlaClaim {
    pub cells: &'static [u64],
    pub generation: [u64; 2],
}

/// Complete observed post-state record required on every NDJSON trace line.
#[derive(Clone, Debug)]
pub(super) struct M4TracePostState {
    pub durable_head: u64,
    pub checkpoint_epoch: u64,
    pub staged_checkpoint: u64,
    pub retained_floor: u64,
    pub pending_write: &'static str,
    pub crashed: bool,
    pub recovery_stage: &'static str,
    pub recovered_head: u64,
    pub branch_a_state: &'static str,
    pub branch_b_state: &'static str,
    pub head_a: &'static str,
    pub head_b: &'static str,
    pub prep_a: &'static str,
    pub prep_b: &'static str,
    pub frontier_seq: u64,
    pub pending_branch: &'static str,
    pub pin_state: &'static str,
    pub pinned_roots: BTreeSet<&'static str>,
    pub reader_loans: u64,
    pub child_pins: u64,
    pub pins_restored: bool,
    pub phase_base: &'static str,
    pub phase_gc: &'static str,
    pub phase_cand: &'static str,
    pub cov_base: &'static str,
    pub cov_gc: &'static str,
    pub cov_cand: &'static str,
    pub cell_state: [&'static str; 4],
    pub cell_gen: [[u64; 2]; 4],
    pub root_pub_gen: u64,
    pub fence_seq: u64,
    pub inflight: Vec<TlaClaim>,
    pub token_basis: &'static str,
    pub cursor_loan: &'static str,
    pub m4_rec: &'static str,
}

impl Default for M4TracePostState {
    fn default() -> Self {
        Self {
            durable_head: 0,
            checkpoint_epoch: 0,
            staged_checkpoint: 0,
            retained_floor: 0,
            pending_write: "none",
            crashed: false,
            recovery_stage: "none",
            recovered_head: 0,
            branch_a_state: "live",
            branch_b_state: "live",
            head_a: "base",
            head_b: "base",
            prep_a: "none",
            prep_b: "none",
            frontier_seq: 0,
            pending_branch: "none",
            pin_state: "None",
            pinned_roots: BTreeSet::new(),
            reader_loans: 0,
            child_pins: 0,
            pins_restored: true,
            phase_base: "none",
            phase_gc: "none",
            phase_cand: "none",
            cov_base: "live",
            cov_gc: "covered",
            cov_cand: "live",
            cell_state: ["live", "live", "live", "live"],
            cell_gen: [[0, 0], [0, 0], [0, 0], [0, 0]],
            root_pub_gen: 0,
            fence_seq: 0,
            inflight: Vec::new(),
            token_basis: "none",
            cursor_loan: "none",
            m4_rec: "none",
        }
    }
}

#[derive(Default)]
pub(super) struct M4TraceRecorder {
    rows: Vec<Value>,
}

impl M4TraceRecorder {
    pub(super) fn push(&mut self, action: &str, params: &[(&str, Value)], post: &M4TracePostState) {
        let pinned: Vec<&str> = post.pinned_roots.iter().copied().collect();
        let inflight: Vec<Value> = post
            .inflight
            .iter()
            .map(|c| json!({ "range": { "__set__": c.cells }, "gen": c.generation }))
            .collect();
        let mut obj = json!({
            "action": action,
            "postDurableHead": post.durable_head,
            "postCheckpointEpoch": post.checkpoint_epoch,
            "postStagedCheckpoint": post.staged_checkpoint,
            "postRetainedFloor": post.retained_floor,
            "postPendingWrite": post.pending_write,
            "postCrashed": post.crashed,
            "postRecoveryStage": post.recovery_stage,
            "postRecoveredHead": post.recovered_head,
            "postBranchState": { "A": post.branch_a_state, "B": post.branch_b_state },
            "postHead": { "A": post.head_a, "B": post.head_b },
            "postPrep": { "A": post.prep_a, "B": post.prep_b },
            "postFrontierSeq": post.frontier_seq,
            "postPendingBranch": post.pending_branch,
            "postPinState": post.pin_state,
            "postPinnedRoots": { "__set__": pinned },
            "postReaderLoans": post.reader_loans,
            "postChildPins": post.child_pins,
            "postPinsRestored": post.pins_restored,
            "postPhase": { "base": post.phase_base, "gc": post.phase_gc, "cand": post.phase_cand },
            "postCov": { "base": post.cov_base, "gc": post.cov_gc, "cand": post.cov_cand },
            "postCellState": post.cell_state,
            "postCellGen": post.cell_gen,
            "postRootPubGen": post.root_pub_gen,
            "postFenceSeq": post.fence_seq,
            "postInflight": { "__set__": inflight },
            "postTokenBasis": post.token_basis,
            "postCursorLoan": post.cursor_loan,
            "postM4Rec": post.m4_rec,
        });
        let map = obj.as_object_mut().expect("trace object");
        for (k, v) in params {
            map.insert((*k).to_owned(), v.clone());
        }
        self.rows.push(obj);
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn write_ndjson(&self, path: &Path) {
        let mut out = String::new();
        for row in &self.rows {
            out.push_str(&serde_json::to_string(row).expect("serialize M4 trace row"));
            out.push('\n');
        }
        std::fs::write(path, out)
            .unwrap_or_else(|e| panic!("write M4 trace {}: {e}", path.display()));
    }
}

pub(super) fn tlc_is_required() -> bool {
    std::env::var("WORTH_REQUIRE_TLC_TRACE")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

fn find_python() -> &'static str {
    if cfg!(windows) {
        "python"
    } else {
        "python3"
    }
}

pub(super) fn tlc_tools_available() -> bool {
    let root = super::repo_root();
    if !root.join("tools/tla/run_tlc.py").is_file() {
        return false;
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from);
    std::env::var_os("TLA2TOOLS_JAR").is_some_and(|p| Path::new(&p).is_file())
        || home
            .as_ref()
            .is_some_and(|h| h.join(".local/tools/tla/tla2tools.jar").is_file())
        || Path::new("/opt/homebrew/share/tla2tools.jar").is_file()
        || Path::new("/usr/local/share/tla2tools.jar").is_file()
}

/// Run `python tools/tla/run_tlc.py trace specs/tla/store_m4/StoreM4ScaleReclaimTrace.tla <path>`
/// and assert exit code equals `expected_code` (`0` for valid traces, `11` for rejected mutants).
pub(super) fn run_tlc_trace_check(trace_path: &Path, expected_code: i32, label: &str) {
    if !tlc_tools_available() {
        assert!(
            !tlc_is_required(),
            "WORTH_REQUIRE_TLC_TRACE=1 is set but tla2tools.jar / tools/tla/run_tlc.py is unavailable"
        );
        return;
    }
    let root = super::repo_root();
    let runner = root.join("tools/tla/run_tlc.py");
    let spec = root.join("specs/tla/store_m4/StoreM4ScaleReclaimTrace.tla");
    let tlc_tmp = tempfile::tempdir()
        .unwrap_or_else(|e| panic!("{label}: failed to create isolated TLC tempdir: {e}"));
    let output = Command::new(find_python())
        .current_dir(&root)
        .env("TMP", tlc_tmp.path())
        .env("TEMP", tlc_tmp.path())
        .env("TMPDIR", tlc_tmp.path())
        .arg(&runner)
        .arg("trace")
        .arg(&spec)
        .arg(trace_path)
        .output()
        .unwrap_or_else(|e| panic!("{label}: failed to invoke run_tlc.py: {e}"));
    let code = output.status.code().unwrap_or(-1);
    assert_eq!(
        code,
        expected_code,
        "{label}: TLC trace exit code {code} != expected {expected_code}\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

pub(super) type ExtentKey = (u64, u64, u64);

pub(super) fn ranges_overlap(a: ExtentKey, b: ExtentKey) -> bool {
    a.0 == b.0 && a.1 < b.1.saturating_add(b.2) && b.1 < a.1.saturating_add(a.2)
}

pub(super) fn cell_writable(s: &M4TracePostState, idx: usize) -> bool {
    matches!(s.cell_state[idx], "live" | "fresh")
}

pub(super) fn is_retained(s: &M4TracePostState) -> bool {
    s.head_a == s.token_basis
        || s.head_b == s.token_basis
        || (s.pin_state != "Expired" && s.pinned_roots.contains(s.token_basis))
}

pub(super) fn record_memory_reclaim_barriers(a: u64, off: u64, len: u64, rg: u64, fs: u64) {
    use worth_store::physical_runtime::certification::{
        record_physical_barrier, PhysicalBarrierEvent as E,
    };
    for ev in [
        E::ReclaimIntentDurable {
            arena: a,
            offset: off,
            length: len,
            source_root: 0,
            candidate_root: rg,
        },
        E::FreeSpaceRootPublished {
            arena: a,
            offset: off,
            length: len,
            root_generation: rg,
        },
        E::ReclaimCompleteDurable {
            arena: a,
            offset: off,
            length: len,
            root_generation: rg,
            fence_seq: fs,
        },
        E::ExtentAdmittedToAllocator {
            arena: a,
            offset: off,
            length: len,
            root_generation: rg,
            fence_seq: fs,
        },
    ] {
        record_physical_barrier(ev);
    }
}

pub(super) fn record_memory_stale_refusal(a: u64, off: u64, len: u64, rg: u64, fs: u64) {
    use worth_store::physical_runtime::certification::{
        record_physical_barrier, PhysicalBarrierEvent as E,
    };
    record_physical_barrier(E::StaleWritebackRefused {
        arena: a,
        offset: off,
        length: len,
        attempted_root_gen: rg,
        attempted_fence_seq: fs,
    });
}

pub(super) fn push_claim(
    rec: &mut M4TraceRecorder,
    action: &str,
    claim: TlaClaim,
    s: &M4TracePostState,
) {
    rec.push(
        action,
        &[
            ("range", json!({ "__set__": claim.cells })),
            ("gen", json!(claim.generation)),
        ],
        s,
    );
}

pub(super) fn emit_branch_commit(
    rec: &mut M4TraceRecorder,
    s: &mut M4TracePostState,
    branch: &'static str,
) {
    *(if branch == "A" {
        &mut s.prep_a
    } else {
        &mut s.prep_b
    }) = "current";
    rec.push("PrepareBranch", &[("branch", json!(branch))], s);
    *(if branch == "A" {
        &mut s.prep_a
    } else {
        &mut s.prep_b
    }) = "none";
    s.pending_branch = branch;
    s.pending_write = "journal_unflushed";
    rec.push("BeginBranchCommit", &[("branch", json!(branch))], s);
    s.pending_write = "journal_flushed_pre_manifest";
    rec.push("FlushJournal", &[], s);
    s.durable_head += 1;
    s.pending_write = "none";
    s.pending_branch = "none";
    if branch == "A" {
        s.head_a = "a1";
    } else {
        s.head_b = "b1";
    }
    s.frontier_seq += 1;
    s.root_pub_gen += 1;
    if s.head_a != "base" && s.head_b != "base" && s.cov_base == "live" {
        s.cov_base = "dropped";
    }
    rec.push("PublishBranchCommit", &[], s);
}
