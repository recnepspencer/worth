//! A valid WAL frame can fail during apply or leave the recovered root without MAIN.
use super::super::fixture::{grant, principal, EDITOR, HOME};
use super::{fs, in_directory, only_file, open, refused, CreateOnly, ExistingOnly, FsMedia, Path};
use worth_query_decl::Ability;
use worth_query_host::{BranchId, GrantTarget, MAIN};
use worth_store::{Durability, Store, StoreConfig};

fn deleted_feature(path: &Path, checkpoint: bool) -> (Store, BranchId, Vec<u8>) {
    let (home, _) = open(path, CreateOnly, HOME).unwrap();
    if checkpoint {
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    }
    let owner = principal(&home, "editor", EDITOR);
    let session = home.session(owner).unwrap();
    let branch = session.branches().create("feature").unwrap();
    grant(
        &home,
        ("delete", owner),
        &[Ability::Delete],
        GrantTarget::Branch(branch),
    );
    session.branches().delete("feature").unwrap();
    drop(session);
    drop(home);
    let (store, recovery) =
        Store::open(FsMedia::open(path).unwrap(), StoreConfig::new(HOME)).unwrap();
    let deletion = recovery.records().last().unwrap().payload().to_vec();
    (store, branch, deletion)
}

fn append(store: Store, deletion: &[u8]) {
    store
        .commit(deletion, Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
}

#[test]
fn a_decodable_delta_for_a_deleted_branch_refuses_before_reservation() {
    in_directory("replay", |path| {
        let (store, _, deletion) = deleted_feature(path, false);
        // Only applying the second delta can discover that the branch is gone.
        append(store, &deletion);
        refused(path, ExistingOnly, HOME, "REL_UNKNOWN_BRANCH");
    });
}

fn refuse_missing_main(path: &Path, checkpoint: bool) {
    let (store, feature, mut deletion) = deleted_feature(path, checkpoint);
    let wal = only_file(path, "wal", "");
    let valid = fs::read(&wal).unwrap();
    let manifest = fs::read(path.join("manifest")).unwrap();
    let tail = fs::read(path.join("durable_tail")).ok();
    // Fingerprint and clock, then a transaction containing one CloseRef.
    assert_eq!(deletion[16..22], [0, 1, 0, 0, 0, 3]);
    assert_eq!(deletion[22..30], feature.get().to_le_bytes());
    deletion[22..30].copy_from_slice(&MAIN.get().to_le_bytes());
    append(store, &deletion);
    fs::create_dir_all(path.join("pages")).unwrap();
    let stale = path.join("pages/index-unpublished");
    fs::write(&stale, b"keep").unwrap();
    refused(path, ExistingOnly, HOME, "REL_UNKNOWN_BRANCH");

    fs::write(wal, valid).unwrap();
    refused(path, ExistingOnly, HOME, "STORE_CORRUPT");
    fs::write(path.join("manifest"), manifest).unwrap();
    match tail {
        Some(bytes) => fs::write(path.join("durable_tail"), bytes).unwrap(),
        None => drop(fs::remove_file(path.join("durable_tail"))),
    }
    let (_home, report) = open(path, ExistingOnly, HOME).unwrap();
    assert_eq!(report.from_checkpoint, checkpoint);
    assert_eq!(report.epoch, 3);
    assert!(!stale.exists());
}

#[test]
fn deleting_main_in_the_wal_refuses_before_reservation_or_repair() {
    in_directory("delete-main", |path| refuse_missing_main(path, false));
}

#[test]
fn deleting_main_after_a_checkpoint_preserves_the_directory() {
    in_directory("delete-main-checkpoint", |path| {
        refuse_missing_main(path, true)
    });
}
