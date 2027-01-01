use std::sync::Arc;
use worth::open::{CursorKey, HomeBuilder, HomeConfig};
use worth::ops::OpsSessionExt;
use worth::prelude::*;
use worth::testing::{ManualClock, RamDisk, RamMedia};

#[entity(name = "test.case", edits(insert, set(value)))]
pub struct Case {
    pub value: i64,
}

#[action(name = "test.submit", writes(Case), basis = reviewed)]
pub fn submit(d: &mut Draft<'_, Model, Submit>, value: i64) -> Result<EntityRef<Case>, Error> {
    d.insert(Case { value })
}

#[role(
    name = "test.reader",
    main(Enter, Commit, Read, Write),
    Case(Read, Write)
)]
pub struct Reader;

program! {
    pub struct Model;
    name: "test",
    declare: [Case, Submit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn config() -> HomeConfig {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    HomeConfig::new(HomeId::from_bytes([7; 16]), clock, CursorKey::new([9; 32]))
}

#[test]
fn a_reviewed_retry_after_reopen_returns_the_original_receipt(
) -> Result<(), Box<dyn std::error::Error>> {
    let disk = RamDisk::new();
    let key = IdempotencyKey::unbounded([17; 32]);
    let (who, token, row, original) = {
        let (home, _) = HomeBuilder::<Model>::new(RamMedia::new(&disk), config()).open()?;
        let who = home.enroll("reader", Reader)?;
        let s = home.session(who)?;
        let shown = s.durable_shown()?;
        let token = shown.review_token()?;
        let plan = s.plan((shown.head(), key, Submit { value: 7 }))?;
        let (row, receipt) = s.observe_publication(|s| s.execute(&plan, None))?;
        let original = receipt.ok_or("missing publication")?;
        let (_, edit) = s.observe_publication(|s| s.act(Case::edit(row).value(99)))?;
        let later = edit.ok_or("missing edit")?.stamp();
        assert!(later > original.stamp());
        (who, token, row, original)
    };
    disk.crash();
    let (home, _) = HomeBuilder::<Model>::new(RamMedia::new(&disk), config()).open()?;
    let s = home.session(who)?;
    let basis = s.decode_reviewed_head(&token)?;
    let plan = s.plan((&basis, key, Submit { value: 7 }))?;
    let (retried, publication) = s.observe_publication(|s| s.execute(&plan, None))?;
    assert_eq!(retried, row);
    assert!(publication.is_none());
    let (retry, delivery) = s.observe_delivery(|s| s.execute(&plan, None))?;
    assert_eq!(retry, row);
    let Some(Delivery::Replayed(receipt)) = delivery else {
        return Err("missing replay receipt".into());
    };
    let receipt: ReplayReceipt = receipt;
    assert_eq!(receipt.stamp(), original.stamp());
    assert_eq!(receipt.issued_at(), Timestamp::from_unix_micros(i64::MAX));
    assert_eq!(receipt.effects(), original.effects());
    assert_ne!(s.pin()?.stamp(row)?, Some(original.stamp()));
    let changed = s.plan((&basis, key, Submit { value: 8 }))?;
    assert!(matches!(
        s.observe_delivery(|s| s.execute(&changed, None))
            .map_err(Refused::from),
        Err(Refused::IdempotencyConflict {})
    ));
    Ok(())
}
