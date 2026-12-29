//! The durable fence carries identity and full movement generation.
use worth_id::{BranchId, HomeId};
use worth_relational::{
    DbRoot, DurabilityPolicy, ExpectedHeadToken, HeadWire, Pages, Schema, HEAD_WIRE_BYTES, MAIN,
};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};

#[test]
fn only_durable_heads_have_a_versioned_wire_form() {
    let home = HomeId::from_bytes([19; 16]);
    let (store, _) = Store::open(RamMedia::new(&RamDisk::new()), StoreConfig::new(home)).unwrap();
    let pages = Pages::recovering(store.checkpoint_reader().unwrap());
    let root = DbRoot::genesis(&Schema::builder().build().unwrap(), home, &pages).unwrap();
    let mut branch = *root.reference(MAIN).unwrap();
    branch.id = BranchId::new(0x1234);
    branch.movement_generation = u64::MAX - 1;
    let token = branch.token(home);
    let text = token.to_wire().unwrap().to_string();
    assert_eq!(text.len(), HEAD_WIRE_BYTES * 2);
    assert_eq!(ExpectedHeadToken::from_wire(text.parse().unwrap()), token);
    for invalid in [
        &text[2..],
        &format!("00{}", &text[2..]),
        &format!("01zz{}", &text[4..]),
        &format!("{text}00"),
    ] {
        assert!(invalid.parse::<HeadWire>().is_err());
    }
    branch.gesture_of = Some(MAIN);
    assert!(branch.token(home).to_wire().is_err());
    branch.gesture_of = None;
    branch.durability = DurabilityPolicy::MemoryOnly;
    assert!(branch.token(home).to_wire().is_err());
}
