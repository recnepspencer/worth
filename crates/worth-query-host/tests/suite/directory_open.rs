//! A drive owner creates and enrolls once. Opening an existing drive must
//! never turn absence or incompatible storage into a new drive.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Barrier;

use worth_query_host::DirectoryMode::{CreateOnly, ExistingOnly};
use worth_query_host::{
    AuthChallengePolicy, CursorKey, DirectoryMode, Error, FsMedia, Home, HomeConfig, HomeId,
    OpenReport, PrincipalStatus, Run,
};

use super::fixture::{clock, principal, Doc, Docs, Drive, DriveEdit, EDITOR, HOME};

fn config(id: HomeId) -> HomeConfig {
    HomeConfig::new(id, clock(), CursorKey::new([7; 32]))
}

fn open(path: &Path, mode: DirectoryMode, id: HomeId) -> Result<(Home<Drive>, OpenReport), Error> {
    Home::<Drive>::directory(path, mode, config(id)).open()
}

fn in_directory(name: &str, test: impl FnOnce(&Path)) {
    let parent =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("drive-{name}-{}", std::process::id()));
    fs::create_dir(&parent).unwrap();
    test(&parent.join("home"));
    fs::remove_dir_all(parent).unwrap();
}

// Include empty directories and the lock file. Missing and empty differ.
fn image(path: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut files = BTreeMap::new();
    if path.is_dir() {
        files.insert(path.to_owned(), None);
        for entry in fs::read_dir(path).unwrap() {
            files.extend(image(&entry.unwrap().path()));
        }
    } else if path.try_exists().unwrap() {
        files.insert(path.to_owned(), Some(fs::read(path).unwrap()));
    }
    files
}

fn refused(path: &Path, mode: DirectoryMode, id: HomeId, code: &str) {
    let before = image(path);
    let error = open(path, mode, id).err().expect("must refuse");
    assert_eq!(error.spec().code, code);
    assert_eq!(before, image(path));
}

#[test]
fn missing_empty_and_incompatible_directories_are_preserved() {
    in_directory("refusals", |path| {
        let unbound = config(HOME).fresh_auth(AuthChallengePolicy::new(60_000_000));
        assert!(matches!(
            Home::<Drive>::directory(path, CreateOnly, unbound).open(),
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
        let (home, report) =
            Home::<Drive>::open(FsMedia::open(path).unwrap(), config(HOME)).unwrap();
        assert!(report.created);
        home.governance().register_principal(b"owner").unwrap();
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
        assert!(!report.created && report.from_checkpoint);
        assert_eq!(report.epoch, 2);
        assert_eq!(
            home.governance().find_principal(b"owner").unwrap().1,
            PrincipalStatus::Active
        );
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
        fs::write(index.path(), b"invalid index").unwrap();
        fs::write(pages.join("index-unpublished"), b"keep").unwrap();
        refused(path, ExistingOnly, HOME, "STORE_CORRUPT");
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
    let contender = |name, size| {
        let builder = Home::<Drive>::directory(path, CreateOnly, config(HOME));
        start.wait();
        match builder.open() {
            Ok((home, report)) => {
                assert!(report.created);
                let owner = principal(&home, name, EDITOR);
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
            let builder = Home::<Drive>::directory(path, ExistingOnly, config(HOME));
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

#[test]
fn explicit_open_trace_matches_the_store_model() {
    const COMMITTED: &str = include_str!("../../../../proofs/quint/store/directory.itf.json");
    in_directory("trace", |path| {
        let mut held = None;
        let mut states = Vec::new();
        for op in [
            "start", "existing", "create", "existing", "create", "close", "wrong", "create",
            "existing", "close",
        ] {
            let before = image(path);
            let answer = match op {
                "start" => "start",
                "close" => {
                    drop(held.take());
                    "closed"
                }
                _ => {
                    let mode = if op == "create" {
                        CreateOnly
                    } else {
                        ExistingOnly
                    };
                    let id = if op == "wrong" {
                        HomeId::from_bytes([9; 16])
                    } else {
                        HOME
                    };
                    match open(path, mode, id) {
                        Ok((home, report)) => {
                            held = Some(home);
                            if report.created {
                                "created"
                            } else {
                                "opened"
                            }
                        }
                        Err(_) => "refused",
                    }
                }
            };
            let changed = image(path) != before;
            states.push(format!(
                r#"    {{ "op": "{op}", "answer": "{answer}", "changed": {changed} }}"#
            ));
        }
        let trace = format!("{{\n  \"#meta\": {{ \"format\": \"ITF\" }},\n  \"vars\": [\"op\", \"answer\", \"changed\"],\n  \"states\": [\n{}\n  ]\n}}\n", states.join(",\n"));
        if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
            fs::write(
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../proofs/quint/store/directory.itf.json"
                ),
                trace,
            )
            .unwrap();
        } else {
            assert_eq!(trace, COMMITTED);
        }
    });
}
