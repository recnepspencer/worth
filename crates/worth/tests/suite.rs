#![forbid(unsafe_code)]
use std::sync::Arc;
use worth::open::{CursorKey, HomeBuilder, HomeConfig};
use worth::prelude::*;
use worth::testing::{ManualClock, RamDisk, RamMedia};

#[entity(name = "orders.item", key(number), edits(insert, set(quantity)))]
pub struct Item {
    pub number: u64,
    pub quantity: i64,
}

#[read(program = Orders, name = "orders.quantity")]
pub fn quantity(r: &Reads, item: EntityRef<Item>) -> Answer<i64> {
    r.at(item).quantity()
}

#[part(entities(Item), questions(Quantity))]
impl Inventory {}

program! {
    pub struct Orders;
    name: "orders",
    parts: [Inventory],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[role(
    name = "orders.clerk",
    main(Enter, Commit, Read, Write),
    Item(Read, Write)
)]
pub struct Clerk;

#[test]
fn only_a_published_edit_updates_the_watch() -> Result<(), Box<dyn std::error::Error>> {
    let disk = RamDisk::new();
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(HomeId::from_bytes([7; 16]), clock, CursorKey::new([9; 32]));
    let (home, _) = HomeBuilder::<Orders>::new(RamMedia::new(&disk), config).open()?;
    let s = home.session(home.enroll("clerk", Clerk)?)?;
    let item = s.act(Item::insert(NewItem {
        number: 7,
        quantity: 2,
    }))?;
    assert_eq!(item, Item::at(7)?);
    let before = s.at(s.pin()?.commit())?;
    let mut watch = s.watch(Quantity { item })?;
    assert_eq!(watch.frames()?.accept()?, Live::Value(2));

    let (_, sketch) = s.with(Item::edit(item).quantity(3))?.settled()?;
    assert_eq!(sketch.read(Quantity { item })?, 3);
    drop(sketch);
    let next = s.with(batch![Item::edit(item).quantity(4)])?;
    assert_eq!(next.read(Quantity { item })?, 4);
    assert_eq!(s.read(Quantity { item })?, 2);
    next.publish()?;
    assert_eq!(watch.frames()?.accept()?, Live::Value(4));
    assert_eq!(before.read(Quantity { item })?, 2);
    Ok(())
}

mod suite {
    mod faces;
    #[cfg(feature = "worker")]
    mod handoff;
    mod keyed_receipts;
    mod platform;
    #[cfg(feature = "http")]
    mod review;
    mod vendor;
}
