//! Commands in separate processes on one drive, as a shared workspace sees
//! them: some commit, some open as the writer when it is free and only warm
//! or read, and the rest only read. Each reads one whole revision.

use std::process::{Child, Command, Stdio};
use worth_query_host::SnapshotRead;

use worth_query_decl::EntityRef;
use worth_query_host::PinnedSnapshot;

use super::{
    create, fs, in_directory, open, reader, Acted, Doc, Docs, Drive, DriveEdit, EntityId,
    ExistingOnly, Home, Path, Run, HOME,
};

const ROLE: &str = "WORTH_SHARED_DRIVE_ROLE";
const DIR: &str = "WORTH_SHARED_DRIVE_DIR";
/// Enough rows that a cold read of them goes back to the page index.
const DOCS: i64 = 300;
const COMMITS: i64 = 40;

fn owner(home: &Home<Drive>) -> EntityId {
    worth_query_ops::OpsHome::new(home)
        .governance()
        .find_principal(b"owner")
        .unwrap()
        .0
}

/// The rows, which no command adds to or removes.
fn docs(pin: &PinnedSnapshot<Drive>) -> Vec<EntityRef<Doc>> {
    let mut page = pin.query(Docs).unwrap();
    let mut docs = Vec::new();
    loop {
        docs.extend(page.rows().iter().map(|row| row.id().unwrap()));
        let Some(cursor) = page.next().cloned() else {
            assert_eq!(docs.len() as i64, DOCS);
            return docs;
        };
        page = pin
            .query_with(Docs, worth_query_host::QueryOptions::After(&cursor))
            .unwrap();
    }
}

/// Opens, works until another process has published, and only then reads,
/// as a command that computes before its first read does. Every row carries
/// the revision that wrote it, and all agree.
fn revision(path: &Path, docs: &[EntityRef<Doc>], done: &Path) -> i64 {
    let published = || fs::read(path.join("manifest")).ok();
    let pin = reader(path).inspect_named(b"owner").unwrap();
    let before = published();
    while published() == before && !done.exists() {
        std::thread::yield_now();
    }
    let sizes: Vec<_> = (docs.iter())
        .map(|doc| pin.row(*doc).unwrap().size)
        .collect();
    assert!(sizes.iter().all(|size| *size == sizes[0]));
    sizes[0]
}

/// One writer turn if the lease is free: a commit, or only a checkpoint of
/// what is already there.
fn as_writer(path: &Path, commit: bool) -> bool {
    let home = match open(path, ExistingOnly, HOME) {
        Ok((home, _)) => home,
        Err(error) => {
            assert_eq!(error.spec().code, "STORE_WRITER_LOCKED");
            return false;
        }
    };
    if commit {
        let owner = owner(&home);
        let session = home.session(owner).unwrap();
        let pin = session.pin().unwrap();
        let ops = docs(&pin)
            .into_iter()
            .map(|doc| {
                let size = pin.row(doc).unwrap().size;
                crate::suite::fixture::DriveOp::SetDocSize {
                    doc,
                    size: size + 1,
                }
            })
            .collect();
        session
            .act(Run::fresh(DriveEdit {
                batch: crate::suite::fixture::DriveOps { ops },
            }))
            .and_then(Acted::executed)
            .unwrap();
    }
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    true
}

fn command(role: &str, path: &Path) {
    let done = path.with_extension("done");
    if role == "commit" {
        let mut commits = 0;
        while commits < COMMITS {
            commits += i64::from(as_writer(path, true));
        }
        return fs::write(done, []).unwrap();
    }
    let docs = docs(&reader(path).inspect_named(b"owner").unwrap());
    let mut seen = 0;
    loop {
        let last = done.exists();
        if role == "check" {
            as_writer(path, false);
        }
        let now = revision(path, &docs, &done);
        assert!(now >= seen, "a later open answered an older revision");
        seen = now;
        if last {
            return assert_eq!(seen, COMMITS);
        }
    }
}

#[test]
fn commands_sharing_a_drive_each_read_one_whole_revision() {
    if let Some(path) = std::env::var_os(DIR) {
        return command(&std::env::var(ROLE).unwrap(), Path::new(&path));
    }
    in_directory("shared", |path| {
        let (home, owner) = create(path);
        home.session(owner)
            .unwrap()
            .act(Run::fresh(DriveEdit {
                batch: crate::suite::fixture::DriveOps {
                    ops: (0..DOCS)
                        .map(|_| crate::suite::fixture::DriveOp::InsertDoc {
                            scope: None,
                            size: 0,
                        })
                        .collect(),
                },
            }))
            .and_then(Acted::executed)
            .unwrap();
        home.close().unwrap();
        // The writer lease lives as long as the home, not until its close.
        drop(home);
        let children: Vec<Child> = ["commit", "check", "check", "read", "read", "read", "read"]
            .into_iter()
            .map(|role| {
                Command::new(std::env::current_exe().unwrap())
                    .args(["--nocapture", "--exact", "suite::directory_open::read_only::processes::commands_sharing_a_drive_each_read_one_whole_revision"])
                    .env(ROLE, role)
                    .env(DIR, path)
                    .stdout(Stdio::null())
                    .spawn()
                    .unwrap()
            })
            .collect();
        let ended: Vec<_> = children
            .into_iter()
            .map(|mut child| child.wait().unwrap().success())
            .collect();
        assert!(ended.iter().all(|success| *success), "{ended:?}");
    });
}
