//! Semantic diff, policy-first three-way merge, and picking and reverting single
//! commits, on each storage medium.
mod aggregate_reading_court;
mod archive_trace;
pub(crate) mod archive_transport;
mod branch_custody_checkpoint;
mod cherry_pick_court;
mod created_apart_court;
mod criss_cross_court;
mod diagnostics_court;
mod diff_court;
pub(crate) mod disclosure_court;
mod disclosure_scope_court;
mod disclosure_trace;
mod effect_denial_court;
mod explained_court;
mod field_policy_court;
mod governance_court;
pub(crate) mod handler;
mod historical_index_reopen;
mod history_trace;
mod invariant;
pub(crate) mod item_ledger;
pub(crate) mod item_ledger_court;
mod keyed_write_reopen;
mod live_merge_court;
mod merge_history_court;
mod merge_scaling;
mod merge_undo_court;
pub(crate) mod naming;
mod obligation_court;
mod occurrence_reading_court;
mod patch_standing_court;
mod patched_set_court;
mod patching;
mod policy_declaration_court;
pub(crate) mod program;
mod pruned_history_court;
mod record_lifecycle_court;
mod reference_court;
mod reference_workflow_court;
mod refused_commit_court;
mod relation_payload_court;
mod relation_reading_court;
mod resolved_graph_court;
mod restored_record_court;
mod retained_merge_court;
mod revert_court;
mod review_archive_court;
mod review_archive_refusal_court;
mod review_archive_source_court;
mod review_court;
mod review_digest_court;
mod review_session_court;
pub(crate) mod reviewing;
pub(crate) mod schema;
mod set_policy_court;
mod transaction_tap_court;
mod workspace_custody_court;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::branches::{
    BranchDenial, BranchName, MergeOutcome, MergePreview, MergePreviewConflict, PreviewOutcome,
    RefSpec,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;
use worth_query_host::facade::{WorthQueryHomeCloseOptions, WorthQueryHostSession};

use program::{StockHome, StockProgram};
use schema::*;

type Session<'home> = WorthQueryHostSession<'home, StockSchema, StockProgram>;

/// A stockroom on one medium, whose owner governs its branches.
pub(crate) struct Stockroom {
    home: StockHome,
    clock: WorthQueryAdmissionClock,
    path: Option<PathBuf>,
}

/// Run `court` on a Memory Home.
pub(crate) fn in_memory(court: impl FnOnce(Stockroom)) {
    court(Stockroom::open(None, 0));
}

/// Run `court` once on a Memory Home and once on a Directory Home.
fn on_each_medium(label: &str, court: impl Fn(Stockroom)) {
    court(Stockroom::open(None, 0));
    court(Stockroom::open(Some(home_path(label)), 0));
}

pub(crate) fn home_path(label: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("branch-merge-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    path
}

impl Stockroom {
    /// A stockroom holding `unrelated` items no court touches.
    pub(crate) fn open(path: Option<PathBuf>, unrelated: usize) -> Self {
        let clock = WorthQueryAdmissionClock::system();
        Self {
            home: program::open(path.as_deref(), &clock, unrelated),
            clock,
            path,
        }
    }

    /// Close a Directory Home and open what it recorded. A Memory Home has
    /// nothing to open again and is returned as it is.
    pub(crate) fn reopened(self) -> Self {
        let Some(path) = self.path else {
            return Self { path: None, ..self };
        };
        self.home
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .expect("the Home closes");
        Self {
            home: program::open(Some(&path), &self.clock, 0),
            path: Some(path),
            clock: self.clock,
        }
    }

    pub(crate) fn checkpoint(&self, request: &worth_execution::ExecutionRequest<'_, '_>) -> u64 {
        use worth_query_host::facade::{
            ApplicationHomeCheckpointDenial, WorthQueryApplicationHomeCheckpointDenial,
        };
        match self.home.checkpoint(request) {
            Ok(captured) => captured.generation(),
            Err(WorthQueryApplicationHomeCheckpointDenial::Directory(cause)) => match *cause {
                // The new checkpoint is durably selected. This court counts
                // captures while the serving Home still retains older artifacts.
                ApplicationHomeCheckpointDenial::Reclamation { completed, .. } => {
                    completed.generation()
                }
                cause => panic!("the checkpoint must publish: {cause:?}"),
            },
            Err(cause) => panic!("the checkpoint must publish: {cause:?}"),
        }
    }

    pub(crate) fn session(&self) -> Session<'_> {
        self.session_of("owner")
    }

    pub(crate) fn session_of(&self, subject: &str) -> Session<'_> {
        let principal = program::principal(&self.home, &self.clock, subject);
        self.home.session(principal)
    }

    pub(crate) fn main(&self) -> Branch {
        self.session().branch()
    }

    /// Cut `name` from the head of `from`.
    pub(crate) fn cut(&self, from: Branch, name: &str) -> Branch {
        let session = self.session();
        let branches = session.branches();
        let head = branches.observe(from).expect("the head is observed");
        branches
            .create_branch(from, &named(name), head.revision())
            .expect("a branch at the head")
            .branch()
    }

    /// The branch `name` names now.
    pub(crate) fn branch(&self, name: &str) -> Branch {
        self.session()
            .branches()
            .resolve_ref(&RefSpec::Branch(named(name)))
            .expect("the branch exists")
            .branch()
    }

    /// Each edit is its own request, with a key no other edit of any branch
    /// uses.
    pub(crate) fn edit(&self, branch: Branch, sku: &str, edit: Edit) {
        static NEXT_KEY: AtomicU64 = AtomicU64::new(1);
        let key = NEXT_KEY.fetch_add(1, Ordering::Relaxed);
        self.edit_with_key(branch, sku, edit, key);
    }

    pub(crate) fn edit_with_key(&self, branch: Branch, sku: &str, edit: Edit, key: u64) {
        let shown = format!("{edit:?}");
        self.session()
            .on_branch(branch)
            .run_with_key(
                EditStock {
                    sku: sku.to_owned(),
                    by: key,
                    edit,
                },
                &key,
            )
            .unwrap_or_else(|denial| panic!("{shown} of {sku}: {denial:?}"));
    }

    pub(crate) fn item(&self, branch: Branch, sku: &str) -> Option<ItemView> {
        let sku = sku.to_owned();
        match self.session().on_branch(branch).query(ReadItem { sku }) {
            Ok(rows) => rows.into_iter().next(),
            Err(denial) => {
                let shown = format!("{denial:?}");
                assert!(shown.contains("UnknownEntity"), "the item reads: {shown}");
                None
            }
        }
    }

    pub(crate) fn on_hand(&self, branch: Branch, sku: &str) -> i64 {
        self.item(branch, sku).expect("the item is there").on_hand
    }

    fn labels(&self, branch: Branch, sku: &str) -> Vec<String> {
        let sku = sku.to_owned();
        let session = self.session().on_branch(branch);
        sorted(session.query(ReadLabels { sku }).expect("labels read"))
    }

    fn restrictions(&self, branch: Branch, sku: &str) -> Vec<String> {
        let sku = sku.to_owned();
        let session = self.session().on_branch(branch);
        sorted(
            session
                .query(ReadRestrictions { sku })
                .expect("restrictions read"),
        )
    }

    fn pins(&self, branch: Branch, sku: &str) -> Vec<String> {
        let sku = sku.to_owned();
        let session = self.session().on_branch(branch);
        sorted(session.query(ReadPins { sku }).expect("pins read"))
    }

    pub(crate) fn preview(
        &self,
        into: Branch,
        from: Branch,
    ) -> Result<PreviewOutcome, BranchDenial> {
        self.session().branches().preview_merge(into, from)
    }

    fn merge(&self, into: Branch, from: Branch) -> Result<MergeOutcome, BranchDenial> {
        match self.preview(into, from)? {
            PreviewOutcome::AlreadyCurrent => Ok(MergeOutcome::AlreadyCurrent),
            PreviewOutcome::Preview(preview) => {
                let review = preview.review().expect("a whole preview");
                self.session().branches().merge(into, from, review)
            }
        }
    }

    /// Merge what must have no conflict.
    pub(crate) fn merged(&self, into: Branch, from: Branch) -> MergePreview {
        match self.merge(into, from) {
            Ok(MergeOutcome::Merged { merged, .. }) => merged,
            other => panic!("the branches merge: {other:?}"),
        }
    }

    /// Merge what must conflict, and prove that nothing moved.
    fn conflicts(&self, into: Branch, from: Branch) -> Vec<MergePreviewConflict> {
        let session = self.session();
        let branches = session.branches();
        let head = branches.observe(into).expect("the head is observed");
        let refused = match self.merge(into, from) {
            Ok(MergeOutcome::Conflicted(preview)) => preview.conflicts().to_vec(),
            other => panic!("the branches conflict: {other:?}"),
        };
        let after = branches.observe(into).expect("the head is observed");
        assert_eq!(
            after.revision(),
            head.revision(),
            "a conflict moves nothing"
        );
        let previewed = match self.preview(into, from) {
            Ok(PreviewOutcome::Preview(preview)) => preview.conflicts().to_vec(),
            other => panic!("the preview decides: {other:?}"),
        };
        assert_eq!(previewed, refused, "a preview says what the merge says");
        refused
    }
}

fn named(name: &str) -> BranchName {
    BranchName::new(name).expect("a branch name")
}

fn sorted(labels: Vec<LabelView>) -> Vec<String> {
    let mut labels: Vec<_> = labels.into_iter().map(|row| row.label).collect();
    labels.sort();
    labels
}

fn graph_home_refusal(
    denial: &worth_query_host::facade::WorthQueryDirectoryOpenDenial<StockSchema, StockProgram>,
) -> ! {
    let phase = denial.home_refusal().map(|refusal| refusal.phase());
    let prepared = phase.as_ref().and_then(|phase| phase.preparation_denial());
    let native_prepared = phase
        .as_ref()
        .and_then(|phase| phase.native_preparation_denial());
    let recovery = phase
        .as_ref()
        .and_then(|phase| phase.checkpoint_recovery_denial());
    let custody = phase
        .as_ref()
        .and_then(|phase| phase.custody_readmission_denial());
    let native = recovery
        .as_ref()
        .and_then(|cause| cause.native_recovery_cause());
    panic!("stock Home opens: {denial}, phase: {phase:?}, prep: {prepared:?}, native prep: {native_prepared:?}, recovery: {native:?}, custody: {custody:?}")
}
