//! A drive owner creates and enrolls once. Opening an existing drive must
//! never turn absence or incompatible storage into a new drive.

mod branch_deletion;
mod enrollment_wire;
mod foreign_home;
mod initial_owner;
mod owner_recovery;
mod read_only;
mod trace;
mod wide_history;

use crate::suite::fixture::sized;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Barrier;

use worth_query_decl::AuthChallengePolicy;
use worth_query_host::DirectoryMode::{CreateOnly, ExistingOnly};
use worth_query_host::{
    CursorKey, DirectoryMode, Error, FsMedia, Home, HomeConfig, HomeId, OpenReport,
    PrincipalStatus, Run, SnapshotRead,
};

use super::fixture::{clock, Doc, Docs, Drive, DriveEdit, HOME};

fn config(id: HomeId) -> HomeConfig {
    HomeConfig::new(id, clock(), CursorKey::new([7; 32]))
}

fn open(path: &Path, mode: DirectoryMode, id: HomeId) -> Result<(Home<Drive>, OpenReport), Error> {
    sized(Home::<Drive>::directory(path, mode, config(id))).open()
}

pub(super) fn in_directory(name: &str, test: impl FnOnce(&Path)) {
    let parent =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("drive-{name}-{}", std::process::id()));
    fs::create_dir(&parent).unwrap();
    test(&parent.join("home"));
    fs::remove_dir_all(parent).unwrap();
}

/// The declaration digest in a real backup of this directory.
pub(super) fn layout_digest(
    path: &Path,
    storage: &Home<impl worth_query_decl::WorthProgram>,
    attempt: u8,
) -> [u8; 32] {
    use worth_query_host::{BackupArchive, BackupRequest, RecoveryLimits};
    let request = BackupRequest {
        attempt: [attempt; 32],
        deployment: [1; 32],
        limits: RecoveryLimits::default(),
    };
    let mut archive = BackupArchive::create(path.with_extension(attempt.to_string())).unwrap();
    storage
        .backup(&mut archive, request)
        .unwrap()
        .cut
        .declarations
}

// Include empty directories and the lock file. Missing and empty differ.
pub(super) fn image(path: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut files = BTreeMap::new();
    if path.is_dir() {
        files.insert(path.to_owned(), None);
        for entry in fs::read_dir(path).unwrap() {
            files.extend(image(&entry.unwrap().path()));
        }
    } else if path.try_exists().unwrap() {
        // Windows denies even an EOF read while the creator holds the lock.
        // Zero length proves the entire contents without reading through it.
        let bytes = if fs::metadata(path).unwrap().len() == 0 {
            Vec::new()
        } else {
            fs::read(path).unwrap()
        };
        files.insert(path.to_owned(), Some(bytes));
    }
    files
}

fn refused(path: &Path, mode: DirectoryMode, id: HomeId, code: &str) {
    let before = image(path);
    for _ in 0..2 {
        let error = open(path, mode, id).err().expect("must refuse");
        assert_eq!(error.spec().code, code);
        let after = image(path);
        let changed: Vec<_> = before
            .keys()
            .chain(after.keys().filter(|k| !before.contains_key(*k)))
            .filter(|file| before.get(*file) != after.get(*file))
            .collect();
        assert!(changed.is_empty(), "{code} changed {changed:?}");
    }
}

#[test]
fn missing_empty_and_incompatible_directories_are_preserved() {
    in_directory("refusals", |path| {
        let unbound = config(HOME).fresh_auth(AuthChallengePolicy::new(60_000_000));
        assert!(matches!(
            sized(Home::<Drive>::directory(path, CreateOnly, unbound)).open(),
            Err(Error::Unsupported {
                item: "fresh_auth",
                ..
            })
        ));
        assert!(!path.exists());
        refused(path, ExistingOnly, HOME, "STORE_NOT_FOUND");
        assert!(!path.exists());
        fs::create_dir(path).unwrap();
        refused(path, ExistingOnly, HOME, "STORE_NOT_FOUND");
        fs::write(path.join("unrelated"), b"keep").unwrap();
        refused(path, CreateOnly, HOME, "STORE_DIRECTORY_OCCUPIED");
        fs::write(path.join("lock"), []).unwrap();
        refused(path, ExistingOnly, HOME, "STORE_NOT_FOUND");
        fs::write(path.join("manifest"), b"not a store").unwrap();
        refused(path, ExistingOnly, HOME, "STORE_CORRUPT");
        refused(path, CreateOnly, HOME, "STORE_DIRECTORY_OCCUPIED");
    });
}

#[test]
fn ordinary_and_explicit_opens_share_the_lock_and_checkpoint() {
    in_directory("ordinary", |path| {
        let (home, report) = sized(Home::<Drive>::builder(
            FsMedia::open(path).unwrap(),
            config(HOME),
        ))
        .open()
        .unwrap();
        assert!(report.created);
        home.govern(|tx| tx.set_principal(b"owner", true)).unwrap();
        home.checkpoint().unwrap();
        refused(path, ExistingOnly, HOME, "STORE_WRITER_LOCKED");
        drop(home);
        refused(
            path,
            ExistingOnly,
            HomeId::from_bytes([17; 16]),
            "STORE_FOREIGN_HOME",
        );
        refused(path, CreateOnly, HOME, "STORE_DIRECTORY_OCCUPIED");
        let (home, report) = open(path, ExistingOnly, HOME).unwrap();
        let before = image(path);
        assert!(!report.created && report.from_checkpoint && !report.writer_active);
        assert_eq!(report.epoch, 2);
        assert_eq!(
            home.governance().find_principal(b"owner").unwrap().1,
            PrincipalStatus::Active
        );
        drop(home);
        assert_eq!(image(path), before);
    });
}

#[test]
fn incompatible_page_index_refuses_before_repair_or_epoch_reservation() {
    in_directory("index", |path| {
        let (home, _) = open(path, CreateOnly, HOME).unwrap();
        home.checkpoint().unwrap();
        drop(home);
        let pages = path.join("pages");
        let index = fs::read_dir(&pages)
            .unwrap()
            .map(Result::unwrap)
            .find(|entry| entry.file_name().to_string_lossy().starts_with("index-"))
            .unwrap();
        let valid = fs::read(index.path()).unwrap();
        fs::write(index.path(), b"invalid index").unwrap();
        fs::write(pages.join("index-unpublished"), b"keep").unwrap();
        refused(path, ExistingOnly, HOME, "STORE_CORRUPT");
        fs::write(index.path(), valid).unwrap();
        assert_eq!(open(path, ExistingOnly, HOME).unwrap().1.epoch, 2);
        assert!(!pages.join("index-unpublished").exists());
    });
}

fn read_enrolled_drive(path: &Path) {
    let (home, report) = open(path, ExistingOnly, HOME).unwrap();
    assert!(!report.created && !report.from_checkpoint);
    assert_eq!(report.epoch, 2);
    let mut owners = 0;
    for (name, size) in [("ann", 17), ("ben", 29)] {
        let (who, status) = home.governance().find_principal(name.as_bytes()).unwrap();
        if status == PrincipalStatus::Active {
            owners += 1;
            initial_owner::check_grants(&home, who);
            let docs = home
                .session(who)
                .unwrap()
                .pin()
                .unwrap()
                .query(Docs)
                .unwrap();
            assert_eq!(docs.rows().len(), 1);
            assert_eq!(
                docs.rows()[0].value(Doc::SIZE).unwrap().present().unwrap(),
                size
            );
        } else {
            assert_eq!(status, PrincipalStatus::Unknown);
        }
    }
    assert_eq!(owners, 1);
}

fn race_to_enroll(path: &Path) {
    let start = Barrier::new(3);
    let contender = |name: &str, size| {
        let builder = sized(Home::<Drive>::directory(path, CreateOnly, config(HOME)))
            .initial_owner(name.as_bytes(), initial_owner::grants());
        start.wait();
        match builder.open() {
            Ok((home, report)) => {
                assert!(report.created);
                let (owner, standing) = home.governance().find_principal(name.as_bytes()).unwrap();
                assert_eq!(standing, PrincipalStatus::Active);
                home.session(owner)
                    .unwrap()
                    .act::<DriveEdit, _>(Run::Fresh, owner, None, |draft| {
                        draft.insert(Doc { size })
                    })
                    .unwrap()
                    .executed()
                    .unwrap();
                Some(home)
            }
            Err(e) => {
                assert!(
                    matches!(
                        e.spec().code,
                        "STORE_WRITER_LOCKED" | "STORE_DIRECTORY_OCCUPIED"
                    ),
                    "{e}"
                );
                None
            }
        }
    };
    std::thread::scope(|scope| {
        let reader = scope.spawn(|| {
            let builder = sized(Home::<Drive>::directory(path, ExistingOnly, config(HOME)));
            start.wait();
            builder.open().err().expect("no home is available yet")
        });
        let ann = scope.spawn(|| contender("ann", 17));
        let ben = contender("ben", 29);
        let ann = ann.join().unwrap();
        // Keep the winner alive until the existing-only opener returns.
        let error = reader.join().unwrap();
        assert!(
            matches!(error.spec().code, "STORE_WRITER_LOCKED" | "STORE_NOT_FOUND"),
            "{error}"
        );
        assert_ne!(ann.is_some(), ben.is_some());
    });
}

#[test]
fn only_the_winning_creator_enrolls_and_a_fresh_process_reads_its_document() {
    const CHILD: &str = "WORTH_REOPEN_DRIVE";
    if let Some(path) = std::env::var_os(CHILD) {
        read_enrolled_drive(Path::new(&path));
        std::process::exit(43);
    }
    in_directory("race", |path| {
        race_to_enroll(path);
        refused(path, CreateOnly, HOME, "STORE_DIRECTORY_OCCUPIED");
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "suite::directory_open::only_the_winning_creator_enrolls_and_a_fresh_process_reads_its_document"])
            .env(CHILD, path).status().unwrap();
        assert_eq!(status.code(), Some(43));
    });
}

fn claim(path: &Path) -> fs::File {
    fs::create_dir(path).unwrap();
    fs::File::create_new(path.join("lock")).unwrap()
}

#[test]
fn absence_precedes_contention_on_a_creators_bare_lock() {
    in_directory("bare", |path| {
        let file = claim(path);
        refused(path, ExistingOnly, HOME, "STORE_NOT_FOUND");
        file.try_lock().unwrap();
        refused(path, ExistingOnly, HOME, "STORE_NOT_FOUND");
        refused(path, CreateOnly, HOME, "STORE_DIRECTORY_OCCUPIED");
    });
}

// The first checkpoint writes its manifest page last, after all its links.
// Truncate the final byte without changing the valid, published page index.
fn damage_checkpoint(path: &Path) -> Vec<u8> {
    let (home, _) = open(path, ExistingOnly, HOME).unwrap();
    home.checkpoint().unwrap();
    drop(home);
    let slots = path.join("pages/slots.dat");
    let bytes = fs::read(&slots).unwrap();
    fs::write(slots, &bytes[..bytes.len() - 1]).unwrap();
    bytes
}

fn append_incompatible_record(path: &Path) -> (Vec<u8>, Vec<u8>) {
    use worth_store::{Durability, Store, StoreConfig};
    let (store, recovery) =
        Store::open(FsMedia::open(path).unwrap(), StoreConfig::new(HOME)).unwrap();
    assert!(!recovery.records().is_empty());
    let wal = only_file(path, "wal", "");
    let bytes = fs::read(wal).unwrap();
    let manifest = fs::read(path.join("manifest")).unwrap();
    store
        .commit(b"not a LoggedDelta", Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    store.blobs().put(b"preserve this segment").unwrap();
    (bytes, manifest)
}

fn only_file(path: &Path, dir: &str, suffix: &str) -> PathBuf {
    let mut files = fs::read_dir(path.join(dir))
        .unwrap()
        .map(Result::unwrap)
        .filter(|e| e.file_name().to_string_lossy().ends_with(suffix));
    let file = files.next().unwrap().path();
    assert!(files.next().is_none());
    file
}

#[test]
fn damaged_checkpoint_top_preserves_every_artifact_until_admitted() {
    in_directory("top", |path| {
        drop(open(path, CreateOnly, HOME).unwrap());
        let slots = damage_checkpoint(path);
        let stale = path.join("pages/index-unpublished");
        fs::write(&stale, b"keep").unwrap();
        refused(path, ExistingOnly, HOME, "STORE_CORRUPT");
        fs::write(path.join("pages/slots.dat"), slots).unwrap();
        let (_home, report) = open(path, ExistingOnly, HOME).unwrap();
        assert!(report.from_checkpoint);
        assert_eq!(report.epoch, 3);
        assert!(!stale.exists());
    });
}

#[test]
fn incompatible_wal_payload_precedes_wal_blob_and_lease_repair() {
    use std::io::Write;
    in_directory("payload", |path| {
        drop(open(path, CreateOnly, HOME).unwrap());
        let (valid, manifest) = append_incompatible_record(path);
        let wal = only_file(path, "wal", "");
        let segment = only_file(path, "blobs/segments", ".seg");
        let intact = fs::read(&segment).unwrap();
        for file in [&wal, &segment] {
            fs::OpenOptions::new()
                .append(true)
                .open(file)
                .unwrap()
                .write_all(b"torn")
                .unwrap();
        }
        let orphan = path.join("blobs/segments/00000000000000ff.idx");
        let lease = path.join("blobs/leases/00000000000000ff");
        fs::write(&orphan, b"unpublished").unwrap();
        fs::create_dir_all(path.join("blobs/leases")).unwrap();
        fs::write(&lease, b"torn").unwrap();
        refused(path, ExistingOnly, HOME, "REL_VALUE");
        // The strict fixture append advanced the manifest past this WAL.
        fs::write(&wal, valid).unwrap();
        refused(path, ExistingOnly, HOME, "STORE_CORRUPT");
        fs::write(path.join("manifest"), manifest).unwrap();
        let _ = fs::remove_file(path.join("durable_tail"));
        let (_home, report) = open(path, ExistingOnly, HOME).unwrap();
        assert_eq!(report.epoch, 3);
        assert_eq!(report.replayed, 1);
        assert_eq!(fs::read(segment).unwrap(), intact);
        assert!(!orphan.exists() && !lease.exists());
    });
}

#[test]
fn reopen_for_owner() {
    super::fixture::directory::reopen(
        "suite::directory_open::reopen_for_owner",
        |path| {
            for (dir, size) in [(path.to_owned(), 31), (path.with_file_name("twin"), 97)] {
                let (home, _) = sized(Home::<Drive>::directory(dir, CreateOnly, config(HOME)))
                    .initial_owner(b"owner", initial_owner::grants())
                    .open()
                    .unwrap();
                super::fixture::entrant(&home, "guest");
                let owner = home.governance().find_principal(b"owner").unwrap().0;
                home.session(owner)
                    .unwrap()
                    .act::<DriveEdit, _>(Run::Fresh, owner, None, |draft| {
                        draft.insert(Doc { size })
                    })
                    .and_then(worth_query_host::Acted::executed)
                    .unwrap();
                home.checkpoint().unwrap();
            }
            Vec::new()
        },
        |path, _| {
            let left = initial_owner::read_then_edit(path, 31);
            let right = initial_owner::read_then_edit(&path.with_file_name("twin"), 97);
            assert_eq!(left, right);
        },
    );
}
