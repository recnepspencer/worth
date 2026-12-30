//! A checkpoint's manifest keeps its known-answer wire tag: the tag is read
//! back from the persisted top page, not recomputed from source, so a
//! change to the fingerprint fold or to the manifest's fields fails here.

use worth_relational::Schema;
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};

use super::fixture::{clock, config};

/// The manifest's wire tag as checkpoints persist it (layout 19 with retained producer and
/// table bindings and typed reduction roots).
const MANIFEST_WIRE_TAG: u64 = 0x2b66_a341_78a8_c05d;

#[test]
fn checkpoint_manifests_keep_their_known_answer_wire_tag() {
    let disk = RamDisk::new();
    let clock = clock();
    let schema = Schema::builder().build().unwrap();
    let (home, _) = worth_home::Home::open(RamMedia::new(&disk), schema, config(&clock)).unwrap();
    home.checkpoint().unwrap();
    let id = home.home_id();
    drop(home);
    let (store, recovery) = Store::open(RamMedia::new(&disk), StoreConfig::new(id)).unwrap();
    let page = store.pages().read(recovery.roots()[0]).unwrap();
    let tag = MANIFEST_WIRE_TAG.to_le_bytes();
    assert_eq!(&page[8..16], tag);
    assert_eq!(page.windows(8).filter(|word| *word == tag).count(), 1);
}
