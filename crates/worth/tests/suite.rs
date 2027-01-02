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

#[test]
fn a_delayed_redo_cannot_follow_a_peers_edit() -> Result<(), Box<dyn std::error::Error>> {
    use worth::platform::host::RedoWire;
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(HomeId::from_bytes([7; 16]), clock, CursorKey::new([9; 32]));
    let (home, _) = HomeBuilder::<Orders>::new(RamMedia::new(&RamDisk::new()), config).open()?;
    let who = home.enroll("clerk", Clerk)?;
    let session = home.session(who)?;
    let item = session.act(Item::insert(NewItem {
        number: 7,
        quantity: 20,
    }))?;
    let history = session.history();
    session.act(Item::edit(item).quantity(40))?;
    let earlier = session.branch_head()?;
    history.undo(&earlier)?;
    session.act(Item::edit(item).quantity(60))?;
    let latest = session.branch_head()?;
    history.undo(&latest)?;
    let from = session.branch_head()?;
    let HistoryStep::ChoiceRequired(offers) = history.redo(&from)? else {
        return Err("expected both redo choices".into());
    };
    assert_eq!(offers.len(), 2);
    let ahead = offers
        .iter()
        .find(|o| o.kind() == RedoKind::AlreadyAhead)
        .ok_or("missing earlier future")?;
    let wire: RedoWire = ahead.to_wire()?.to_string().parse()?;
    let peer = home.session(who)?;
    assert!(
        matches!(peer.history().redo_to(ahead)?, HistoryStep::Selected { head, .. } if head.head() == earlier.head())
    );
    peer.act(Item::edit(item).quantity(80))?;
    let Err(error) = history.redo_to(&RedoOffer::from_wire(wire)) else {
        return Err("stale redo followed the peer edit".into());
    };
    assert_eq!(error.code(), "REL_HEAD_MOVED");
    assert_eq!(error.head_moved_branch(), Some(ahead.line()));
    assert_eq!(session.branch_head()?, from);
    let local = offers
        .iter()
        .find(|o| o.kind() == RedoKind::NextGroup)
        .ok_or("missing in-place redo")?;
    assert!(
        matches!(history.redo_to(local)?, HistoryStep::Moved { head, .. } if head.head() == latest.head())
    );
    assert_eq!(session.read(Quantity { item })?, 60);
    Ok(())
}

mod suite {
    mod approval_subject;
    mod capabilities;
    mod faces;
    #[cfg(feature = "worker")]
    mod handoff;
    mod keyed_receipts;
    mod platform;
    mod prepared_upload;
    #[cfg(feature = "http")]
    mod review;
    mod vendor;
}
