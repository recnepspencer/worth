use std::io::Read;
use std::sync::Arc;
use worth::open::{CursorKey, HomeBuilder, HomeConfig};
use worth::ops::OpsSessionExt;
use worth::prelude::*;
use worth::testing::{ManualClock, RamDisk, RamMedia};

#[entity(name = "files.case", edits(insert, set(value)))]
pub struct Case {
    pub value: i64,
    pub drawing: Option<BlobField<InlineBytes<256>>>,
}

#[part(entities(Case))]
impl Drawings {
    #[action(name = "files.submit", writes(Case), basis = reviewed, prepared = StagedBlobId)]
    pub fn submit(
        draft: &mut Draft<'_, Drawings, Submit>,
        staged: &StagedBlobId,
        row: EntityRef<Case>,
    ) -> Result<EntityRef<Case>, Error> {
        draft.attach_blob(row, Case::DRAWING, *staged)?;
        Ok(row)
    }
}

#[role(
    name = "files.editor",
    main(Enter, Commit, Read, Write),
    Case(Read, Write)
)]
pub struct Editor;

program! {
    pub struct Model;
    name: "files",
    parts: [Drawings],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Result<Home<Model>, Error> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(HomeId::from_bytes([7; 16]), clock, CursorKey::new([9; 32]));
    Ok(HomeBuilder::<Model>::new(RamMedia::new(disk), config)
        .open()?
        .0)
}

#[test]
fn a_cold_retry_replays_without_staging_a_replacement_ticket(
) -> Result<(), Box<dyn std::error::Error>> {
    let disk = RamDisk::new();
    let key = IdempotencyKey::unbounded([17; 32]);
    let (who, token, row, original) = {
        let home = open(&disk)?;
        let who = home.enroll("editor", Editor)?;
        let s = home.session(who)?;
        let row = s.act(Case::insert(NewCase {
            value: 7,
            drawing: None,
        }))?;
        let shown = s.durable_shown()?;
        let token = shown.review_token()?;
        let plan = s
            .plan((shown.head(), key, Submit { row }))?
            .receipt_context([44; 32]);
        let (_, delivery) = s.observe_delivery(|s| {
            s.execute_prepared(&plan, |shown| {
                let value = shown.pin().view(row)?.value;
                let mut upload = s.upload_blob()?;
                upload.push(&value.to_le_bytes())?;
                upload.commit()
            })
        })?;
        let Some(Delivery::Published(original)) = delivery else {
            return Err("missing publication".into());
        };
        s.act(Case::edit(row).value(99))?;
        (who, token, row, original.stamp())
    };
    disk.crash();
    let home = open(&disk)?;
    let s = home.session(who)?;
    let basis = s.decode_reviewed_head(&token)?;
    let plan = s
        .plan((&basis, key, Submit { row }))?
        .receipt_context([44; 32]);
    let (retried, delivery) = s.observe_delivery(|s| {
        s.execute_prepared(&plan, |_| {
            Err(Error::unsupported("upload", "a replay must skip staging"))
        })
    })?;
    assert_eq!(retried, row);
    assert!(matches!(delivery, Some(Delivery::Replayed(receipt)) if receipt.stamp() == original));
    let mut bytes = Vec::new();
    s.open_blob(row, Case::DRAWING)?
        .ok_or("missing attachment")?
        .read_to_end(&mut bytes)?;
    assert_eq!(bytes, 7_i64.to_le_bytes());
    assert_eq!(s.pin()?.view(row)?.value, 99);
    Ok(())
}
