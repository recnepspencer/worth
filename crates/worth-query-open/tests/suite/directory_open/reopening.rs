use super::*;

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
    super::super::fixture::directory::reopen(
        "suite::directory_open::reopening::reopen_for_owner",
        |path| {
            for (dir, size) in [(path.to_owned(), 31), (path.with_file_name("twin"), 97)] {
                let (home, _) = sized(worth_query_open::HomeBuilder::<Drive>::directory(
                    dir,
                    CreateOnly,
                    config(HOME),
                ))
                .initial_owner(b"owner", initial_owner::grants())
                .open()
                .unwrap();
                super::super::fixture::entrant(&home, "guest");
                let owner = worth_query_ops::OpsHome::new(&home)
                    .governance()
                    .find_principal(b"owner")
                    .unwrap()
                    .0;
                home.session(owner)
                    .unwrap()
                    .act(Run::fresh(owner, DriveEdit {}), |draft, _| {
                        draft.insert(Doc { size })
                    })
                    .and_then(worth_query_host::Acted::executed)
                    .unwrap();
                worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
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
