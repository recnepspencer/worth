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
    #[action(name = "files.revise", writes(Case), basis = reviewed)]
    pub fn revise(
        draft: &mut Draft<'_, Drawings, Revise>,
        row: EntityRef<Case>,
    ) -> Result<(), Error> {
        draft.set(row, Case::VALUE, 99)
    }

    #[action(name = "files.submit", writes(Case), basis = reviewed, prepared = StagedBlobId)]
    pub fn submit(
        draft: &mut Draft<'_, Drawings, Submit>,
        staged: &StagedBlobId,
        row: EntityRef<Case>,
    ) -> Result<EntityRef<Case>, Error> {
        draft.attach_blob(row, Case::DRAWING, *staged)?;
        Ok(row)
    }

    #[action(name = "files.revise_and_submit", writes_from(Revise, Submit),
        basis = reviewed, prepared = StagedBlobId)]
    pub fn revise_and_submit(
        draft: &mut Draft<'_, Drawings, ReviseAndSubmit>,
        staged: &StagedBlobId,
        row: EntityRef<Case>,
    ) -> Result<EntityRef<Case>, Error> {
        draft.subaction(Revise { row })?;
        draft.subaction_prepared(Submit { row }, staged)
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
        let stage = |s: &Session<Model>| {
            s.with_prepared(&plan, |shown| {
                let value = shown.pin().view(row)?.value;
                let mut upload = s.upload_blob()?;
                upload.push(&value.to_le_bytes())?;
                upload.commit()
            })?
            .inspect(|made, world| {
                assert_eq!(*made, row);
                Ok(world.view(row)?.drawing.is_some())
            })?
            .settled()
        };
        let ((attached, pending), delivery) = s.observe_delivery(stage)?;
        assert!(attached && delivery.is_none());
        drop(pending);
        assert_eq!(s.branch_head()?, *shown.head().position());
        assert!(s.open_blob(row, Case::DRAWING)?.is_none());
        let (_, delivery) = s.observe_delivery(|s| stage(s)?.1.publish())?;
        let Some(Delivery::Published(original)) = delivery else {
            return Err("missing publication".into());
        };
        let review = s.plan((
            &s.review_position()?,
            IdempotencyKey::unbounded([18; 32]),
            Revise { row },
        ))?;
        let (value, next) = s
            .with((&review, None))?
            .inspect(|_, world| Ok(world.view(row)?.value))?
            .settled()?;
        assert_eq!(value, 99);
        next.publish()?;
        (who, token, row, original.stamp())
    };
    disk.crash();
    let home = open(&disk)?;
    let s = home.session(who)?;
    let basis = s.decode_reviewed_head(&token)?;
    let plan = s
        .plan((&basis, key, Submit { row }))?
        .receipt_context([44; 32]);
    let (replay, delivery) = s.observe_delivery(|s| {
        s.with_prepared(&plan, |_| {
            Err(Error::unsupported("upload", "unexpected preparation"))
        })
    })?;
    assert!(matches!(replay, Proposal::Answered(made) if made == row));
    assert!(matches!(delivery, Some(Delivery::Replayed(receipt)) if receipt.stamp() == original));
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

#[test]
fn a_deferred_edit_returns_the_position_for_the_next_history_step(
) -> Result<(), Box<dyn std::error::Error>> {
    let home = open(&RamDisk::new())?;
    let s = home.session(home.enroll("editor", Editor)?)?;
    let row = s.act(Case::insert(NewCase {
        value: 7,
        drawing: None,
    }))?;
    let basis = s.review_position()?;
    let plan = s.plan((&basis, IdempotencyKey::unbounded([18; 32]), Revise { row }))?;
    let (_, pending): (_, ProposedWorld<Model>) = s.with((&plan, None))?.settled()?;
    assert_eq!(pending.inspect(|world| Ok(world.view(row)?.value))?, 99);
    assert_eq!(s.branch_head()?, *basis.position());

    let ((), Some(Delivery::Published(published))) = pending.publish_observed()? else {
        return Err("missing deferred publication".into());
    };
    let head = published.head().ok_or("missing branch position")?;
    assert_eq!(head, s.branch_head()?);
    s.history().undo(&head)?;
    assert_eq!(s.pin()?.view(row)?.value, 7);
    Ok(())
}

#[test]
fn a_reviewed_part_composes_ordinary_and_prepared_edits() -> Result<(), Box<dyn std::error::Error>>
{
    let home = open(&RamDisk::new())?;
    let s = home.session(home.enroll("editor", Editor)?)?;
    let row = s.act(Case::insert(NewCase {
        value: 7,
        drawing: None,
    }))?;
    let plan = s.plan((
        &s.review_position()?,
        IdempotencyKey::unbounded([8; 32]),
        ReviseAndSubmit { row },
    ))?;
    let made = s.execute_prepared(&plan, |shown| {
        let mut upload = s.upload_blob()?;
        upload.push(&shown.pin().view(row)?.value.to_le_bytes())?;
        upload.commit()
    })?;
    assert_eq!(made, row);
    let updated = s.pin()?.view(row)?;
    assert_eq!(updated.value, 99);
    assert!(updated.drawing.is_some());
    Ok(())
}
