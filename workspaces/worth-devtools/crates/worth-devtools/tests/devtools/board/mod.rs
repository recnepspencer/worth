//! A sprint board on a Directory Home: an owner who governs every branch and
//! a contractor who browses one sprint, with the actions the courts drive.
mod access;
mod actions;
mod handler;
mod program;
mod schema;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::branches::{
    BranchName, BranchRequestKey, MergeReviewId, ProposeOutcome,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;
use worth_query_host::facade::DEFAULT_HOST_EXECUTION_POLICY;
use worth_query_host::{Home, Session};

pub use access::{BLOCKS_CLOSURE, BLOCKS_DEPTH};
pub use handler::HOURS_NOT_POSITIVE;
pub use program::{BoardProgram, PUBLIC_SPRINT, SECRET_TASK};
use schema::{LogHours, OpenTask, Relabel};

pub struct Board {
    pub home: Home<BoardProgram>,
    pub clock: WorthQueryAdmissionClock,
    pub path: PathBuf,
}

impl Board {
    /// A fresh board in its own directory under the target's temp dir.
    pub fn open(label: &str) -> Self {
        let dir = format!("worth-devtools-{label}-{}", std::process::id());
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(dir);
        let _ = std::fs::remove_dir_all(&path);
        let clock = WorthQueryAdmissionClock::system();
        let home = program::open(&path, &clock);
        Self { home, clock, path }
    }

    /// Retires the Home and opens its directory again, cold.
    pub fn reopen(self) -> Self {
        let Self { home, clock, path } = self;
        let retired = home.retire(DEFAULT_HOST_EXECUTION_POLICY);
        retired.unwrap_or_else(|denial| panic!("the board Home retires: {denial:?}"));
        let home = program::open(&path, &clock);
        Self { home, clock, path }
    }

    pub fn owner(&self) -> Session<'_, BoardProgram> {
        self.session_of("owner")
    }

    pub fn contractor(&self) -> Session<'_, BoardProgram> {
        self.session_of("contractor")
    }

    fn session_of(&self, subject: &str) -> Session<'_, BoardProgram> {
        let principal = program::local_principal(subject);
        self.home
            .local_session(principal, &self.clock)
            .unwrap_or_else(|denial| panic!("{subject} opens a session: {denial:?}"))
    }

    /// The branch an owner's session serves.
    pub fn main(&self) -> Branch {
        self.owner().branch()
    }

    /// The owner opens `task` in the public sprint on `branch`.
    pub fn open_task(&self, branch: Branch, task: &str) {
        let open = OpenTask {
            sprint: PUBLIC_SPRINT.to_owned(),
            task: task.to_owned(),
            label: format!("label-{task}"),
        };
        let opened = self.owner().on_branch(branch).run_with_key(open, &next_key());
        opened.unwrap_or_else(|denial| panic!("the owner opens {task}: {denial:?}"));
    }

    /// The owner relabels `task` on `branch` with a plain `run`.
    pub fn relabel(&self, branch: Branch, task: &str, label: &str) {
        let relabel = Relabel { task: task.to_owned(), label: label.to_owned() };
        let relabelled = self.owner().on_branch(branch).run(relabel);
        relabelled.unwrap_or_else(|denial| panic!("the owner relabels {task}: {denial:?}"));
    }

    pub fn log_hours(&self, branch: Branch, task: &str, hours: i64) {
        let log = LogHours { task: task.to_owned(), hours };
        let logged = self.owner().on_branch(branch).run_with_key(log, &next_key());
        logged.unwrap_or_else(|denial| panic!("the owner logs hours on {task}: {denial:?}"));
    }

    /// The owner logs no hours, which the handler refuses by its domain code.
    pub fn log_no_hours(&self, branch: Branch, task: &str) {
        let log = LogHours { task: task.to_owned(), hours: 0 };
        let refused = self.owner().on_branch(branch).run_with_key(log, &next_key());
        assert!(refused.is_err(), "logging no hours is refused");
    }

    /// A revoked member tries to relabel `task`.
    pub fn revoked_relabels(&self, task: &str) {
        let relabel = Relabel { task: task.to_owned(), label: "revoked".to_owned() };
        assert!(self.session_of("revoked").run(relabel).is_err(), "a revoked member may not relabel");
    }

    /// Cuts `name` from the head of `from`.
    pub fn cut(&self, from: Branch, name: &str) -> Branch {
        let session = self.owner();
        let branches = session.branches();
        let head = branches.observe(from).expect("the head is observed");
        let name = BranchName::new(name).expect("a branch name");
        branches
            .create_branch(from, &name, head.revision())
            .expect("a branch at the head")
            .branch()
    }

    /// Proposes merging `from` into `into`, which conflicts; the durable
    /// review stays open.
    pub fn propose_conflicting_merge(&self, into: Branch, from: Branch) -> MergeReviewId {
        let session = self.owner();
        let branches = session.branches();
        let head = branches.observe(into).expect("the head is observed").revision();
        let key = BranchRequestKey::new("devtools-review").expect("a request key");
        match branches.propose_merge(into, head, from, key) {
            Ok(ProposeOutcome::Conflicted(review)) => review.id(),
            Ok(_) => panic!("the merge conflicts"),
            Err(denial) => panic!("the merge is proposed: {denial:?}"),
        }
    }
}

/// An idempotency key no other action of the process uses.
fn next_key() -> u64 {
    static NEXT_KEY: AtomicU64 = AtomicU64::new(1);
    NEXT_KEY.fetch_add(1, Ordering::Relaxed)
}
