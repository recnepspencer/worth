//! Reader custody after the final branch is gone.
use super::*;
use worth_query_host::SnapshotRead;

#[test]
fn readers_and_snapshots_outlive_the_last_branch_and_release_its_chunks_on_drop() {
    let disk = RamDisk::new();
    let home = open_on(
        RamMedia::new(&disk),
        config().delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 1,
            ..Default::default()
        }),
    );
    let who = principal(&home, "owner", OWNER);
    let owner = home.session(who).unwrap();
    let original = [vec![1; CHUNK], vec![2; CHUNK]].concat();
    let vault = vault_with(&owner, upload(&owner, &original));
    let fork = owner.branches().create("copy").unwrap();
    attach(&owner, vault, upload(&owner, b"new"), None)
        .and_then(Acted::executed)
        .unwrap();
    let branch = owner.branches().create("work").unwrap();
    // Keep the two versions only on their named branches. Truncate the
    // automatic redo line by undoing an unrelated new step.
    owner.history().undo(&owner.branch_head().unwrap()).unwrap();
    owner.history().undo(&owner.branch_head().unwrap()).unwrap();
    owner
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::InsertVault {
                    scope: None,
                    label: text("v"),
                }],
            },
        }))
        .unwrap()
        .executed()
        .unwrap();
    owner.history().undo(&owner.branch_head().unwrap()).unwrap();
    assert_eq!(sweep(&home).objects_removed, 0);
    drop((owner, home));
    disk.crash();
    let home = open_on(
        RamMedia::new(&disk),
        config().delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 1,
            ..Default::default()
        }),
    );
    let owner = home.session(who).unwrap();
    owner.branches().switch(branch).unwrap();
    assert_eq!(read_all(&owner, vault), b"new");
    let snapshot = owner.pin().unwrap();
    owner.branches().switch(fork).unwrap();
    owner.branches().delete("work").unwrap();
    assert_eq!(sweep(&home).objects_removed, 0);
    assert!(matches!(
        snapshot.open_blob(vault, Vault::DRAWING).map_err(worth_query_runtime::error_into_inner),
        Err(worth_query_runtime::ErrorInner::SnapshotStale { commit }) if commit == snapshot.commit()
    ));
    drop(snapshot);
    assert_eq!(sweep(&home).objects_removed, 1);
    let mut reader = owner.open_blob(vault, Vault::DRAWING).unwrap().unwrap();
    let selected = owner.pin().unwrap();
    let mut prefix = [0; 32];
    reader.read_exact(&mut prefix).unwrap();
    owner.upload_blob().unwrap().abort().unwrap();
    let second = selected.open_blob(vault, Vault::DRAWING).unwrap().unwrap();
    drop(selected);
    owner.branches().switch(MAIN).unwrap();
    owner.branches().delete("copy").unwrap();
    let report = sweep(&home);
    assert_eq!((report.objects_removed, report.chunks_removed), (0, 0));
    assert_eq!(bytes(reader), original[32..]);
    assert_eq!(sweep(&home).objects_removed, 0);
    assert_eq!(bytes(second), original);
    let report = sweep(&home);
    assert_eq!((report.objects_removed, report.chunks_removed), (1, 2));
}
