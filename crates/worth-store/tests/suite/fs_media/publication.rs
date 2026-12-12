//! Only observations preceding a successful parent sync are covered.
use super::*;

#[test]
fn a_root_replace_already_covers_directories_observed_before_it() {
    let path = scratch_dir("root-sync");
    for name in ["wal", "later"] {
        std::fs::create_dir_all(path.join(name)).unwrap();
    }
    let media = FsMedia::open(path).unwrap();
    let counts = media.observer();
    media.list("wal").unwrap();
    media.list("missing").unwrap();
    media.atomic_replace("manifest", b"reserved").unwrap();
    media.list("later").unwrap();
    assert_eq!(counts.snapshot().namespace_syncs, 1);
    media.append("wal/log", b"x").unwrap();
    assert_eq!(counts.snapshot().namespace_syncs, 1);
    media.append("later/log", b"x").unwrap();
    media.append("missing/log", b"x").unwrap();
    assert_eq!(counts.snapshot().namespace_syncs, 3);
}
