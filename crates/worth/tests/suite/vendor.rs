use std::sync::Arc;
use worth::open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth::prelude::*;

#[entity(name = "po.order", key(number), edits(insert, set(version, margin)))]
pub struct Order {
    pub number: u64,
    pub version: u64,
    #[worth(sensitive)]
    pub margin: i64,
}

#[derive(WorthEntity)]
#[worth(name = "po.line", disclosed_with = Order, via = order)]
pub struct Line {
    pub order: EntityRef<Order>,
    pub position: u64,
    pub cents: i64,
}

#[derive(WorthReduction)]
#[worth(name = "po.total", totals(Line::CENTS by order), summary = ExactSum<i64>)]
pub struct Total;

#[action(name = "po.add", writes(Line))]
pub fn add(
    d: &mut Draft<'_, Shop, Add>,
    order: EntityRef<Order>,
    position: u64,
    quantity: i64,
    price: i64,
) -> Result<(), Error> {
    let cents = quantity
        .checked_mul(price)
        .ok_or_else(|| Error::invariant_violation("po.price", "price overflow"))?;
    d.insert(Line {
        order,
        position,
        cents,
    })?;
    Ok(())
}

#[read(program = Shop, name = "po.bill")]
pub fn bill(r: &Reads, order: EntityRef<Order>) -> Answer<Whole<ExactSum<i64>>> {
    r.total::<Total>(order)
}

#[read(program = Shop, name = "po.margin")]
pub fn margin(r: &Reads, order: EntityRef<Order>) -> Answer<Disclosed<i64>> {
    r.at(order).margin().disclosed()
}

#[read(program = Shop, name = "po.revision")]
pub fn revision(r: &Reads, order: EntityRef<Order>) -> Answer<u64> {
    r.at(order).version()
}

program! {
    pub struct Shop;
    name: "po",
    declare: [Order, Line, Total, Add, Bill, Margin, Revision],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[role(
    name = "po.buyer",
    main(Enter, Commit, Read, Write),
    Order(Read, Write, ReadSensitive)
)]
pub struct Buyer;

#[role(name = "po.vendor", main(Enter, Read), order(Read))]
pub struct Vendor {
    pub order: EntityRef<Order>,
}

fn shop() -> Result<(Home<Shop>, Session<Shop>, EntityRef<Order>), Box<dyn std::error::Error>> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(HomeId::from_bytes([1; 16]), clock, CursorKey::new([7; 32]));
    let (home, _) = HomeBuilder::<Shop>::new(RamMedia::new(&RamDisk::new()), config).open()?;
    let buyer = home.session(home.enroll("buyer", Buyer)?)?;
    let order = buyer.act(Order::insert(NewOrder {
        number: 1,
        version: 1,
        margin: 0,
    }))?;
    Ok((home, buyer, order))
}

#[test]
fn the_vendor_can_total_only_its_own_order() -> Result<(), Box<dyn std::error::Error>> {
    let (home, buyer, a) = shop()?;
    let b = buyer.act(Order::insert(NewOrder {
        number: 2,
        version: 1,
        margin: 0,
    }))?;
    for (position, quantity, price) in [(10, 3, 101), (20, 2, 207)] {
        buyer.act(Add {
            order: a,
            position,
            quantity,
            price,
        })?;
    }
    let vendor = home.session(home.enroll("vendor-a", Vendor { order: a })?)?;
    let Whole::Known(sum) = vendor.read(Bill { order: a })? else {
        return Err("hidden total".into());
    };
    assert_eq!(sum.total(), Some((2, 717_i128)));
    assert_eq!(vendor.read(Margin { order: a })?, Disclosed::Withheld);
    assert_eq!(
        buyer.read(Bill { order: b })?,
        Whole::Known(ExactSum::empty())
    );
    assert_eq!(vendor.read(Bill { order: b })?, Whole::Undisclosed);
    assert!(vendor.read(Revision { order: b }).is_err());
    assert!(vendor.act(Order::edit(a).version(2)).is_err());
    Ok(())
}

#[test]
fn hidden_margins_leave_the_same_watch_quiet() -> Result<(), Box<dyn std::error::Error>> {
    for hidden in [432101, 876509] {
        let (home, buyer, order) = shop()?;
        let vendor = home.session(home.enroll("vendor-a", Vendor { order })?)?;
        let mut watch = vendor.watch(Revision { order })?;
        assert_eq!(watch.poll()?, Live::Value(1));
        buyer.act(Order::edit(order).margin(hidden))?;
        assert_eq!(watch.poll()?, Live::Pending(None));
        buyer.act(Order::edit(order).version(2))?;
        assert_eq!(watch.poll()?, Live::Value(2));
        assert_eq!(buyer.read(Margin { order })?, Disclosed::Present(hidden));
        assert_eq!(vendor.read(Margin { order })?, Disclosed::Withheld);
    }
    Ok(())
}
