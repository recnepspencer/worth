//! Compare retained Directory overlays and warm edit allocations at branch scale.
use crate::session_reading::{
    branch_signal_parity::{overlay_bytes, BranchDag},
    program::{self, AREA, BODY_IDS, OWNERS},
    readings::Probe,
    schema::{BodySchema, Edit, Verb},
};
use std::time::{Duration, Instant};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    application_installation::WorthQueryApplicationLimits,
    branches::{BranchName, BranchSignalRoot},
};
use worth_runtime_world::facade::{
    RuntimeWorldBranchBudgetInstallation, RuntimeWorldCustodyBudgetInstallation,
    RuntimeWorldHistoryBudgetInstallation, RuntimeWorldRetentionBudgetInstallation,
};

#[test]
fn durable_signal_overlays_retain_only_divergence_and_local_edits_allocate_flatly() {
    let small = sample(10);
    let large = sample(100);
    assert!(large.overlay_bytes <= 10 * small.overlay_bytes);
    for (small, large) in [(small.calls, large.calls), (small.bytes, large.bytes)] {
        assert!(small > 0);
        assert!(
            10 * large <= 11 * small,
            "warm edit allocation {small} → {large}"
        );
    }
    eprintln!(
        "Warm Directory edit medians across 9 samples, 10 → 100 branches: {small:?} → {large:?}, elapsed ratio {:.3}",
        large.elapsed.as_secs_f64() / small.elapsed.as_secs_f64()
    );
}

#[derive(Debug)]
struct Sample {
    overlay_bytes: u64,
    calls: usize,
    bytes: usize,
    elapsed: Duration,
}

fn sample(branch_count: usize) -> Sample {
    let directory = crate::test_directory::TestDirectory::new("durable-branch-signal-scale");
    let clock = WorthQueryAdmissionClock::system();
    let probe = Probe::default();
    // Both samples use the same finite limits. A hundred child branches
    // retain their initial heads and two commits each during the measurement.
    let limits = WorthQueryApplicationLimits::bounded_serial(clock.clone())
        .with_branches(RuntimeWorldBranchBudgetInstallation {
            live_product_branches: 101,
        })
        .with_history(RuntimeWorldHistoryBudgetInstallation {
            retained_composite_commits: 512,
            history_metadata_bytes: 16 << 20,
        })
        .with_retention(RuntimeWorldRetentionBudgetInstallation {
            unique_exact_component_pins: 1024,
            in_flight_pin_acquisition_reservations: 16,
        })
        .with_custody(RuntimeWorldCustodyBudgetInstallation {
            owner_created_component_custody_records: 1024,
        })
        .install()
        .unwrap();
    let config = program::config(&clock, &probe, false).with_limits(limits);
    let home = program::BodyHome::open_directory(directory.path(), config).unwrap();
    let session = home
        .local_session(program::local(OWNERS[0]), &clock)
        .unwrap();
    let branches = session.branches();
    let main = session.branch();
    let revision = branches.observe(main).unwrap().revision();
    let root = BranchSignalRoot::<BodySchema, BranchDag>::new(BODY_IDS[0]);
    assert_eq!(*session.read::<BranchDag>(&root, &()).unwrap(), AREA);
    let base_bytes = overlay_bytes(directory.path());
    let copied = home.diagnostics().signal_nodes_copied_on_forks().unwrap();
    let mut selected = None;
    for index in 0..branch_count {
        let name = BranchName::new(&format!("exp-{index:03}")).unwrap();
        let branch = branches
            .create_branch(main, &name, revision)
            .unwrap_or_else(|cause| panic!("fork {index} of {branch_count}: {cause:?}"))
            .branch();
        let draft = session.clone().on_branch(branch);
        for body in &BODY_IDS[..2] {
            draft
                .run(Edit {
                    body: *body,
                    verb: Verb::Resize(AREA + 1),
                })
                .unwrap();
        }
        let comparison = branches
            .compare_derived_to_target(&branch, &main, &root)
            .unwrap();
        assert_eq!(comparison.recomputed_nodes_on_branch(), 2);
        assert_eq!(comparison.shared_unchanged_nodes(), 198);
        selected.get_or_insert(draft);
    }
    assert_eq!(
        home.diagnostics().signal_nodes_copied_on_forks(),
        Some(copied)
    );
    let retained = overlay_bytes(directory.path()) - base_bytes;
    // The test would fail if each branch retained even a tenth of the base.
    assert!(retained > 0 && retained * 10 < base_bytes * branch_count as u64);

    let draft = selected.unwrap();
    let mut calls = Vec::new();
    let mut bytes = Vec::new();
    let mut times = Vec::new();
    for size in 12..21 {
        let edit = Edit {
            body: BODY_IDS[0],
            verb: Verb::Resize(size),
        };
        let start = Instant::now();
        let (allocations, allocated) = super::measure(|| {
            draft.run(edit).unwrap();
        });
        times.push(start.elapsed());
        calls.push(allocations);
        bytes.push(allocated);
    }
    Sample {
        overlay_bytes: retained,
        calls: median(&mut calls),
        bytes: median(&mut bytes),
        elapsed: median(&mut times),
    }
}

fn median<T: Copy + Ord>(samples: &mut [T]) -> T {
    samples.sort_unstable();
    samples[samples.len() / 2]
}
