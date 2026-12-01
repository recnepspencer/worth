//! An operation declared with `no_aftermath()` journals no correction material:
//! the material catalog has no entry for its original, whatever its input size,
//! and reopen readmits the Home without inventing one. The declared-aftermath
//! contrast (material recorded and pinned across reopen) is the compensation
//! original court in `dispatch_custody::compensation_original`.
use super::*;
use worth_query_host::facade::primary_graph::{
    QueryCorrectionMaterialDenial, WorthQueryCorrectionRetentionDenial,
};

/// Bytes of every file under the Home directory, printed for the operator.
pub(in crate::host) fn home_bytes(root: &std::path::Path) -> u64 {
    home_areas(root).values().sum()
}

/// File bytes per Home area: the first two directory levels below the root
/// (for example `wal`, `records/arenas`, `segments`), so growth can be
/// attributed to the WAL, arenas, page segments or root generations.
fn home_areas(root: &std::path::Path) -> std::collections::BTreeMap<String, u64> {
    let mut areas = std::collections::BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).unwrap() {
            let entry = entry.unwrap();
            let metadata = entry.metadata().unwrap();
            if metadata.is_dir() {
                pending.push(entry.path());
                continue;
            }
            let relative = entry.path();
            let relative = relative.strip_prefix(root).unwrap();
            let mut parts = relative.parent().into_iter().flat_map(|p| p.iter()).take(2);
            let area = parts
                .by_ref()
                .map(|part| part.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            *areas.entry(area).or_default() += metadata.len();
        }
    }
    areas
}

/// Prints each area that grew between two observations.
fn print_growth(
    before: &std::collections::BTreeMap<String, u64>,
    after: &std::collections::BTreeMap<String, u64>,
) {
    for (area, bytes) in after {
        let grown = bytes.saturating_sub(before.get(area).copied().unwrap_or(0));
        if grown != 0 {
            println!("  {area:<24} +{grown} bytes");
        }
    }
}

pub(in crate::host) fn edit_label(
    home: &Home,
    label: String,
    key: &str,
) -> worth_query_host::facade::primary_graph::WorthQueryApplicationCommitReceipt {
    edit_label_with_deadline(home, label, key, Duration::from_secs(120))
}

pub(in crate::host) fn edit_label_with_deadline(
    home: &Home,
    label: String,
    key: &str,
    deadline: Duration,
) -> worth_query_host::facade::primary_graph::WorthQueryApplicationCommitReceipt {
    attempt_label(home, label, key, deadline)
        .unwrap_or_else(|refused| panic!("ordinary label edit commits: {refused:?}"))
}

/// One ordinary label edit: its receipt, or the typed reason nothing committed.
pub(in crate::host) fn attempt_label(
    home: &Home,
    label: String,
    key: &str,
    deadline: Duration,
) -> Result<
    worth_query_host::facade::primary_graph::WorthQueryApplicationCommitReceipt,
    worth_query_host::facade::primary_graph::WorthQueryApplicationUncommitted,
> {
    let request = scope_with_deadline(deadline);
    let runtime = home.runtime();
    let principal = label::authentication::authenticate_external(
        runtime.runtime().installed_schema(),
        "alice",
        deadline,
        &request,
    );
    let outcome = runtime
        .request(&principal, &request)
        .advanced()
        .mutate(LabelEdit {
            status: "open".into(),
            label,
        })
        .without_source()
        .idempotency(&key.to_owned())
        .execute_in_program(
            runtime,
            worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
        )
        .unwrap();
    match outcome {
        Outcome::Committed { receipt, .. } => Ok(receipt),
        Outcome::Commit(uncommitted) => Err(uncommitted),
        other => panic!("an ordinary label edit reaches its commit: {other:?}"),
    }
}

pub(in crate::host) fn read_open_account_label(home: &Home) -> String {
    let request = scope();
    let runtime = home.runtime();
    let principal = label::authentication::authenticate_external(
        runtime.runtime().installed_schema(),
        "alice",
        Duration::from_secs(120),
        &request,
    );
    let rows = runtime
        .request(&principal, &request)
        .query(label::AccountSummaryParameters)
        .execute()
        .unwrap();
    assert_eq!(rows.rows().len(), 1, "one open account is owned by alice");
    rows.rows()[0].label.clone()
}

/// Commits one label of `size` bytes and proves its original has no material.
fn commit_without_material(
    home: &Home,
    location: &std::path::Path,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    size: usize,
    key: &str,
) {
    let before = home_areas(location);
    let receipt = edit_label(home, "m".repeat(size), key);
    let after = home_areas(location);
    let grown = after.values().sum::<u64>() - before.values().sum::<u64>();
    println!("no-aftermath label of {size} bytes grew the Directory Home by {grown} bytes");
    print_growth(&before, &after);
    let coordinates = receipt.correction_source().coordinates();
    assert!(
        matches!(
            home.runtime()
                .expire_optional_correction_material(execution, &coordinates),
            Err(WorthQueryCorrectionRetentionDenial::Material(
                QueryCorrectionMaterialDenial::Unavailable
            ))
        ),
        "an undeclared-aftermath original has no correction material to expire"
    );
}

#[test]
fn undeclared_aftermath_operation_records_no_correction_material_across_reopen() {
    let location = fixture::location();
    let lease = checkpoint_capture::lease(256 * 1024 * 1024);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = open(location.clone(), execution);
    commit_without_material(&home, &location, &execution, 4, "small-label");
    commit_without_material(&home, &location, &execution, 64 * 1024, "large-label");
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("ordinary close: {refused:?}"))
        .reclaim();
    let home = open(location.clone(), execution);
    commit_without_material(&home, &location, &execution, 64 * 1024, "reopened-label");
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("reopened close: {refused:?}"))
        .reclaim();
}
