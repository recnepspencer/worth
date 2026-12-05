//! Seeded interleaving through the Host. Compare observed values and work with
//! an independent oracle over the two authored leaves.
use super::{
    branch_signal_parity::{overlay_branches, BranchDag},
    program::{self, BodyHome, AREA, BODY_IDS, OWNERS},
    readings::Probe,
    schema::{BodySchema, Edit, Verb},
};
use serde::Serialize;
use std::{path::Path, process::Command, time::Duration};
use worth_dst::Seed;
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    branches::{BranchName, BranchReadingDelivery, BranchSignalRoot},
    primary_graph::ObservationPolicy,
    storage::PhysicalReclaimBudget,
    WorthQueryHomeCloseOptions,
};

const BRANCHES: usize = 3;
const EDITS: usize = 9;
const CUT_HOME: &str = "WORTH_BRANCH_SIGNAL_CUT_HOME";
const CUT_SEED: &str = "WORTH_BRANCH_SIGNAL_CUT_SEED";
const CUT_EXIT: i32 = 73;
const TEST: &str = "session_reading::branch_signal_simulation::interleaved_named_branch_edits_match_after_cold_reopen";

#[derive(Clone, Copy, Serialize)]
struct EditStep {
    branch: usize,
    leaf: usize,
    value: u64,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Answer {
    branch: u64,
    target: u64,
    watched: u64,
    recomputed: u64,
    shared: u64,
    closed: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Observation {
    copied: u64,
    answers: Vec<Answer>,
    reclaimed: bool,
}

#[derive(Serialize)]
struct Replay<'a> {
    seed: u64,
    edits: &'a [EditStep],
    reopen_after: usize,
    memory: Observation,
    directory: Observation,
}

#[test]
fn interleaved_named_branch_edits_match_after_cold_reopen() {
    if let Some(path) = std::env::var_os(CUT_HOME) {
        let seed = std::env::var(CUT_SEED).unwrap().parse().unwrap();
        cut_after_commits(Path::new(&path), seed);
    }
    let count = std::env::var("WORTH_BRANCH_SIGNAL_SEEDS")
        .map(|value| value.parse::<u64>().unwrap())
        .unwrap_or(256);
    assert!(count >= 256);
    let directory = crate::test_directory::TestDirectory::new("branch-signal-simulation");
    let trace = std::env::var_os("WORTH_BRANCH_SIGNAL_DST_ITF");
    // Seeds own independent Homes. Only the replay writer sees their results,
    // in seed order, regardless of the order in which the workers finish.
    let states = std::thread::scope(|scope| {
        let directory = directory.path();
        let emit = trace.is_some();
        let workers = (0..3)
            .map(|first| {
                scope.spawn(move || {
                    let clock = WorthQueryAdmissionClock::system();
                    (first..count)
                        .step_by(3)
                        .filter_map(|seed| {
                            let (edits, cut) = schedule(seed);
                            let (memory, durable) =
                                compare_media(directory, &clock, seed, &edits, cut);
                            let observed = Replay {
                                seed,
                                edits: &edits,
                                reopen_after: cut,
                                memory,
                                directory: durable,
                            };
                            assert_known_answers(&observed);
                            emit.then(|| (seed, serde_json::to_value(observed).unwrap()))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>();
        let mut rows = workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>();
        rows.sort_unstable_by_key(|(seed, _)| *seed);
        rows.into_iter().map(|(_, row)| row).collect::<Vec<_>>()
    });
    println!("Signal branch simulation: {count} seeds, {} interleaved edits, {} compared and retired branches",
        count * EDITS as u64, count * BRANCHES as u64);
    if let Some(path) = trace {
        std::fs::write(
            path,
            serde_json::to_vec(&serde_json::json!({ "states": states })).unwrap(),
        )
        .unwrap();
    }
}

fn compare_media(
    directory: &Path,
    clock: &WorthQueryAdmissionClock,
    seed: u64,
    edits: &[EditStep],
    cut: usize,
) -> (Observation, Observation) {
    let probe = Probe::default();
    let home = program::open_on(None, clock, &probe, false).unwrap();
    let copied = prepare_forks(&home, clock, &names());
    let memory = finish(home, clock, None, edits, copied);

    let path = directory.join(format!("seed-{seed:04}"));
    std::fs::create_dir(&path).unwrap();
    let copied = interrupt_directory(&path, seed);
    let home = program::open_on(Some(&path), clock, &probe, false).unwrap();
    let durable = finish(home, clock, Some(&path), &edits[cut..], copied);
    assert_eq!(memory, durable, "seed {seed}, reopen after edit {cut}");
    std::fs::remove_dir_all(path).unwrap();
    (memory, durable)
}

fn schedule(seed: u64) -> ([EditStep; EDITS], usize) {
    let mut rng = Seed::new(seed).rng();
    let edits = std::array::from_fn(|step| EditStep {
        // Every branch makes an authored change before the final comparison.
        branch: if step < BRANCHES {
            step
        } else {
            rng.below(BRANCHES)
        },
        leaf: rng.below(2),
        value: 11 + step as u64 * 2 + rng.below(2) as u64,
    });
    let cut = 1 + rng.below(EDITS - 1);
    (edits, cut)
}

fn names() -> [BranchName; BRANCHES] {
    std::array::from_fn(|i| BranchName::new(&format!("candidate-{i}")).unwrap())
}

fn interrupt_directory(path: &Path, seed: u64) -> u64 {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST, "--nocapture"])
        .env(CUT_HOME, path)
        .env(CUT_SEED, seed.to_string())
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(CUT_EXIT),
        "seed {seed}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("fork_copies="))
        .unwrap()
        .parse()
        .unwrap()
}

fn cut_after_commits(path: &Path, seed: u64) -> ! {
    use std::io::Write as _;

    let clock = WorthQueryAdmissionClock::system();
    let home = program::open_on(Some(path), &clock, &Probe::default(), false).unwrap();
    let names = names();
    let copied = prepare_forks(&home, &clock, &names);
    let (edits, cut) = schedule(seed);
    apply(&home, &clock, &names, &edits[..cut]);
    writeln!(std::io::stdout().lock(), "fork_copies={copied}").unwrap();
    std::io::stdout().flush().unwrap();
    // Leave the committed prefix for the next process. No close or
    // checkpoint runs in this process.
    std::process::exit(CUT_EXIT);
}

fn prepare_forks(home: &BodyHome, clock: &WorthQueryAdmissionClock, names: &[BranchName]) -> u64 {
    let root = BranchSignalRoot::<BodySchema, BranchDag>::new(BODY_IDS[0]);
    let session = home
        .local_session(program::local(OWNERS[0]), clock)
        .unwrap();
    let branches = session.branches();
    let main = session.branch();
    let watch = branches
        .live_graph(&main)
        .unwrap()
        .observe(ObservationPolicy::meaningful_change())
        .subscribe_reading::<BranchDag>(&root)
        .unwrap();
    assert_eq!(*watch.current().unwrap(), AREA);
    let basis = branches.observe(main).unwrap().revision();
    let before = home.diagnostics().signal_nodes_copied_on_forks().unwrap();
    for name in names {
        branches.create_branch(main, name, basis).unwrap();
    }
    home.diagnostics().signal_nodes_copied_on_forks().unwrap() - before
}

fn finish(
    home: BodyHome,
    clock: &WorthQueryAdmissionClock,
    path: Option<&Path>,
    edits: &[EditStep],
    copied: u64,
) -> Observation {
    let names = names();
    let root = BranchSignalRoot::<BodySchema, BranchDag>::new(BODY_IDS[0]);
    let parent_pages = path.map(overlay_branches);
    apply(&home, clock, &names, edits);
    let answers: Vec<Answer> = {
        let session = home
            .local_session(program::local(OWNERS[0]), clock)
            .unwrap();
        let branches = session.branches();
        let main = session.branch();
        names
            .iter()
            .map(|name| {
                let branch = branches.branch(name).unwrap().unwrap().branch();
                let (result, ledger) = session.with_work_ledger().record(|session| {
                    session
                        .branches()
                        .compare_derived_to_target(&branch, &main, &root)
                        .unwrap()
                });
                let recomputed = ledger.signal_branch_recomputed::<BranchDag>();
                let shared = ledger.signal_branch_shared::<BranchDag>();
                assert_eq!(result.recomputed_nodes_on_branch() as u64, recomputed);
                assert_eq!(result.shared_unchanged_nodes() as u64, shared);
                let mut watch = branches
                    .live_graph(&branch)
                    .unwrap()
                    .observe(ObservationPolicy::meaningful_change())
                    .subscribe_reading::<BranchDag>(&root)
                    .unwrap();
                let watched = *watch.current().unwrap();
                branches.delete_branch(name).unwrap();
                let closed = matches!(
                    watch.next(Duration::ZERO).unwrap(),
                    Some(BranchReadingDelivery::BranchClosed)
                );
                assert!(branches.branch(name).unwrap().is_none());
                Answer {
                    branch: *result.branch_value(),
                    target: *result.target_value(),
                    watched,
                    recomputed,
                    shared,
                    closed,
                }
            })
            .collect()
    };
    if path.is_some() {
        let funding = worth_execution::SerialRequest::from_memory(
            worth_execution::SerialMemoryBudget::new(Some(64 << 20)),
            worth_execution::CancellationSource::new().token(),
            None,
        );
        home.storage()
            .reclaim_within_budget(
                &worth_execution::ExecutionRequest::serial(&funding),
                PhysicalReclaimBudget::new(512, 64 << 20),
            )
            .unwrap()
            .unwrap();
    }
    let reclaimed = match path {
        Some(directory) => Some(overlay_branches(directory)) == parent_pages,
        None => answers.iter().all(|answer| answer.closed),
    };
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap();
    Observation {
        copied,
        answers,
        reclaimed,
    }
}

fn apply(
    home: &BodyHome,
    clock: &WorthQueryAdmissionClock,
    names: &[BranchName],
    edits: &[EditStep],
) {
    let session = home
        .local_session(program::local(OWNERS[0]), clock)
        .unwrap();
    for step in edits {
        let branch = session
            .branches()
            .branch(&names[step.branch])
            .unwrap()
            .unwrap()
            .branch();
        session
            .clone()
            .on_branch(branch)
            .run(Edit {
                body: BODY_IDS[step.leaf],
                verb: Verb::Resize(step.value),
            })
            .unwrap();
    }
}

fn assert_known_answers(trace: &Replay<'_>) {
    let mut leaves = [[AREA; 2]; BRANCHES];
    for step in trace.edits {
        leaves[step.branch][step.leaf] = step.value;
    }
    assert_eq!(trace.memory.copied, 0, "seed {}", trace.seed);
    assert!(trace.memory.reclaimed, "seed {}", trace.seed);
    for ([left, right], actual) in leaves.into_iter().zip(&trace.memory.answers) {
        let value = left / 2 + right / 2;
        let changed_leaves = u64::from(left != AREA) + u64::from(right != AREA);
        let recomputed = changed_leaves + if value == AREA { 0 } else { 198 };
        assert_eq!(
            *actual,
            Answer {
                branch: value,
                target: AREA,
                watched: value,
                recomputed,
                shared: 200 - recomputed,
                closed: true,
            },
            "seed {}",
            trace.seed
        );
    }
}
