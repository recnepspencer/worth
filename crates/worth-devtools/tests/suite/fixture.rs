//! A small task-desk program, its homes and principals. The owner reads,
//! writes and reveals across both scopes; the contractor reads the public
//! scope only, holds no grant on the branch itself, and sees no sensitive
//! field. Every test opens its own home.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use worth_devtools::TransactionTap;
use worth_query_decl::lowering::{encode_column, ChangedKey, WorthInvariant};
use worth_query_decl::{
    worth_program, Ability, BlobField, BoundedString, BranchAuthorization, EntityId, EntityRef,
    InlineBytes, RebacPolicy, Rights, Scope, ScopeKey, ScopeRows, SecretField, Timestamp,
    Violation, WorthBinaryValue, WorthEntity, WorthIndex, WorthScalar,
};
use worth_query_host::{
    Acted, Draft, Error, Grant, GrantTarget, Home, HomeId, KmsScope, Run, Session, StagedBlobId,
    MAIN,
};
use worth_query_open::{
    FsMedia, HomeConfig, LocalKmsProvider, ManualClock, Media, RamDisk, RamMedia,
};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
#[worth(name = "desk.task_title", max = 64)]
pub struct TaskTitle(BoundedString<64>);

impl std::fmt::Display for TaskTitle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, WorthEntity)]
#[worth(name = "desk.task")]
pub struct Task {
    pub title: TaskTitle,
    pub notes: Option<BoundedString<64>>,
    #[worth(sensitive)]
    pub budget: i64,
    pub pin: Option<SecretField<BoundedString<16>>>,
}

/// What an attachment's bytes decode as.
#[derive(Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "desk.sketch")]
pub struct Sketch {
    pub strokes: u32,
}

#[derive(Clone, WorthEntity)]
#[worth(name = "desk.attachment")]
pub struct Attachment {
    pub name: BoundedString<32>,
    pub file: Option<BlobField<Sketch>>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "desk.blocks", from = Task, to = Task, acyclic, no_self_edge)]
pub struct Blocks;

#[derive(WorthIndex)]
#[worth(name = "desk.tasks_by_title", on = Task, ordered(title))]
pub struct TasksByTitle;

/// Every task has a title.
pub struct TitledTasks;

impl ::worth_query_decl::__macro::WorthDeclaration for TitledTasks {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for TitledTasks {
    const NAME: &'static str = "desk.titled_tasks";
    type Entity = Task;

    fn prepare_scope(changed: ChangedKey<'_, Task>) -> Scope<Task> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Task>, rows: ScopeRows<'_, Task>) -> Result<(), Violation> {
        for row in rows.iter() {
            if row.get(Task::TITLE)?.as_str().is_empty() {
                return Err(Violation::new("a task needs a title"));
            }
        }
        Ok(())
    }
}

/// Inserts one task in either `PUBLIC` or `HIDDEN` scope.
#[worth_query_host::action(name = "desk.insert_task", writes(Task))]
pub fn insert_task(
    d: &mut Draft<'_, Desk, InsertTask>,
    hidden: bool,
    summary: Option<BoundedString<64>>,
    title: TaskTitle,
    budget: i64,
) -> Result<EntityRef<Task>, Error> {
    if let Some(s) = summary {
        d.summary(s.as_str());
    }
    let scope = if hidden { HIDDEN } else { PUBLIC };
    d.in_scope(scope).insert(Task {
        title,
        notes: None,
        budget,
        pin: None,
    })
}

/// Updates a task's budget.
#[worth_query_host::action(name = "desk.update_budget", writes(Task::BUDGET))]
pub fn update_budget(
    d: &mut Draft<'_, Desk, UpdateBudget>,
    task: EntityRef<Task>,
    budget: i64,
) -> Result<(), Error> {
    d.set(task, Task::BUDGET, budget)
}

/// Deletes a task.
#[worth_query_host::action(name = "desk.delete_task", writes(Task))]
pub fn delete_task(
    d: &mut Draft<'_, Desk, DeleteTask>,
    task: EntityRef<Task>,
) -> Result<(), Error> {
    d.delete(task)
}

/// Seals `PIN` into a task's secret field.
#[worth_query_host::action(name = "desk.seal_pin", subject = task, writes(Task::PIN))]
pub fn seal_task_pin(
    d: &mut Draft<'_, Desk, SealTaskPin>,
    task: EntityRef<Task>,
) -> Result<(), Error> {
    let keys = LocalKmsProvider::from_master_key([9; 32]);
    let scope =
        KmsScope::new("desk.task").map_err(|_| Error::unsupported("kms", "invalid kms scope"))?;
    d.seal(task, Task::PIN, &text(PIN), (&keys, &scope))
}

/// Encodes a staged blob id for passing into an installed action.
pub fn encode_staged(staged: &StagedBlobId) -> InlineBytes<64> {
    InlineBytes::new(encode_column(staged).expect("encode staged").as_bytes()).expect("fits")
}

/// Inserts an attachment row and attaches a staged blob in one commit.
#[worth_query_host::action(name = "desk.attach_sketch", writes(Attachment))]
pub fn attach_sketch(
    d: &mut Draft<'_, Desk, AttachSketch>,
    name: BoundedString<32>,
    staged_bytes: InlineBytes<64>,
) -> Result<(), Error> {
    let staged: StagedBlobId = worth_query_ops::decode_admitted(
        staged_bytes.as_bytes(),
        worth_query_ops::DecodeBudget::STORED,
    )
    .map_err(|_| Error::unsupported("staged", "invalid staged blob id"))?;
    let id = d.insert(Attachment { name, file: None })?;
    d.attach_blob(id, Attachment::FILE, staged)
}

worth_program! {
    pub struct Desk;
    name: "desk",
    version: 1,

    declare: [
        TitledTasks, TasksByTitle, Task, Attachment, Blocks,
        InsertTask, UpdateBudget, DeleteTask, SealTaskPin, AttachSketch,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub const PUBLIC: ScopeKey = ScopeKey::DEFAULT;
pub const HIDDEN: ScopeKey = ScopeKey::__from_raw_storage(1);
pub const HOME: HomeId = HomeId::from_bytes([42; 16]);
pub const PIN: &str = "4711";

pub fn config() -> HomeConfig {
    HomeConfig::new(
        HOME,
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000))),
        worth_query_open::CursorKey::new([7; 32]),
    )
    .birth_key(worth_query_open::BirthKey::new([19; 32]).expect("paired key"))
}

pub fn open_on(media: impl Media + 'static) -> Home<Desk> {
    worth_query_open::HomeBuilder::<Desk>::new(media, config())
        .open()
        .expect("the desk home opens")
        .0
}

pub fn ram_home() -> Home<Desk> {
    open_on(RamMedia::new(&RamDisk::new()))
}

fn grant<P: worth_query_decl::WorthProgram>(
    home: &Home<P>,
    (label, who): (&str, EntityId),
    abilities: &[Ability],
    target: GrantTarget,
) {
    let id = worth_query_host::grant_named(label.as_bytes());
    let rights = Rights::of(abilities);
    home.govern(|tx| tx.grant(&Grant::allow(id, who, rights, target)))
        .map(|_| ())
        .expect("grants");
}

/// The owner: every data right on both scopes, and on the main branch the
/// right to enter it, read its history, commit to it and fork it.
pub fn owner<P: worth_query_decl::WorthProgram>(home: &Home<P>) -> Session<P> {
    let who = home
        .govern(|tx| tx.set_principal(b"owner", true))
        .map(|(answer, _)| answer)
        .expect("registers");
    let all = [
        Ability::Read,
        Ability::ReadSensitive,
        Ability::Write,
        Ability::Reveal,
    ];
    grant(
        home,
        ("owner@public", who),
        &all,
        GrantTarget::Scope(PUBLIC),
    );
    grant(
        home,
        ("owner@hidden", who),
        &all,
        GrantTarget::Scope(HIDDEN),
    );
    grant(
        home,
        ("owner@main", who),
        &[
            Ability::Enter,
            Ability::Commit,
            Ability::Fork,
            Ability::Read,
        ],
        GrantTarget::Branch(MAIN),
    );
    home.session(who).expect("a session")
}

/// The contractor: `Read` on the public scope's rows and the right to enter
/// the main branch, nothing else.
pub fn contractor<P: worth_query_decl::WorthProgram>(home: &Home<P>) -> Session<P> {
    let who = home
        .govern(|tx| tx.set_principal(b"contractor", true))
        .map(|(answer, _)| answer)
        .expect("registers");
    grant(
        home,
        ("contractor@public", who),
        &[Ability::Read],
        GrantTarget::Scope(PUBLIC),
    );
    grant(
        home,
        ("contractor@main", who),
        &[Ability::Enter],
        GrantTarget::Branch(MAIN),
    );
    home.session(who).expect("a session")
}

pub fn text<const N: usize>(value: &str) -> BoundedString<N> {
    BoundedString::new(value).expect("bounded text")
}

pub fn task(title: &str, budget: i64) -> Task {
    Task {
        title: TaskTitle::new(title).expect("bounded title"),
        notes: None,
        budget,
        pin: None,
    }
}

/// Inserts `row` in `scope` as one summarized batch.
pub fn insert_in(
    session: &Session<Desk>,
    scope: ScopeKey,
    summary: &str,
    row: Task,
) -> EntityRef<Task> {
    let inserted = session.act(Run::fresh(InsertTask {
        hidden: scope == HIDDEN,
        summary: Some(text(summary)),
        title: row.title,
        budget: row.budget,
    }));
    inserted
        .and_then(Acted::executed)
        .expect("the insert commits")
        .0
}

/// Runs an insert of a task titled `title` through `tap`, labelled and
/// summarized `title`; an empty title is refused by `TitledTasks`.
pub fn tapped_insert(
    tap: &TransactionTap<Desk>,
    session: &Session<Desk>,
    title: &str,
) -> Result<(), Error> {
    let row = task(title, 1);
    tap.run(session, title, |s| {
        s.act(Run::fresh(InsertTask {
            hidden: false,
            summary: Some(text(title)),
            title: row.title.clone(),
            budget: row.budget,
        }))
        .and_then(Acted::executed)
        .map(|_| ())
    })
}

/// Seals `PIN` into the task's secret field.
pub fn seal_pin(session: &Session<Desk>, task: EntityRef<Task>) {
    session
        .act(Run::fresh(SealTaskPin { task }))
        .and_then(Acted::executed)
        .expect("seals");
}

/// Held by every test that works in a directory. Those tests take the
/// directory's writer lock and spawn the CLI; a child process spawned on
/// one test thread can briefly hold descriptors open on another, so a lock
/// that test just released could still read as held.
static DIRECTORY_TESTS: Mutex<()> = Mutex::new(());

/// A fresh directory for one test, removed when dropped; while it lives no
/// other directory test runs.
pub struct TempDir(
    pub PathBuf,
    #[expect(dead_code, reason = "held only to be dropped with the directory")]
    MutexGuard<'static, ()>,
);

impl TempDir {
    pub fn new(test: &str) -> Self {
        let alone = DIRECTORY_TESTS
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // Archive custody rejects symlink ancestors. On macOS the system
        // temporary directory commonly starts at /var -> /private/var.
        let parent = std::env::temp_dir();
        #[cfg(unix)]
        let parent = parent.canonicalize().expect("physical temporary directory");
        let path = parent.join(format!("worth-devtools-{}-{test}", std::process::id()));
        if path.exists() {
            std::fs::remove_dir_all(&path).expect("clears a stale directory");
        }
        Self(path, alone)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            assert!(
                error.kind() == std::io::ErrorKind::NotFound,
                "cleanup: {error}"
            );
        }
    }
}

/// A closed directory home holding two tasks and one attachment whose
/// blob spans two chunks; returns the blob's length.
pub fn closed_directory_home(dir: &TempDir) -> u64 {
    let home = open_on(FsMedia::open(&dir.0).expect("directory media"));
    let session = owner(&home);
    insert_in(&session, PUBLIC, "first", task("first", 1));
    insert_in(&session, PUBLIC, "second", task("second", 2));
    let mut upload = session.upload_blob().expect("an upload");
    let bytes: Vec<u8> = (0..100_000u32)
        .map(|at| u8::try_from(at % 251).expect("a byte"))
        .collect();
    upload.push(&bytes).expect("pushes");
    let length = u64::try_from(bytes.len()).expect("length");
    let staged = upload.commit().expect("commits the upload");
    session
        .act(Run::fresh(AttachSketch {
            name: text("sketch"),
            staged_bytes: encode_staged(&staged),
        }))
        .and_then(Acted::executed)
        .expect("attaches");
    drop(session);
    home.close().expect("the home closes cleanly");
    length
}

/// Runs the CLI with `args`; returns its exit code and standard output.
pub fn cli(args: &[&str]) -> (i32, String) {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_worth-devtools"))
        .args(args)
        .output()
        .expect("the CLI runs");
    let code = output.status.code().expect("the CLI exits with a code");
    (
        code,
        String::from_utf8(output.stdout).expect("UTF-8 output"),
    )
}

/// Every file under `root` with its bytes, in path order.
pub fn snapshot(root: &std::path::Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("reads the directory") {
            let path = entry.expect("an entry").path();
            match path.is_dir() {
                true => pending.push(path),
                false => {
                    let bytes = std::fs::read(&path).expect("reads a file");
                    files.push((path, bytes));
                }
            }
        }
    }
    files.sort();
    files
}
