//! Directory snapshots coexist with a live writer, without recovery writes.
mod capabilities;
mod governed;
mod processes;
mod warm_memos;
use super::super::fixture::{entrant, grant, SeenSize};
use super::{
    config, image, in_directory, initial_owner, open, CreateOnly, Doc, Docs, Drive, DriveEdit,
    ExistingOnly, Home, Path, Run, HOME,
};
use crate::suite::fixture::sized;
use crate::suite::one_job::{AskOnce, SaveOnce};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::sync::Barrier;
use worth_query_decl::{Ability, EntityId};
use worth_query_host::{Acted, Error, GrantTarget, PinnedSnapshot, SnapshotRead};
use worth_query_open::IsolatedHome;

fn create(path: &Path) -> (Home<Drive>, EntityId) {
    let (home, _) = sized(worth_query_open::HomeBuilder::<Drive>::directory(
        path,
        CreateOnly,
        config(HOME),
    ))
    .initial_owner(b"owner", initial_owner::grants())
    .open()
    .unwrap();
    let owner = worth_query_ops::OpsHome::new(&home)
        .governance()
        .find_principal(b"owner")
        .unwrap()
        .0;
    (home, owner)
}

fn reader(path: &Path) -> IsolatedHome<Drive> {
    sized(worth_query_open::HomeBuilder::directory(
        path,
        ExistingOnly,
        config(HOME),
    ))
    .open_read_only()
    .unwrap()
}

pub(super) fn unchanged(path: &Path, inspect: impl FnOnce()) {
    let before = image(path);
    let metadata = || {
        before
            .keys()
            .map(|p| {
                let m = fs::metadata(p).unwrap();
                (m.len(), m.modified().unwrap())
            })
            .collect::<Vec<_>>()
    };
    let times = metadata();
    inspect();
    assert_eq!(times, metadata());
    let after = image(path);
    for (name, bytes) in &before {
        assert_eq!(
            bytes.as_ref().map(Sha256::digest),
            after.get(name).unwrap().as_ref().map(Sha256::digest),
            "{name:?}"
        );
    }
    assert_eq!(before, after);
}

#[test]
fn readers_share_a_live_directory_without_writes_or_extra_authority() {
    in_directory("readers", |path| {
        assert!(sized(worth_query_open::HomeBuilder::<Drive>::directory(
            path,
            ExistingOnly,
            config(HOME)
        ))
        .open_read_only()
        .is_err());
        assert!(!path.exists());
        let (home, owner) = create(path);
        let guest = entrant(&home, "guest");
        let stranger = home
            .govern(|tx| tx.set_principal(b"stranger", true))
            .unwrap()
            .0;
        let (doc, _) = home
            .session(owner)
            .unwrap()
            .act(Run::fresh(crate::suite::fixture::InsertDoc { size: 41 }))
            .and_then(Acted::executed)
            .unwrap();
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        unchanged(path, || {
            let first = reader(path);
            let second = reader(path);
            assert_eq!(
                open(path, ExistingOnly, HOME).err().unwrap().spec().code,
                "STORE_WRITER_LOCKED"
            );
            assert!(home.session(stranger).unwrap().pin().is_err());
            assert!(second.inspect(stranger).is_err());
            assert!(second
                .inspect(guest)
                .unwrap()
                .query(Docs)
                .unwrap()
                .rows()
                .is_empty());
            let pin = first.inspect_named(b"owner").unwrap();
            assert_eq!(pin.principal(), owner);
            for key in [b"stranger".as_slice(), b"unknown"] {
                assert!(matches!(
                    first.inspect_named(key),
                    Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"));
            }
            assert!(worth_query_ops::OpsHome::new(&home)
                .memo_writer()
                .save::<SeenSize>(&pin, doc)
                .is_err());
            for _ in 0..2 {
                assert_eq!(pin.once::<SeenSize>(doc).unwrap(), 41);
            }
            drop(pin);
            first.close().unwrap();
            second.close().unwrap();
        });
        let snapshot = reader(path);
        let held = snapshot.inspect_named(b"owner").unwrap();
        assert_eq!(held.row(doc).unwrap().size, 41);
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .deactivate_principal(owner)
            .unwrap();
        assert!(held.row(doc).is_err());
        assert!(snapshot.inspect_named(b"owner").is_err());
        assert!(matches!(
            reader(path).inspect_named(b"owner"),
            Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"));
    });
}

#[test]
fn hidden_branch_names_and_their_deletion_are_indistinguishable_from_absence() {
    in_directory("branch-disclosure", |path| {
        let (home, owner) = create(path);
        let writer = home.session(owner).unwrap();
        let visible = writer.branches().create("work/public").unwrap();
        let governance = worth_query_ops::OpsHome::new(&home).governance();
        let guest = home
            .govern(|tx| tx.set_principal(b"guest", true))
            .unwrap()
            .0;
        grant(
            &home,
            ("public", guest),
            &[Ability::Merge],
            GrantTarget::Branch(visible),
        );
        let session = home.session(guest).unwrap();
        let expected = session.branches().list("").unwrap();
        assert_eq!(expected, [("work/public".to_owned(), visible)]);
        let check = |snapshot: &IsolatedHome<Drive>| {
            let listed = snapshot.list_branches(guest, "").unwrap();
            assert_eq!(listed, expected);
            assert_eq!(listed, session.branches().list("").unwrap());
            assert_eq!(
                snapshot.lookup_branch(guest, "work/public").unwrap(),
                visible
            );
            assert!(snapshot
                .list_branches(guest, "work/private")
                .unwrap()
                .is_empty());
            let absent = session.branches().lookup("missing").unwrap_err();
            let hidden = snapshot.lookup_branch(guest, "work/private").unwrap_err();
            assert_eq!(format!("{hidden:?}"), format!("{absent:?}"));
        };
        unchanged(path, || check(&reader(path)));
        let hidden = writer.branches().create("work/private").unwrap();
        grant(
            &home,
            ("delete", owner),
            &[Ability::Delete],
            GrantTarget::Branch(hidden),
        );
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        let held = reader(path);
        unchanged(path, || {
            assert_eq!(held.lookup_branch(owner, "work/private").unwrap(), hidden);
            check(&held);
        });
        let missing = worth_query_host::BranchId::new(u64::MAX);
        let unknown = governance.find_principal(b"unknown").unwrap().0;
        let compare = || {
            let head = held.inspect_branch(guest, visible).unwrap().commit();
            assert!(held.inspect_at(guest, visible, head).is_ok());
            for branch in [hidden, missing] {
                governed::concealed(&held, guest, branch, visible);
                governed::concealed(&held, unknown, branch, visible);
                assert!(matches!(
                    held.inspect_at(guest, branch, head),
                    Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"));
            }
        };
        unchanged(path, compare);
        writer.branches().delete("work/private").unwrap();
        unchanged(path, compare);
        unchanged(path, || {
            check(&held);
            check(&reader(path));
        });
        governance.deactivate_principal(guest).unwrap();
        unchanged(path, || {
            for branch in [visible, hidden, missing] {
                governed::concealed(&held, guest, branch, visible);
                governed::concealed(&held, unknown, branch, visible);
            }
            assert!(held.list_branches(guest, "").unwrap().is_empty())
        });
    });
}

#[test]
fn a_concurrent_open_observes_both_edits_of_each_commit_together() {
    in_directory("atomic-readers", |path| {
        let (home, owner) = create(path);
        let session = home.session(owner).unwrap();
        let seeded = session
            .act(Run::fresh(DriveEdit {
                batch: crate::suite::fixture::DriveOps {
                    ops: vec![
                        crate::suite::fixture::DriveOp::InsertDoc {
                            scope: None,
                            size: 0,
                        },
                        crate::suite::fixture::DriveOp::InsertDoc {
                            scope: None,
                            size: 0,
                        },
                    ],
                },
            }))
            .and_then(Acted::executed)
            .unwrap()
            .0;
        let [left, right] = [seeded.docs[0], seeded.docs[1]];
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        let start = Barrier::new(3);
        let observe = || {
            let pin = reader(path).inspect(owner).unwrap();
            let n = pin.row(left).unwrap().size;
            assert_eq!(pin.row(right).unwrap().size, -n);
            n
        };
        for n in 1..=12 {
            std::thread::scope(|scope| {
                let read = || {
                    start.wait();
                    let seen = observe();
                    assert!(seen == n - 1 || seen == n);
                };
                scope.spawn(read);
                scope.spawn(read);
                start.wait();
                session
                    .act(Run::fresh(DriveEdit {
                        batch: crate::suite::fixture::DriveOps {
                            ops: vec![
                                crate::suite::fixture::DriveOp::SetDocSize { doc: left, size: n },
                                crate::suite::fixture::DriveOp::SetDocSize {
                                    doc: right,
                                    size: -n,
                                },
                            ],
                        },
                    }))
                    .and_then(Acted::executed)
                    .unwrap();
                worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
            });
        }
        assert_eq!(observe(), 12);
    });
}

#[test]
fn a_held_pin_reads_its_cold_rows_after_checkpoints_replace_them() {
    in_directory("retired-pages", |path| {
        let (home, owner) = create(path);
        let session = home.session(owner).unwrap();
        let docs = session
            .act(Run::fresh(DriveEdit {
                batch: crate::suite::fixture::DriveOps {
                    ops: (0..300)
                        .map(|_| crate::suite::fixture::DriveOp::InsertDoc {
                            scope: None,
                            size: 41,
                        })
                        .collect(),
                },
            }))
            .and_then(Acted::executed)
            .unwrap()
            .0
            .docs;
        let sizes = |pin: &PinnedSnapshot<Drive>| {
            let sizes = docs.iter().map(|doc| pin.row(*doc).unwrap().size);
            sizes.collect::<BTreeSet<_>>()
        };
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        let indexes = || {
            let files = fs::read_dir(path.join("pages")).unwrap();
            files
                .filter(|file| {
                    let name = file.as_ref().unwrap().file_name();
                    name.to_string_lossy().starts_with("index-")
                })
                .count()
        };
        // Leave the rows cold until their page index has been replaced.
        let held = reader(path).inspect(owner).unwrap();
        for size in 42..52 {
            session
                .act(Run::fresh(DriveEdit {
                    batch: crate::suite::fixture::DriveOps {
                        ops: docs
                            .iter()
                            .map(|&doc| crate::suite::fixture::DriveOp::SetDocSize { doc, size })
                            .collect(),
                    },
                }))
                .and_then(Acted::executed)
                .unwrap();
            worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        }
        unchanged(path, || {
            assert_eq!(sizes(&held), BTreeSet::from([41]));
            let latest = reader(path).inspect(owner).unwrap();
            assert_eq!(sizes(&latest), BTreeSet::from([51]));
        });
        assert_eq!(indexes(), 2);
        drop(held);
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        assert_eq!(indexes(), 1);
    });
}

#[test]
fn cold_inspection_ignores_unpublished_and_torn_frames_without_repair() {
    in_directory("torn-reader", |path| {
        let (home, owner) = create(path);
        let manifest = fs::read(path.join("manifest")).unwrap();
        let tail = fs::read(path.join("durable_tail")).ok();
        home.session(owner)
            .unwrap()
            .act(Run::fresh(crate::suite::fixture::InsertDoc { size: 99 }))
            .and_then(Acted::executed)
            .unwrap();
        drop(home);
        assert_eq!(
            reader(path)
                .inspect(owner)
                .unwrap()
                .query(Docs)
                .unwrap()
                .rows()
                .len(),
            1
        );
        // Crash after appending but before publishing coverage. Test both
        // a valid unacknowledged frame and a partial final frame.
        fs::write(path.join("manifest"), manifest).unwrap();
        match tail {
            Some(bytes) => fs::write(path.join("durable_tail"), bytes).unwrap(),
            None => drop(fs::remove_file(path.join("durable_tail"))),
        }
        let wal = fs::read_dir(path.join("wal"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let inspect = || {
            assert!(reader(path)
                .inspect(owner)
                .unwrap()
                .query(Docs)
                .unwrap()
                .rows()
                .is_empty());
        };
        unchanged(path, inspect);
        let len = fs::metadata(&wal).unwrap().len();
        fs::OpenOptions::new()
            .write(true)
            .open(&wal)
            .unwrap()
            .set_len(len - 1)
            .unwrap();
        unchanged(path, inspect);
    });
}

#[test]
fn a_pinned_catalog_withholds_only_the_names_the_writer_withdrew() {
    in_directory("catalog-withdrawal", |path| {
        let (home, owner) = create(path);
        let writer = home.session(owner).unwrap();
        let kept = writer.branches().create("work/kept").unwrap();
        let gone = writer.branches().create("work/gone").unwrap();
        grant(
            &home,
            ("remove", owner),
            &[Ability::Delete],
            GrantTarget::Branch(gone),
        );
        let snapshot = reader(path);
        assert_eq!(snapshot.list_branches(owner, "work/").unwrap().len(), 2);
        writer.branches().delete("work/gone").unwrap();
        writer.branches().create("work/later").unwrap();
        assert_eq!(
            snapshot.list_branches(owner, "work/").unwrap(),
            [("work/kept".to_owned(), kept)]
        );
    });
}
