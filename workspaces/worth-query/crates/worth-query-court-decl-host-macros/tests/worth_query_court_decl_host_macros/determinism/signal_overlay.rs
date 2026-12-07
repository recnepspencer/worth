//! Replay authored branch edits through Memory and cold Directory comparisons.
use crate::session_reading::{
    branch_signal_parity::BranchDag, program, readings::Probe, schema::*,
};
use serde::Serialize;
use std::{path::Path, time::Duration};
use worth_dst::{DstRunner, Seed, Spec};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    branches::{BranchName, BranchReadingDelivery, BranchSignalRoot},
    primary_graph::ObservationPolicy,
    WorthQueryHomeCloseOptions,
};

const SEEDS_PER_HOME: u64 = 8;

#[derive(Clone, Copy)]
struct BranchEdits {
    seed: u64,
    sizes: [u64; 2],
    order: [usize; 2],
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    branch: u64,
    target: u64,
    recomputed: u64,
    shared: u64,
    current: u64,
    closed: bool,
}

#[test]
fn seeded_signal_overlays_replay_after_cold_directory_reopen() {
    let count = std::env::var("WORTH_DST_SEEDS").map_or(256, |value| value.parse().unwrap());
    assert!(count >= 256);
    let offset: u64 =
        std::env::var("WORTH_DST_SEED_OFFSET").map_or(0, |value| value.parse().unwrap());
    let end = offset.checked_add(count).unwrap();
    let output = std::env::var_os("WORTH_SIGNAL_OVERLAY_DST_DIR").map(std::path::PathBuf::from);
    let directory = crate::test_directory::TestDirectory::new("signal-overlay-determinism");
    let clock = WorthQueryAdmissionClock::system();
    for first in (offset..end).step_by(SEEDS_PER_HOME as usize) {
        let cases: Vec<_> = (first..first.saturating_add(SEEDS_PER_HOME).min(end))
            .map(BranchEdits::seeded)
            .collect();
        let path = directory.path().join(format!("batch-{first:05}"));
        let memory = exercise(&clock, None, &cases);
        let cold = exercise(&clock, Some(&path), &cases);
        let states: Vec<_> = cases
            .iter()
            .zip(memory.iter().zip(&cold))
            .map(|(edits, (memory, cold))| {
                assert_eq!(memory, cold, "seed {}", edits.seed);
                assert_eq!(
                    cold.branch,
                    edits.sizes.into_iter().map(|size| size / 2).sum::<u64>(),
                    "seed {}",
                    edits.seed
                );
                assert_eq!(cold.current, cold.branch, "seed {}", edits.seed);
                assert_eq!(cold.target, program::AREA);
                assert!(cold.closed);
                serde_json::json!({
                    "seed": edits.seed, "sizes": edits.sizes, "order": edits.order,
                    "memory": memory, "directory": cold,
                })
            })
            .collect();
        if let Some(output) = &output {
            std::fs::create_dir_all(output).unwrap();
            let states: Vec<_> = std::iter::once(serde_json::json!({}))
                .chain(states)
                .collect();
            let trace = serde_json::json!({
                "#meta": { "format": "ITF" },
                "states": states,
            });
            std::fs::write(
                output.join(format!("branch-edits-{first:05}.itf.json")),
                serde_json::to_vec(&trace).unwrap(),
            )
            .unwrap();
        }
    }
}

impl BranchEdits {
    fn seeded(seed: u64) -> Self {
        let mut edits = None;
        DstRunner::run(&Spec::new(Seed::new(seed), 0, 1), |_, runner| {
            let rng = runner.rng();
            let sizes = std::array::from_fn(|_| rng.pick(&[6, 7, 8, 9, 11, 12, 13, 14]));
            let order = rng.pick(&[[0, 1], [1, 0]]);
            edits = Some(Self { seed, sizes, order });
            Ok::<_, std::io::Error>(())
        })
        .unwrap();
        edits.unwrap()
    }

    fn name(self) -> BranchName {
        BranchName::new(&format!("exp-{:05}", self.seed)).unwrap()
    }
}

fn exercise(
    clock: &WorthQueryAdmissionClock,
    path: Option<&Path>,
    cases: &[BranchEdits],
) -> Vec<Outcome> {
    let probe = Probe::default();
    let home = program::open_on(path, clock, &probe, false).unwrap();
    let key = BranchSignalRoot::<BodySchema, BranchDag>::new(program::BODY_IDS[0]);
    let session = home
        .local_session(program::local(program::OWNERS[0]), clock)
        .unwrap();
    assert_eq!(
        *session.read::<BranchDag>(&key, &()).unwrap(),
        program::AREA
    );
    let branches = session.branches();
    let main = session.branch();
    let revision = branches.observe(main).unwrap().revision();
    let copied = home.diagnostics().signal_nodes_copied_on_forks();
    for edits in cases {
        let branch = branches
            .create_branch(main, &edits.name(), revision)
            .unwrap()
            .branch();
        let draft = session.clone().on_branch(branch);
        for index in edits.order {
            draft
                .run(Edit {
                    body: program::BODY_IDS[index],
                    verb: Verb::Resize(edits.sizes[index]),
                })
                .unwrap();
        }
    }
    assert_eq!(home.diagnostics().signal_nodes_copied_on_forks(), copied);
    drop(session);
    let home = if let Some(path) = path {
        assert!(home.close_with(WorthQueryHomeCloseOptions::DEFAULT).is_ok());
        program::open_on(Some(path), clock, &probe, false).unwrap()
    } else {
        home
    };
    let session = home
        .local_session(program::local(program::OWNERS[0]), clock)
        .unwrap();
    let branches = session.branches();
    let main = session.branch();
    cases
        .iter()
        .map(|edits| {
            let name = edits.name();
            let draft = branches.branch(&name).unwrap().unwrap().branch();
            let before = probe.computes();
            let (comparison, ledger) = session.with_work_ledger().record(|session| {
                session
                    .branches()
                    .compare_derived_to_target(&draft, &main, &key)
                    .unwrap()
            });
            if path.is_some() {
                assert_eq!(
                    probe.computes() - before,
                    comparison.recomputed_nodes_on_branch()
                );
            }
            let graph = branches.live_graph(&draft).unwrap();
            let (mut watch, initial) = graph
                .observe(ObservationPolicy::meaningful_change())
                .subscribe_reading_with_initial::<BranchDag>(&key)
                .unwrap();
            assert!(watch.next(Duration::ZERO).unwrap().is_none());
            branches.delete_branch(&name).unwrap();
            Outcome {
                branch: *comparison.branch_value(),
                target: *comparison.target_value(),
                recomputed: ledger.signal_branch_recomputed::<BranchDag>(),
                shared: ledger.signal_branch_shared::<BranchDag>(),
                current: *initial,
                closed: matches!(
                    watch.next(Duration::ZERO).unwrap(),
                    Some(BranchReadingDelivery::BranchClosed)
                ),
            }
        })
        .collect()
}
