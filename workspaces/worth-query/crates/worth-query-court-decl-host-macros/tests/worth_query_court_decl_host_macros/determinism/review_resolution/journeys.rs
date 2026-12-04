//! Reproducible journeys for each settlement and refusal on both media.
use std::path::PathBuf;

use crate::{branch_merge_dx::Stockroom, test_directory::TestDirectory};

use super::{Resolution, Scenario};

#[test]
fn cyclic_choices_cannot_seal_on_either_home() {
    exercise(Resolution::Cycle);
}

#[test]
fn an_orphaned_child_cannot_seal_on_either_home() {
    exercise(Resolution::Orphan);
}

#[test]
fn cascades_settle_under_distinct_approval_on_both_homes() {
    exercise(Resolution::Cascade);
}

#[test]
fn ancestor_restoration_settles_under_distinct_approval_on_both_homes() {
    exercise(Resolution::Restore);
}

fn exercise(resolution: Resolution) {
    for directory in [false, true] {
        run_seeds(resolution, directory);
    }
}

fn run_seeds(resolution: Resolution, directory: bool) {
    let seeds = std::env::var("WORTH_DST_SEEDS").map_or(256, |value| value.parse().unwrap());
    let trace_dir = std::env::var_os("WORTH_DST_TRACE_DIR").map(PathBuf::from);
    let medium = if directory { "directory" } else { "memory" };
    let lane = resolution as u64;
    for seed in (lane..seeds).step_by(4) {
        let world = directory.then(|| TestDirectory::new(&format!("merge-session-{lane}")));
        let room = Stockroom::open(world.as_ref().map(|world| world.path().to_owned()), 0);
        let scenario = Scenario::seeded(seed, resolution);
        let trace = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            scenario.run(room, directory)
        }))
        .unwrap_or_else(|cause| {
            eprintln!(
                "merge review seed {seed} ({medium}, {:?})",
                scenario.resolution
            );
            std::panic::resume_unwind(cause)
        });
        if let Some(dir) = &trace_dir {
            trace.write(dir, medium, seed);
        }
    }
    println!(
        "{medium} {resolution:?}: {} seeds",
        (lane..seeds).step_by(4).count()
    );
}
