//! An ordinary field value of several mebibytes commits under the desktop
//! default execution policy, and the Home reopens gracefully and serves the
//! next commit. Work is charged per byte written, so the test kit's
//! 8,000,000-unit ordinary allocation is too small for it; the desktop
//! default funds it. A canonical commit carries the indexed label's own bytes,
//! so a label above the Home's 32 MiB canonical commit limit is refused by
//! its size. The refused attempt's durable open requires reopening the Home,
//! as every unpublished durable attempt does; the reopened Home holds nothing
//! of it and commits again.
use super::undeclared_aftermath::{
    attempt_label, edit_label, edit_label_with_deadline, home_bytes, read_open_account_label,
};
use super::super::pending_support::assert_reopen_actions;
use super::*;
use std::error::Error;
use worth_query_host::facade::{
    primary_graph::{
        RelationalDurableMediumFailure, RelationalDurableMediumStop,
        WorthQueryApplicationUncommitted,
    },
    WorthQueryRefusalCategory, WorthQueryUserFacingRefusal as _,
};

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

fn causes<'a>(refusal: &'a dyn Error) -> impl Iterator<Item = &'a (dyn Error + 'static)> {
    let mut next = refusal.source();
    std::iter::from_fn(move || {
        let cause = next?;
        next = cause.source();
        Some(cause)
    })
}

const SIX_MEBIBYTES: usize = 6 << 20;
/// Generous for an unoptimized build on a loaded machine; no test here is
/// about the deadline.
const LARGE_VALUE_COMMIT_DEADLINE: Duration = Duration::from_secs(3600);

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
        .unwrap_or_else(|refused| panic!("large-value close: {refused:?} {:?}", refused.directory_denial()))
        .reclaim();
    let home = open_funded(location, execution);
    let persisted = read_open_account_label(&home);
    assert_eq!(persisted.len(), SIX_MEBIBYTES);
    assert!(persisted.bytes().all(|byte| byte == b'v'));
    drop(edit_label_with_deadline(
        &home,
        "after-reopen".to_owned(),
        "label-after-large-value",
        LARGE_VALUE_COMMIT_DEADLINE,
    ));
    assert_eq!(read_open_account_label(&home), "after-reopen");
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("large-value reopened close: {refused:?}"))
        .reclaim();
}

const CANONICAL_COMMIT_LIMIT_BYTES: u64 = 32 << 20;

/// Text without a repeated run for a canonical commit to store once.
fn unrepeating_text(bytes: usize) -> String {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut text = String::with_capacity(bytes + 16);
    while text.len() < bytes {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        std::fmt::Write::write_fmt(&mut text, format_args!("{state:016x}")).unwrap();
    }
    text.truncate(bytes);
    text
}

#[test]
fn a_label_above_the_canonical_commit_limit_is_refused_by_size_and_reopening_its_home_serves_the_next_commit() {
    const LABEL_BYTES: usize = 33 << 20;
    let location = fixture::location();
    let lease = checkpoint_capture::lease(1024 * 1024 * 1024);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = open_funded(location.clone(), execution);
    let started = Instant::now();
    let refused = attempt_label(
        &home,
        unrepeating_text(LABEL_BYTES),
        "over-limit-label",
        LARGE_VALUE_COMMIT_DEADLINE,
    )
    .expect_err("a commit above the canonical limit does not land");
    println!(
        "a {LABEL_BYTES}-byte label was refused in {:?}",
        started.elapsed()
    );
    let WorthQueryApplicationUncommitted::ProductUnpublished(unpublished) = &refused else {
        panic!("a durable Home retains the refused attempt's open: {refused:?}");
    };
    assert_reopen_actions(unpublished);
    assert_eq!(unpublished.owner_effect_count(), 0);
    let failure = causes(&refused)
        .find_map(|cause| cause.downcast_ref::<RelationalDurableMediumFailure>())
        .expect("the refusal chain retains the medium's own failure");
    let RelationalDurableMediumStop::EntryTooLarge {
        entry_bytes,
        maximum_bytes,
    } = failure.stop()
    else {
        panic!("the refusal names the commit's size: {failure:?}");
    };
    assert!(entry_bytes > LABEL_BYTES as u64);
    assert_eq!(maximum_bytes, CANONICAL_COMMIT_LIMIT_BYTES);
    let innermost = causes(failure)
        .last()
        .expect("the medium's failure retains its Store's refusal")
        .to_string();
    assert!(
        innermost.contains(&entry_bytes.to_string())
            && innermost.contains(&maximum_bytes.to_string()),
        "the Store's refusal states both sizes: {innermost}"
    );
    let summary = refused.user_summary();
    assert_eq!(summary.category(), WorthQueryRefusalCategory::Validation);
    assert!(!summary.retryable());
    assert!(summary.user_message().contains("too large to save"));
    drop(refused);
    drop(home);

    let home = open_funded(location.clone(), execution);
    assert_eq!(read_open_account_label(&home), "primary");
    drop(edit_label(
        &home,
        "served".to_owned(),
        "label-after-refusal",
    ));
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("close after a refused commit: {refused:?}"))
        .reclaim();
    let home = open_funded(location, execution);
    assert_eq!(read_open_account_label(&home), "served");
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("final close: {refused:?}"))
        .reclaim();
}
