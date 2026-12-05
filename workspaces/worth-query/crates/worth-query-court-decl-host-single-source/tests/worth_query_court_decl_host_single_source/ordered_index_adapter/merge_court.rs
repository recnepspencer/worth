//! A two-parent merge maintains the target's existing indexes and watch postings.
use super::*;
use worth_execution::ExecutionRequest;
use worth_query_host::facade::{
    application_entry::*,
    branches::{BranchAuthorization, BranchName, MergeOutcome, PreviewOutcome},
    eligibility::WorthQueryEligibilityQuestion,
    historical_cursor::{
        HistoricalBasisRetentionKind, ResidencyBudget, SchemaId, SchemaVersionId,
        SchemaVersionIdentity,
    },
    WorthQueryHomeCloseOptions, WorthQueryHomeConfig, WorthQueryHostSession,
};
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::{
    authenticate_operator, request_scope,
};

impl worth_query_host::InstallableProgram for Program {
    type Schema = DaymarkSchema;

    fn branch_authorization() -> Option<BranchAuthorization<DaymarkSchema>> {
        let governs = || {
            WorthQueryEligibilityQuestion::new(
                DaymarkContext,
                authorization::workspace_editor_ability(),
                select_field::<_, _, _, String, _, _>(
                    Daymark,
                    Workspace,
                    WorkspaceFacts,
                    "WorkspaceKey",
                ),
                "main".to_owned(),
            )
        };
        Some(
            BranchAuthorization::reading(governs())
                .creating(governs())
                .deleting(governs())
                .merging(governs()),
        )
    }
}

impl KnownProjectedHeapBytes for TaskRow {
    fn known_heap_bytes(&self) -> usize {
        self.title.capacity()
    }
}

const SEED: &[(u64, &str, i64, i64)] = &[(1, "Beta", 20, 40), (2, "Alpha", 5, 15)];

pub(super) fn open(path: Option<&std::path::Path>, initialize: bool) -> Home {
    let build = ApplicationBuildIdentity::parse("7b7b7b7b-7b7b-7b7b-7b7b-7b7b7b7b7b7b").unwrap();
    let config = WorthQueryHomeConfig::new(build, (Configuration::default(),)).with_initial_state(
        move |_, graph, installed| {
            assert!(initialize, "a reopen keeps the original data");
            seed_workspace(graph, installed, SEED)
        },
    );
    match path {
        Some(path) => {
            WorthQueryApplicationHome::open_directory(path, config).expect("open Directory")
        }
        None => WorthQueryApplicationHome::open_memory(config).expect("open Memory"),
    }
}

pub(super) fn session(home: &Home) -> WorthQueryHostSession<'_, DaymarkSchema, Program> {
    let principal = authenticate_operator(home.runtime().installed_schema(), &request_scope());
    home.session(principal)
}

fn title(prefix: &str) -> FindTitlePrefix {
    FindTitlePrefix {
        workspace: "main".into(),
        prefix: prefix.into(),
    }
}

fn focus() -> FindFocusOverlap {
    FindFocusOverlap {
        workspace: "main".into(),
        window: FocusWindow::new(22, 30),
    }
}

fn scan() -> ReadTasks {
    ReadTasks {
        workspace: "main".into(),
    }
}

fn assert_historical_rows(home: Home, path: Option<&std::path::Path>) {
    let budget = ResidencyBudget {
        head_working_set_bytes: 128 * 1024,
        historical_working_set_bytes: 64 * 1024,
        max_in_flight_fill_bytes: 32 * 1024,
        streaming_window_bytes: 16 * 1024,
    };
    let schema = SchemaVersionIdentity::new(
        SchemaId("ordered-index-adapter.schema".into()),
        SchemaVersionId(1),
        [0x7b; 32],
    )
    .unwrap();
    let lease = home_lease();
    let execution = ExecutionRequest::leased(&lease);
    let reader = session(&home);
    let retain = |label| {
        home.retain_historical_basis(
            &reader,
            label,
            HistoricalBasisRetentionKind::PinLease,
            schema.clone(),
            budget,
        )
        .unwrap()
    };
    let pre_merge_rows = reader.query(scan()).unwrap();
    let pre_merge = retain("before divergence");
    let merge_rows = merge_and_check_public_access(&home, path.is_some());
    let merged = retain("merged");
    assert_ne!(pre_merge_rows, merge_rows);
    reader
        .run_with_key(
            RenameTask {
                key: 1,
                title: "Delta".into(),
            },
            &80,
        )
        .unwrap();
    assert_ne!(reader.query(scan()).unwrap(), merge_rows);
    drop(reader);
    let history = if let Some(path) = path {
        home.checkpoint(&execution).unwrap();
        home.discard_derived_for_test(&execution).unwrap();
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap()
            .reclaim();
        open(Some(path), false)
    } else {
        home
    };
    let reader = session(&history);
    for (retained, expected) in [(pre_merge, pre_merge_rows), (merged, merge_rows)] {
        let mut cursor = history
            .open_historical_query_cursor(
                &reader,
                &execution,
                retained.commit_id,
                retained.root_semantic_commitment,
                scan(),
                &schema,
                budget,
            )
            .unwrap();
        let first = cursor.next_page(&execution, 1).unwrap();
        assert!(first.has_more());
        let second = cursor.next_page(&execution, 1).unwrap();
        assert!(!second.has_more());
        let rows = [first.into_rows(), second.into_rows()].concat();
        assert_eq!(rows, expected);
        drop(cursor);
        assert!(history
            .prune_historical_basis(&reader, retained.commit_id, budget)
            .unwrap());
    }
    drop(reader);
    history
        .close(&execution)
        .unwrap_or_else(|failure| {
            panic!(
                "close after historical read ({path:?}): {:?}",
                failure.directory_denial()
            )
        })
        .reclaim();
}

struct MergeCourtDirectory(std::path::PathBuf);

impl Drop for MergeCourtDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn two_parent_merge_updates_only_affected_managed_watches_and_retains_its_image() {
    let directory = MergeCourtDirectory(
        std::env::temp_dir().join(format!("worth-footprint-merge-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&directory.0);
    for path in [None, Some(directory.0.as_path())] {
        let home = open(path, true);
        assert_historical_rows(home, path);
    }
}

fn merge_and_check_public_access(home: &Home, directory: bool) -> Vec<TaskRow> {
    let reader = session(home);
    let main = reader.branch();
    let branches = reader.branches();
    let before = branches.observe(main).unwrap().revision();
    let side = branches
        .create_branch(main, &BranchName::new("side").unwrap(), before)
        .unwrap()
        .branch();
    session(home)
        .on_branch(side)
        .run_with_key(
            RenameTask {
                key: 1,
                title: "Alpine".into(),
            },
            &11,
        )
        .unwrap();
    session(home)
        .on_branch(side)
        .run_with_key(
            RescheduleTask {
                key: 1,
                start_min: 60,
                end_min: 80,
            },
            &13,
        )
        .unwrap();
    reader
        .run_with_key(
            RescheduleTask {
                key: 2,
                start_min: 23,
                end_min: 26,
            },
            &12,
        )
        .unwrap();

    let before_rows = reader.query(scan()).unwrap();
    let scope = request_scope();
    let principal = authenticate_operator(home.runtime().installed_schema(), &scope);
    let request = home.runtime().request(&principal, &scope);
    let title_index = request
        .query(title("al"))
        .open_index::<TitlePrefixIndex>()
        .unwrap();
    let focus_index = request
        .query(focus())
        .open_index::<FocusIntervalIndex>()
        .unwrap();
    request
        .query(title("al"))
        .rebuild_index(&title_index)
        .unwrap();
    request.query(focus()).rebuild_index(&focus_index).unwrap();
    let (initial, mut incoming) = request
        .query(title("al"))
        .watch_index::<TitlePrefixIndex>()
        .unwrap();
    assert_eq!(keys(initial.rows()), [2]);
    let (_, mut unrelated) = request
        .query(title("zz"))
        .watch_index::<TitlePrefixIndex>()
        .unwrap();
    let (initial_interval, mut interval) = request
        .query(focus())
        .watch_index::<FocusIntervalIndex>()
        .unwrap();
    assert_eq!(keys(initial_interval.rows()), [1, 2]);

    let PreviewOutcome::Preview(preview) = branches.preview_merge(main, side).unwrap() else {
        panic!("both branches changed");
    };
    assert!(matches!(
        branches
            .merge(main, side, preview.review().unwrap())
            .unwrap(),
        MergeOutcome::Merged { .. }
    ));
    let rows = reader.query(scan()).unwrap();
    let titles: Vec<_> = rows
        .iter()
        .filter(|row| row.title.to_lowercase().starts_with("al"))
        .cloned()
        .collect();
    let overlaps: Vec<_> = rows
        .iter()
        .filter(|row| row.start_min < 30 && row.end_min > 22)
        .cloned()
        .collect();
    assert_eq!(keys(&titles), [1, 2]);
    assert_eq!(keys(&overlaps), [2]);
    assert_eq!(request.query(title("al")).execute().unwrap().rows(), titles);
    assert_eq!(request.query(focus()).execute().unwrap().rows(), overlaps);
    let WorthQueryManagedIndexWatchOutcome::Delivered(change) = request
        .query(title("al"))
        .next_watch(&mut incoming)
        .unwrap()
    else {
        panic!("the prefix watch must see the merged entrant");
    };
    assert_eq!(change.read().rows(), titles);
    let title_delivery = keys(change.read().rows());
    let WorthQueryManagedIndexWatchOutcome::Delivered(change) =
        request.query(focus()).next_watch(&mut interval).unwrap()
    else {
        panic!("the interval watch must see the merged departure");
    };
    assert_eq!(change.read().rows(), overlaps);
    let focus_delivery = keys(change.read().rows());
    assert!(matches!(
        request
            .query(title("zz"))
            .next_watch(&mut unrelated)
            .unwrap(),
        WorthQueryManagedIndexWatchOutcome::Pending
    ));

    record_footprint_trace(
        directory,
        &before_rows,
        &rows,
        &title_delivery,
        &focus_delivery,
    );
    incoming.close().unwrap();
    interval.close().unwrap();
    unrelated.close().unwrap();
    title_index.close();
    focus_index.close();
    branches
        .delete_branch(&BranchName::new("side").unwrap())
        .unwrap();
    rows
}

// The joined image is from an authored scan, independent of both watch results.
fn record_footprint_trace(
    directory: bool,
    before: &[TaskRow],
    after: &[TaskRow],
    titles: &[u64],
    focus: &[u64],
) {
    let Some(root) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") else {
        return;
    };
    let image = |rows: &[TaskRow]| {
        let rows: Vec<_> = rows
            .iter()
            .map(|row| {
                format!(
                    "[{}, {:?}, {}, {}]",
                    row.key, row.title, row.start_min, row.end_min
                )
            })
            .collect();
        rows.join(", ")
    };
    let path = std::path::PathBuf::from(root);
    std::fs::create_dir_all(&path).unwrap();
    let medium = if directory { "directory" } else { "memory" };
    std::fs::write(
        path.join(format!("merge_footprint_{medium}.ndjson")),
        format!(
            "{{\"before\": [{}], \"after\": [{}], \"titles\": {titles:?}, \"focus\": {focus:?}}}\n",
            image(before),
            image(after)
        ),
    )
    .unwrap();
}
