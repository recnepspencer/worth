//! Prior incarnation layouts must refuse even if the payload would decode.
use super::super::fixture::{clock, config};
use worth_home::Home;
use worth_relational::{Error, Schema};
use worth_store::{Commit, Durability, RamDisk, RamMedia, Store, StoreConfig};

#[test]
fn recovery_refuses_previous_incarnation_layouts_by_fingerprint() {
    use worth_value::{TypeFingerprint, WorthBinaryValue};

    let tag = |version| {
        TypeFingerprint::new("worth.relational.logged_delta", 1)
            .field("clock", i64::FINGERPRINT)
            .field(
                "delta",
                TypeFingerprint::new("worth.relational.root_delta", version),
            )
            .wire_tag()
    };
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

    // v8 existed with and without a declaration digest. The declaration
    // branch used a plain v9 tag, while master at 4f1b7bc2d0 nested the
    // commit fingerprint in v9 and still omitted the digest.
    const COUNTER_V9: u64 = 726_621_899_258_659_106;
    // v10 nested the commit fingerprint and bound only the layout.
    const LAYOUT_V10: u64 = 2_497_149_754_475_306_080;
    let mut old = record.payload().to_vec();
    assert_eq!(old.pop(), Some(0)); // v11 had no owner option.
    let expected = u64::from_le_bytes(old[..8].try_into().unwrap());
    const PROGRAM_V11: u64 = 13_377_863_116_782_115_575;
    let program = old.len();
    let bound = program - 32;
    let unbound = bound - 32;
    for (found, len) in [
        (PROGRAM_V11, program),
        (tag(8), bound),
        (tag(8), unbound),
        (tag(9), bound),
        (COUNTER_V9, unbound),
        (LAYOUT_V10, bound),
    ] {
        if old.len() == program && len < program {
            old.drain(program - 64..program - 32); // Remove the program digest.
        }
        old[..8].copy_from_slice(&found.to_le_bytes());
        let bytes = &old[..len];
        let disk = RamDisk::new();
        let (store, _) = Store::open(RamMedia::new(&disk), StoreConfig::new(id)).unwrap();
        assert!(matches!(
            store.commit(bytes, Durability::StrictFullSync, ()).unwrap(),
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
}
