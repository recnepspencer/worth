//! The dock's state model: plain data a UI renders however it likes
//! (egui, HTML, a terminal), all of it disclosed by the inspecting session.
//! Home-wide figures are not here: they move with what a session may not
//! see, so they are read from the [`worth_query_host::Home`] by whoever
//! holds it.

use worth_query_host::{
    BranchId, ChangeKind, CommitId, EntityId, PurposeId, RowChange, Timestamp, TransactionKind,
};

use crate::field::{FieldCell, RowView};
use crate::json::Json;
use crate::panel::Panel;
use crate::tap::{TapOutcome, TapView};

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
    /// The purpose the session acts for, which decides what it may see.
    pub purpose: Option<PurposeId>,
    pub branch: BranchId,
    /// The branch history from its head, newest first, as far as the
    /// journal discloses it.
    pub history: Vec<CommitView>,
    pub branches: Vec<BranchView>,
    pub lines: Vec<LineView>,
    pub bookmarks: Vec<LineView>,
    /// The row changes delivered since the dock began following this
    /// viewer or its rights last moved, newest last.
    pub changes: Vec<RowChange>,
    /// Commits the change stream missed, and moves of the viewer's rights,
    /// that it resynchronized past.
    pub lagged: u64,
    /// The rows the app handed the dock, as their session disclosed them.
    pub rows: Vec<RowView>,
    /// How many more it handed over than the dock keeps.
    pub rows_dropped: usize,
    pub transactions: Vec<TapView>,
}

/// What the dock shows.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DockModel {
    /// Bumped whenever `view` is read or dropped: what the app derived from
    /// one generation is out of date in the next.
    pub generation: u64,
    /// `None` before the first refresh, and once nothing vouches for it: a
    /// refused refresh or a detach.
    pub view: Option<InspectorView>,
}

impl DockModel {
    /// The whole model as compact JSON.
    pub fn to_json(&self) -> String {
        Json::Obj(vec![
            ("generation", Json::UInt(self.generation)),
            ("view", Json::opt(self.view.as_ref(), InspectorView::json)),
        ])
        .to_string()
    }

    /// The model as tables, for a UI to draw.
    pub fn panels(&self) -> Vec<Panel> {
        match &self.view {
            Some(view) => view.panels(),
            None => vec![Panel::note("Nothing disclosed")],
        }
    }
}

impl InspectorView {
    /// The disclosed part alone as compact JSON: two principals with the
    /// same disclosure render it byte for byte the same.
    pub fn to_json(&self) -> String {
        self.json().to_string()
    }

    fn json(&self) -> Json {
        Json::Obj(vec![
            ("principal", Json::str(self.principal.to_string())),
            (
                "purpose",
                Json::opt(self.purpose, |purpose| Json::UInt(purpose.get().into())),
            ),
            ("branch", Json::UInt(self.branch.get())),
            ("history", Json::arr(&self.history, commit_json)),
            ("branches", Json::arr(&self.branches, branch_json)),
            ("lines", Json::arr(&self.lines, line_json)),
            ("bookmarks", Json::arr(&self.bookmarks, line_json)),
            ("changes", Json::arr(&self.changes, change_json)),
            ("lagged", Json::UInt(self.lagged)),
            ("rows", Json::arr(&self.rows, RowView::json)),
            ("rows_dropped", Json::usize(self.rows_dropped)),
            ("transactions", Json::arr(&self.transactions, tap_json)),
        ])
    }

    fn panels(&self) -> Vec<Panel> {
        let purpose = (self.purpose).map_or_else(String::new, |p| format!(" for {}", p.get()));
        let (principal, branch) = (self.principal, self.branch.get());
        let history = self.history.iter().map(|c| {
            vec![
                c.commit.to_string(),
                format!("{:?}", c.kind),
                c.summary.display().to_owned(),
                c.actor.display().to_owned(),
            ]
        });
        let transactions = self.transactions.iter().map(|t| {
            vec![
                outcome_text(&t.outcome),
                t.summary.display().to_owned(),
                t.actor.display().to_owned(),
                (t.elapsed_micros).map_or_else(String::new, |micros| micros.to_string()),
            ]
        });
        let changes = (self.changes.iter())
            .map(|c| vec![c.entity.to_string(), c.row.to_owned(), change_kind(&c.kind)]);
        let mut panels = vec![
            Panel::note(format!("principal {principal}{purpose} on branch {branch}")),
            Panel::new("History", &["commit", "kind", "summary", "actor"], history),
            Panel::new(
                "Transactions",
                &["outcome", "summary", "actor", "elapsed µs"],
                transactions,
            ),
            Panel::new("Row changes", &["entity", "row", "change"], changes),
        ];
        if self.lagged > 0 {
            panels.push(Panel::note(format!(
                "{} commits or moves of rights resynchronized past",
                self.lagged
            )));
        }
        panels.extend(self.rows.iter().map(row_panel));
        if self.rows_dropped > 0 {
            panels.push(Panel::note(format!(
                "{} more inspected rows not shown",
                self.rows_dropped
            )));
        }
        let branches = self.branches.iter().map(|b| {
            vec![
                b.name.clone(),
                b.branch.get().to_string(),
                b.current.to_string(),
            ]
        });
        let bookmarks = (self.bookmarks.iter())
            .map(|b| vec![b.name.clone().unwrap_or_default(), b.commit.to_string()]);
        panels.extend([
            Panel::new("Branches", &["name", "id", "current"], branches),
            Panel::new("Bookmarks", &["name", "commit"], bookmarks),
        ]);
        panels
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

fn row_panel(row: &RowView) -> Panel {
    let stale = match row.is_stale() {
        true => " (stale)",
        false => "",
    };
    Panel::new(
        format!("{} {}{stale}", row.row(), row.entity()),
        &["field", "value"],
        (row.fields().iter()).map(|(name, cell)| vec![name.clone(), cell.display().to_owned()]),
    )
}

fn change_kind(kind: &ChangeKind) -> String {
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
        ("entity", Json::str(change.entity.to_string())),
        ("row", Json::str(change.row)),
        ("kind", Json::str(change_kind(&change.kind))),
    ])
}

fn outcome_text(outcome: &TapOutcome) -> String {
    match outcome {
        TapOutcome::Committed { kind, commit } => format!("{kind:?} {commit}"),
        TapOutcome::Refused { code, message } => format!("refused {code}: {message}"),
    }
}

fn tap_json(view: &TapView) -> Json {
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
        ("elapsed_micros", Json::opt(view.elapsed_micros, Json::UInt)),
    ])
}
