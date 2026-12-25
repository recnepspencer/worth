//! Day-1 performance gates on worth-store, each counted from outside the core.
mod suite {
    mod bounded_resume;
    mod burst_reclaim;
    mod checkpoint_scaling;
    mod chunked_wal_scaling;
    mod cold_reopen;
    mod lazy_index_and_truncation;
    mod small_commit_parity;
    mod steady_commits;
    mod warm_page_hits;
}

use std::path::PathBuf;

use worth_id::HomeId;
use worth_store::{RamDisk, RamMedia, Recovery, Store, StoreConfig};

pub fn config() -> StoreConfig {
    StoreConfig::new(HomeId::from_bytes([0x5e; 16]))
}

pub fn open_ram(disk: &RamDisk) -> (Store, Recovery) {
    Store::open(RamMedia::new(disk), config()).expect("a RamDisk store opens")
}

/// A fresh directory under the target's scratch space.
pub fn scratch_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("store-perf-court")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}
