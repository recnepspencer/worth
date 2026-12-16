// The lawful door: an embedder raises its own admission ceiling and hands
// the store an owned record past one WAL frame; the store frames it.
use worth_id::HomeId;
use worth_store::{Durability, RamDisk, RamMedia, Store, StoreConfig};

fn main() {
    let disk = RamDisk::new();
    let config = StoreConfig::new(HomeId::from_bytes([1; 16])).with_max_commit_bytes(32 << 20);
    let wide = vec![7u8; (16 << 20) + 1];
    let (store, _) = Store::open(RamMedia::new(&disk), config.clone()).unwrap();
    let _ = store
        .commit_owned(wide.clone(), Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    drop(store);
    let (_, recovery) = Store::open(RamMedia::new(&disk), config).unwrap();
    assert_eq!(recovery.records()[0].payload(), wide.as_slice());
}
