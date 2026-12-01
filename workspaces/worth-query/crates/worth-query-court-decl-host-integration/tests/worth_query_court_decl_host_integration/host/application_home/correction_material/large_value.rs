//! An ordinary field value of several mebibytes commits under the desktop
//! default execution policy, and the Home reopens gracefully and serves the
//! next commit. Work is charged per byte written, so the test kit's
//! 8,000,000-unit ordinary allocation is too small for it; the desktop
//! default funds it. The indexed label rides in its canonical commit about
//! four times, so the Home's 32 MiB canonical commit limit admits it.
use super::undeclared_aftermath::{
    edit_label, edit_label_with_deadline, home_bytes, read_open_account_label,
};
use super::*;

fn open_funded(
    location: std::path::PathBuf,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> Home {
    let world = identity::world_resources()
        .with_execution_policy(worth_query_host::facade::DEFAULT_HOST_EXECUTION_POLICY);
    with_bootstrap_advancement_from_request(execution, |phase| {
        program::sized_request(location, 0, world).open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap_or_else(|refused| panic!("funded large-value Home: {refused:?}"))
}

const SIX_MEBIBYTES: usize = 6 << 20;
const LARGE_VALUE_COMMIT_DEADLINE: Duration = Duration::from_secs(600);

#[test]
fn six_mebibyte_ordinary_label_commits_and_its_home_reopens_to_serve_the_next_commit() {
    let location = fixture::location();
    let lease = checkpoint_capture::lease(256 * 1024 * 1024);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = open_funded(location.clone(), execution);
    let before = home_bytes(&location);
    let started = Instant::now();
    drop(edit_label_with_deadline(
        &home,
        "v".repeat(SIX_MEBIBYTES),
        "six-mebibyte-label",
        LARGE_VALUE_COMMIT_DEADLINE,
    ));
    println!(
        "a {SIX_MEBIBYTES}-byte label committed in {:?} and grew the Home by {} bytes",
        started.elapsed(),
        home_bytes(&location) - before
    );
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("large-value close: {refused:?}"))
        .reclaim();
    let home = open_funded(location, execution);
    let persisted = read_open_account_label(&home);
    assert_eq!(persisted.len(), SIX_MEBIBYTES);
    assert!(persisted.bytes().all(|byte| byte == b'v'));
    drop(edit_label(
        &home,
        "after-reopen".to_owned(),
        "label-after-large-value",
    ));
    assert_eq!(read_open_account_label(&home), "after-reopen");
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("large-value reopened close: {refused:?}"))
        .reclaim();
}
