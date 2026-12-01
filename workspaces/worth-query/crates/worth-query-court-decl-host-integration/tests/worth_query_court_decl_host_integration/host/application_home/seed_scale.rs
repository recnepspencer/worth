//! A Directory Home bootstrap seed of ten thousand rows, bound without any
//! explicit `commit_seed_batch`, opens, serves an ordinary commit and closes
//! gracefully. The final seed flush commits relation-free rows in bounded
//! batches, so no single canonical commit has to carry the whole seed.
use super::correction_material::program::{sized_request, Home};
use super::correction_material::undeclared_aftermath::edit_label;
use super::*;

const SEEDED_ACCOUNTS: usize = 10_000;

fn open_seeded(
    location: std::path::PathBuf,
    execution: worth_execution::ExecutionRequest<'_, '_>,
    extra_accounts: usize,
) -> Home {
    with_bootstrap_advancement_from_request(execution, |phase| {
        sized_request(location, extra_accounts, identity::world_resources())
            .open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap_or_else(|refused| panic!("seeded Directory Home: {refused:?}"))
}

#[test]
fn ten_thousand_row_seed_without_explicit_batches_opens_a_serving_directory_home() {
    let location = fixture::location();
    let lease = checkpoint_capture::lease(1 << 30);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let started = Instant::now();
    let home = open_seeded(location, execution, SEEDED_ACCOUNTS);
    println!(
        "{SEEDED_ACCOUNTS} seeded accounts opened in {:?}",
        started.elapsed()
    );
    drop(edit_label(
        &home,
        "after-seed".to_owned(),
        "label-after-seed",
    ));
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("seeded close: {refused:?}"))
        .reclaim();
}
