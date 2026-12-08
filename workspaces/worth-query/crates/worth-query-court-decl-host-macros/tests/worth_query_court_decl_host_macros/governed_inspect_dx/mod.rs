//! D3: the governed dynamic inspector on a sprint board.
//!
//! The owner reads the whole product. A contractor browses the board and is
//! shown, of each kind a reach covers, only what it reaches through the sprint
//! it staffs: paired boards that differ only in tasks it does not reach answer
//! it alike, and a hidden task is as unavailable as a missing one.
mod access;
mod disclosure_court;
mod handler;
mod neighborhood_court;
mod paging_court;
mod parallel_disclosure;
mod pinned_basis_court;
mod program;
mod schema;
mod storage_scrub;

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::inspect::{
    DynamicEntityPage, DynamicEntityRow, DynamicFieldValue, InspectDenial,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;
use worth_query_host::facade::WorthQueryHostSession;

use program::{BoardHome, BoardProgram};
use schema::*;

type Session<'home> = WorthQueryHostSession<'home, BoardSchema, BoardProgram>;
type Page = Result<DynamicEntityPage, InspectDenial>;

/// Tasks the contractor's sprint plans, in no key order of their own.
const PUBLIC: [&str; 5] = ["UX-1", "OPS-2", "BUG-1", "OPS-1", "BUG-2"];
const PUBLIC_SPRINT: &str = "sprint-q4";
const SECRET_SPRINT: &str = "exec-secret";
/// The memo `OPS-1` cites, which has no key.
const MEMO: &str = "standup";

/// The confidential tasks of a board seeded with `secret` of them.
fn secret_tasks(secret: usize) -> impl Iterator<Item = String> {
    (0..secret).map(|at| format!("EXEC-{}", 201 + at))
}

/// A board on one medium.
struct Board {
    home: BoardHome,
    clock: WorthQueryAdmissionClock,
}

impl Board {
    /// A Memory board seeded with `secret` confidential tasks.
    fn open(secret: usize) -> Self {
        Self::open_at(None, secret)
    }

    /// A Directory board, whose commits are recorded durably.
    fn open_directory(label: &str) -> Self {
        let mut path =
            PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("governed-inspect-{label}"));
        path.set_extension(std::process::id().to_string());
        let _ = std::fs::remove_dir_all(&path);
        Self::open_at(Some(path), 0)
    }

    fn open_at(path: Option<PathBuf>, secret: usize) -> Self {
        let clock = WorthQueryAdmissionClock::system();
        let home = program::open(path.as_deref(), &clock, secret);
        Self { home, clock }
    }

    fn owner(&self) -> Session<'_> {
        self.session_of("owner")
    }

    fn contractor(&self) -> Session<'_> {
        self.session_of("contractor")
    }

    fn session_of(&self, subject: &str) -> Session<'_> {
        let principal = program::principal(&self.home, &self.clock, subject);
        self.home.session(principal)
    }

    /// The `(aspect, field)` columns the installed catalog declares on `owner`,
    /// an entity or a relation's payload, named `field`: the inspector's keys.
    fn columns(&self, owner: &str, field: &str) -> Vec<(String, String)> {
        let catalog = self.home.diagnostics().schema_catalog();
        let entities = catalog.entities.into_iter().filter(|e| e.name == owner);
        let relations = catalog.relations.into_iter().filter(|r| r.name == owner);
        let declared = entities.flat_map(|entity| entity.fields);
        let declared = declared.chain(relations.flat_map(|relation| relation.payload_fields));
        declared
            .filter(|column| column.name == field)
            .map(|column| (column.aspect, column.name))
            .collect()
    }

    /// The one column of `owner` named `field`.
    fn column(&self, owner: &str, field: &str) -> (String, String) {
        let columns = self.columns(owner, field);
        let [column] = &columns[..] else {
            panic!("one {owner} column is named {field}: {columns:?}");
        };
        column.clone()
    }

    /// The owner opens `task` in `sprint` on `branch`.
    fn open_task(&self, branch: Branch, sprint: &str, task: &str, points: u64) {
        let open = OpenTask {
            sprint: sprint.to_owned(),
            task: task.to_owned(),
            label: format!("opened-{task}"),
            points,
        };
        let session = self.owner().on_branch(branch);
        let opened = session.run_with_key(open, &next_key());
        opened.unwrap_or_else(|denial| panic!("the owner opens {task}: {denial:?}"));
    }

    /// The owner relabels `task` on `branch`.
    fn relabel(&self, branch: Branch, task: &str, label: &str) {
        let relabel = Relabel {
            task: task.to_owned(),
            label: label.to_owned(),
        };
        let session = self.owner().on_branch(branch);
        let relabelled = session.run_with_key(relabel, &next_key());
        relabelled.unwrap_or_else(|denial| panic!("the owner relabels {task}: {denial:?}"));
    }
}

/// An idempotency key no other action of the process uses.
fn next_key() -> u64 {
    static NEXT_KEY: AtomicU64 = AtomicU64::new(1);
    NEXT_KEY.fetch_add(1, Ordering::Relaxed)
}

fn limit(rows: usize) -> NonZeroUsize {
    NonZeroUsize::new(rows).expect("a limit of at least one")
}

/// Every page of `entity` the session is shown, `size` rows at a time, until
/// one is refused or no cursor follows.
fn every_page(session: &Session<'_>, entity: &str, size: usize) -> Vec<Page> {
    let inspect = session.inspect();
    let mut pages = Vec::new();
    let mut after = None;
    loop {
        let page = inspect.entities(entity, after.as_ref(), limit(size));
        after = page.as_ref().ok().and_then(|page| page.next_cursor.clone());
        pages.push(page);
        if after.is_none() {
            return pages;
        }
    }
}

/// The keys of every row of `pages`, in order.
fn keys(pages: &[Page]) -> Vec<String> {
    pages
        .iter()
        .flat_map(|page| page.as_ref().expect("the page is shown").rows.iter())
        .map(|row| row.key.clone())
        .collect()
}

/// The row keyed `key` of the whole of `entity` as the session is shown it.
fn row(session: &Session<'_>, entity: &str, key: &str) -> Option<DynamicEntityRow> {
    let page = session.inspect().entities(entity, None, limit(256));
    let page = page.expect("the entity is shown");
    page.rows.into_iter().find(|row| row.key == key)
}

fn text(value: &str) -> DynamicFieldValue {
    DynamicFieldValue::Text(value.to_owned())
}
