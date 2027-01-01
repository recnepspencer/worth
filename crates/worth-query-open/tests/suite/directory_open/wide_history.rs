//! A writer, a recovering editor and a final reader each open the drive
//! in a separate process. Only the acknowledged identities cross over.

use std::fs;
use std::path::Path;
use std::process::{self, Command};
use worth_query_ops::OpsSessionExt;

use worth_query_decl::{EntityId, EntityRef};
use worth_query_host::{CommitId, Session, SnapshotRead};
use worth_query_open::DirectoryMode::{CreateOnly, ExistingOnly};

use super::super::fixture::{
    directory::read, principal, Doc, Docs, Drive, DriveEdit, EDITOR, HOME,
};
use super::{in_directory, open};

const ROWS: usize = 1_024;
const EDITS: usize = 26;
const CUT: usize = 19;

#[derive(Clone, Copy, PartialEq)]
enum Recovery {
    Clean,
    Wal,
    Suffix,
}

#[test]
fn clean_close_preserves_wide_edits() {
    exercise("clean_close_preserves_wide_edits", Recovery::Clean);
}

#[test]
fn wal_alone_recovers_wide_edits() {
    exercise("wal_alone_recovers_wide_edits", Recovery::Wal);
}

#[test]
fn checkpoint_and_suffix_recover_wide_edits() {
    exercise("checkpoint_and_suffix_recover_wide_edits", Recovery::Suffix);
}

fn exercise(test: &str, recovery: Recovery) {
    const WRITE: &str = "WORTH_WRITE_WIDE_HISTORY";
    const EXTEND: &str = "WORTH_EXTEND_WIDE_HISTORY";
    if let Some(path) = std::env::var_os(WRITE) {
        write_history(Path::new(&path), recovery);
    }
    if let Some(path) = std::env::var_os(EXTEND) {
        reopen(Path::new(&path), recovery, EDITS);
        process::exit(42);
    }
    in_directory(test, |path| {
        // A libtest filter that missed the child exits zero.
        for (stage, expected) in [(WRITE, 41), (EXTEND, 42)] {
            let status = Command::new(std::env::current_exe().unwrap())
                .arg("--exact")
                .arg(format!("suite::directory_open::wide_history::{test}"))
                .env(stage, path)
                .status()
                .unwrap();
            assert_eq!(status.code(), Some(expected), "{stage}");
        }
        reopen(path, Recovery::Clean, EDITS + 1);
    });
}

fn resize(session: &Session<Drive>, docs: &[EntityRef<Doc>], edit: usize) -> CommitId {
    let ops = docs
        .iter()
        .enumerate()
        .map(|(index, &doc)| crate::suite::fixture::DriveOp::SetDocSize {
            doc,
            size: (edit * ROWS + index) as i64,
        })
        .collect();
    let (_, receipt) = session
        .observe_publication(|session| {
            session.act(DriveEdit {
                batch: crate::suite::fixture::DriveOps { ops },
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    receipt.commit().unwrap()
}

fn write_history(path: &Path, recovery: Recovery) -> ! {
    let (home, report) = open(path, CreateOnly, HOME).unwrap();
    assert!(report.created);
    let editor = principal(&home, "editor", EDITOR);
    let session = home.session(editor).unwrap();
    let (out, first) = session
        .observe_publication(|session| {
            session.act(DriveEdit {
                batch: crate::suite::fixture::DriveOps {
                    ops: (ROWS..2 * ROWS)
                        .map(|size| crate::suite::fixture::DriveOp::InsertDoc {
                            scope: None,
                            size: size as i64,
                        })
                        .collect(),
                },
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    let docs = out.docs;
    let mut commits = vec![first.commit().unwrap()];
    for edit in 2..=EDITS {
        commits.push(resize(&session, &docs, edit));
        if recovery == Recovery::Suffix && edit == CUT {
            worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        }
    }
    check(&session, &docs, &commits);
    // Keep the oracle beside the Directory, outside the store's files.
    let mut receipts = Vec::new();
    for doc in docs {
        receipts.extend(doc.id().to_le_bytes());
    }
    for commit in commits {
        receipts.extend(commit.to_bytes());
    }
    fs::write(path.with_extension("receipts"), receipts).unwrap();
    drop(session);
    if recovery == Recovery::Clean {
        home.close().unwrap();
    }
    // Leave the writer live in both WAL cases, bypassing its destructor.
    process::exit(41);
}

fn reopen(path: &Path, recovery: Recovery, edits: usize) {
    let bytes = fs::read(path.with_extension("receipts")).unwrap();
    let mut input = bytes.as_slice();
    let docs: Vec<_> = (0..ROWS)
        .map(|_| EntityRef::new(EntityId::from_le_bytes(read(&mut input))).unwrap())
        .collect();
    let commits: Vec<_> = (0..edits)
        .map(|_| CommitId::from_bytes(read(&mut input)))
        .collect();
    let (home, report) = open(path, ExistingOnly, HOME).unwrap();
    assert!(!report.created);
    assert_eq!(
        report.from_checkpoint,
        recovery != Recovery::Wal,
        "{report:?}"
    );
    assert_eq!(report.checkpoint_loads, 0);
    // Check the recovery path without assuming a record count for setup
    // or edits. The commit log below must match every acknowledged edit.
    assert_eq!(
        report.replayed > 0,
        recovery != Recovery::Clean,
        "{report:?}"
    );
    let (editor, _) = worth_query_ops::OpsHome::new(&home)
        .governance()
        .find_principal(b"editor")
        .unwrap();
    let session = home.session(editor).unwrap();
    check(&session, &docs, &commits);
    if edits == EDITS {
        let next = resize(&session, &docs, EDITS + 1);
        assert_ne!(next, commits[EDITS - 1]);
        let mut receipts = bytes;
        receipts.extend(next.to_bytes());
        fs::write(path.with_extension("receipts"), receipts).unwrap();
    }
    drop(session);
    home.close().unwrap();
}

fn check(session: &Session<Drive>, docs: &[EntityRef<Doc>], commits: &[CommitId]) {
    let pin = session.pin().unwrap();
    assert_eq!(pin.commit(), *commits.last().unwrap());
    let log = session.commit_log(None, commits.len()).unwrap();
    assert_eq!(log.records().len(), commits.len());
    for (record, expected) in log.records().iter().zip(commits.iter().rev()) {
        assert_eq!(record.commit(), *expected);
    }

    // Sizes are unique and ordered, so a duplicate cannot hide a missing row.
    let mut page = pin.query(Docs).unwrap();
    let mut seen = 0;
    loop {
        for row in page.rows() {
            assert_eq!(row.entity(), docs[seen].id());
            let size = row.value(Doc::SIZE).unwrap().present().unwrap();
            assert_eq!(size, (commits.len() * ROWS + seen) as i64);
            seen += 1;
        }
        let Some(cursor) = page.next() else { break };
        page = pin
            .query_with(Docs, worth_query_host::QueryOptions::After(cursor))
            .unwrap();
    }
    assert_eq!(seen, ROWS);
}
