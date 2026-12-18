//! Foreign layouts must refuse even if the payload would decode.
use super::super::fixture::{clock, config};
use worth_home::Home;
use worth_relational::{Error, Schema};
use worth_store::{Commit, Durability, RamDisk, RamMedia, Store, StoreConfig};

#[test]
fn recovery_refuses_a_foreign_incarnation_layout_by_fingerprint() {
    let clock = clock();
    let schema = Schema::builder().build().unwrap();
    let source = RamDisk::new();
    let (home, _) = Home::open(RamMedia::new(&source), schema.clone(), config(&clock)).unwrap();
    let id = home.home_id();
    drop(home);
    let (_, recovered) = Store::open(RamMedia::new(&source), StoreConfig::new(id)).unwrap();
    let [record] = recovered.records() else {
        panic!("one incarnation")
    };

    // Only the fingerprint differs. A valid payload must not bypass it.
    let mut bytes = record.payload().to_vec();
    let expected = u64::from_le_bytes(bytes[..8].try_into().unwrap());
    let found = expected ^ 1;
    bytes[..8].copy_from_slice(&found.to_le_bytes());
    let disk = RamDisk::new();
    let (store, _) = Store::open(RamMedia::new(&disk), StoreConfig::new(id)).unwrap();
    assert!(matches!(
        store
            .commit(&bytes, Durability::StrictFullSync, ())
            .unwrap(),
        Commit::Durable(_)
    ));
    drop(store);
    assert_eq!(
        Home::open(RamMedia::new(&disk), schema.clone(), config(&clock)).err(),
        Some(Error::Value(worth_value::Error::FingerprintMismatch {
            expected,
            found,
        }))
    );
}
