//! The dock's state model: plain data a UI renders however it likes
//! (egui, HTML, a terminal), split into what the inspecting session
//! disclosed and the home's operational health, which holds counts only.

use worth_query_decl::{EntityId, Timestamp};
use worth_query_host::{BranchId, ChangeKind, CommitId, RowChange};
use worth_query_ops::{
    CacheStats, HolderCensus, MediaCounterSnapshot, StorageBudgetEnvelope, TransactionKind,
};

use crate::field::{FieldCell, RowView};
use crate::json::{budget_json, media_json, Json};
use crate::tap::{TapOutcome, TapView, WorkMetrics};

/// One journaled commit of the session's branch history.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitView {
    pub commit: CommitId,
    pub kind: TransactionKind,
    /// The branch head it was made on first, a merged source second.
    pub parents: Vec<CommitId>,
    pub at: Timestamp,
    pub summary: FieldCell,
    pub actor: FieldCell,
}

/// One named branch the principal may read.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BranchView {
    pub name: String,
    pub branch: BranchId,
    /// Whether the session stands on it.
    pub current: bool,
}

/// One line of the history tree, or one bookmark (`name` set).
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LineView {
    pub name: Option<String>,
    pub line: BranchId,
    /// The line it forked from, or the bookmark's origin line.
    pub parent: BranchId,
    /// The commit both lines share last, or the bookmarked commit.
    pub commit: CommitId,
}

/// Everything the inspecting session disclosed.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InspectorView {
    pub principal: EntityId,
    pub branch: BranchId,
    /// The branch history from its head, newest first, as far as the
    /// journal discloses it.
    pub history: Vec<CommitView>,
    pub branches: Vec<BranchView>,
    pub lines: Vec<LineView>,
    pub bookmarks: Vec<LineView>,
    /// The row changes delivered since the dock attached, newest last.
    pub changes: Vec<RowChange>,
    /// Commits the change stream missed and resynchronized past.
    pub lagged: u64,
    /// The rows the app handed the dock, as their session disclosed them.
    pub rows: Vec<RowView>,
    pub transactions: Vec<TapView>,
}

/// The home's live holders and storage, as counts.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HealthView {
    pub census: HolderCensus,
    pub cache: CacheStats,
    pub budget: StorageBudgetEnvelope,
    pub media: MediaCounterSnapshot,
    /// Transaction events the tap's window dropped before it read them.
    pub tap_missed: u64,
}

/// What the dock shows: `None` before its first refresh.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DockModel {
    /// Bumped by every refresh that read the home.
    pub generation: u64,
    pub view: Option<InspectorView>,
    pub health: Option<HealthView>,
}

impl DockModel {
    /// The whole model as compact JSON.
    pub fn to_json(&self) -> String {
        Json::Obj(vec![
            ("generation", Json::UInt(self.generation)),
            ("view", Json::opt(self.view.as_ref(), InspectorView::json)),
            ("health", Json::opt(self.health.as_ref(), HealthView::json)),
        ])
        .to_string()
    }
}

impl InspectorView {
    /// The disclosed part alone as compact JSON: two principals with the
    /// same disclosure render it byte for byte the same.
    pub fn to_json(&self) -> String {
        self.json().to_string()
    }

    pub(crate) fn json(&self) -> Json {
        Json::Obj(vec![
            ("principal", Json::str(self.principal.diagnostic())),
            ("branch", Json::UInt(self.branch.get())),
            ("history", Json::arr(&self.history, commit_json)),
            ("branches", Json::arr(&self.branches, branch_json)),
            ("lines", Json::arr(&self.lines, line_json)),
            ("bookmarks", Json::arr(&self.bookmarks, line_json)),
            ("changes", Json::arr(&self.changes, change_json)),
            ("lagged", Json::UInt(self.lagged)),
            ("rows", Json::arr(&self.rows, RowView::json)),
            ("transactions", Json::arr(&self.transactions, tap_json)),
        ])
    }
}

impl HealthView {
    pub(crate) fn json(&self) -> Json {
        let (census, cache, budget, media) = (&self.census, &self.cache, &self.budget, &self.media);
        Json::Obj(vec![
            (
                "census",
                Json::Obj(vec![
                    ("sessions", Json::UInt(census.sessions)),
                    ("pinned_snapshots", Json::UInt(census.pinned_snapshots)),
                    ("workspace_gestures", Json::UInt(census.workspace_gestures)),
                    ("live_subscriptions", Json::UInt(census.live_subscriptions)),
                    (
                        "blob_staging_leases",
                        Json::UInt(census.blob_staging_leases),
                    ),
                    ("in_flight_effects", Json::UInt(census.in_flight_effects)),
                ]),
            ),
            (
                "cache",
                Json::Obj(vec![
                    ("frames", Json::usize(cache.frames)),
                    ("resident_bytes", Json::UInt(cache.resident_bytes)),
                    ("hits", Json::UInt(cache.hits)),
                    ("misses", Json::UInt(cache.misses)),
                    ("evictions", Json::UInt(cache.evictions)),
                ]),
            ),
            ("budget", budget_json(budget)),
            ("media", media_json(media)),
            ("tap_missed", Json::UInt(self.tap_missed)),
        ])
    }
}

fn commit_json(commit: &CommitView) -> Json {
    Json::Obj(vec![
        ("commit", Json::str(commit.commit.to_string())),
        ("kind", Json::str(format!("{:?}", commit.kind))),
        (
            "parents",
            Json::arr(&commit.parents, |parent| Json::str(parent.to_string())),
        ),
        ("at", Json::Int(commit.at.unix_micros())),
        ("summary", commit.summary.json()),
        ("actor", commit.actor.json()),
    ])
}

fn branch_json(branch: &BranchView) -> Json {
    Json::Obj(vec![
        ("name", Json::str(branch.name.clone())),
        ("branch", Json::UInt(branch.branch.get())),
        ("current", Json::Bool(branch.current)),
    ])
}

fn line_json(line: &LineView) -> Json {
    Json::Obj(vec![
        (
            "name",
            Json::opt(line.name.as_ref(), |name| Json::str(name.clone())),
        ),
        ("line", Json::UInt(line.line.get())),
        ("parent", Json::UInt(line.parent.get())),
        ("commit", Json::str(line.commit.to_string())),
    ])
}

pub(super) fn change_kind(kind: &ChangeKind) -> String {
    match kind {
        ChangeKind::Inserted => "inserted".to_owned(),
        ChangeKind::Updated { fields } => format!(
            "updated {:?}",
            fields.iter().map(|id| id.index()).collect::<Vec<_>>()
        ),
        ChangeKind::Removed => "removed".to_owned(),
    }
}

fn change_json(change: &RowChange) -> Json {
    Json::Obj(vec![
        ("entity", Json::str(change.entity.diagnostic())),
        ("row", Json::str(change.row)),
        ("kind", Json::str(change_kind(&change.kind))),
    ])
}

pub(super) fn outcome_text(outcome: &TapOutcome) -> String {
    match outcome {
        TapOutcome::Committed { kind, commit } => format!("{kind:?} {commit}"),
        TapOutcome::Refused { code, message } => format!("refused {code}: {message}"),
    }
}

fn tap_json(view: &TapView) -> Json {
    let work = |work: &WorkMetrics| {
        Json::Obj(vec![
            ("elapsed_micros", Json::UInt(work.elapsed_micros)),
            ("media", media_json(&work.media)),
        ])
    };
    let (outcome, code) = match &view.outcome {
        TapOutcome::Committed { .. } => ("committed", Json::Null),
        TapOutcome::Refused { code, .. } => ("refused", Json::str(*code)),
    };
    Json::Obj(vec![
        ("branch", Json::UInt(view.branch.get())),
        ("outcome", Json::str(outcome)),
        ("code", code),
        ("detail", Json::str(outcome_text(&view.outcome))),
        ("at", Json::opt(view.at, |at| Json::Int(at.unix_micros()))),
        ("summary", view.summary.json()),
        ("actor", view.actor.json()),
        ("work", Json::opt(view.work.as_ref(), work)),
    ])
}
