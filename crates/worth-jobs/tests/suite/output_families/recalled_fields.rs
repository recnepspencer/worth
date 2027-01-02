//! A saved family lookup also records the directory and the blobs it opened.
use super::*;
use crate::suite::world::{quoted, World};
use worth_jobs::JobAuthority;
use worth_query_decl::{
    lowering::{encode_column, NoRefusal},
    Reply,
};
use worth_query_host::{Demanded, Error as HostError, MAIN};
use worth_query_ops::{OpsHome, ReadHeadOpsExt};

#[worth_query_decl::question(name = "desk.field_bytes", question = EntityRef<Quote>, output = u64)]
pub struct FieldBytes;

impl FieldBytes {
    pub fn evaluate(
        r: &Reads<'_, Desk, Self>,
        quote: &EntityRef<Quote>,
    ) -> Result<u64, Demanded<NoRefusal>> {
        let Some(answer) = r.current_answer::<Field>(*quote)? else {
            return Ok(0);
        };
        let mut bytes = 0;
        for tile in r.query_all(Tiles)?.into_rows() {
            let id = tile.id()?;
            if r.field(id, Tile::OWNER)?.present() == Some(answer.row) {
                bytes += r
                    .decode_blob(id, Tile::DATA, 4 << 20, |source| {
                        std::io::copy(source, &mut std::io::sink())
                            .map_err(|_| HostError::invalid_report())
                    })?
                    .ok_or_else(HostError::invalid_report)?;
            }
        }
        Ok(bytes)
    }
}

fn save(w: &World, reader: &Session<Desk>, quote: EntityRef<Quote>, expected: u64) -> Test {
    let pin = reader.pin()?;
    let writer = OpsHome::new(&w.home).memo_writer();
    let Reply::Answered(value) =
        pin.with_job(|job| writer.persist_answer::<FieldBytes>(job, &quote))?;
    assert_eq!(value, expected);
    assert!(
        matches!(pin.cached_answer::<FieldBytes>(&quote)?, Some(Reply::Answered(n)) if n == expected)
    );
    Ok(())
}

// wire() stores one encoded eight-byte body for each key.
fn tile_bytes() -> Test<u64> {
    let payload = Body::new(101u64.to_le_bytes())?;
    Ok(u64::try_from(encode_column(&payload)?.as_bytes().len())?)
}

fn recall_family(staged: bool) -> Test {
    let s = Staging::new()?;
    let keys = [1, 2];
    let quote = quoted(&s.session(s.w.people.ana)?, grid(&keys))?;
    let branch = if staged {
        let lease = s
            .attempted::<ImportField>([grid(&keys)], JobAuthority::Workload(s.importer), 3)?
            .remove(0);
        let token = s.w.jobs.verify(&lease)?;
        let pack = s.w.jobs.upload::<ImportField>(&token, &wire(&keys)?)?.0;
        intake(&s, token, pack)?.0
    } else {
        let (token, packs) = stage(&s, &keys, 2)?;
        publish(&s, token, packs)?;
        MAIN
    };
    let expected = 2 * tile_bytes()?;
    let reader = s.session(s.w.people.reader)?;
    reader.branches().switch(branch)?;
    save(&s.w, &reader, quote, expected)?;
    drop(reader);
    let w = s.w.changed(|_, _| Ok(()))?;
    let reader = w.home.session(w.people.reader)?;
    reader.branches().switch(branch)?;
    let pin = reader.pin()?;
    assert!(
        matches!(pin.cached_answer::<FieldBytes>(&quote)?, Some(Reply::Answered(n)) if n == expected)
    );
    Ok(())
}

#[test]
fn direct_field_blobs_are_recalled_after_reopen() -> Test {
    recall_family(false)
}

#[test]
fn staged_field_blobs_are_recalled_after_reopen() -> Test {
    recall_family(true)
}

#[test]
fn supplying_an_open_field_invalidates_its_saved_lookup() -> Test {
    let mut s = Staging::new()?;
    let quote = quoted(&s.session(s.w.people.ana)?, grid(&[1]))?;
    let (owner, _) = s.w.ask::<Solve>(
        grid(&[1]),
        JobOptions {
            deadline: None,
            authority: s.w.workload(),
            timeout: LEASE,
            max_attempts: 3,
        },
    )?;
    let reader = s.session(s.w.people.reader)?;
    assert!(matches!(
        reader.pin()?.standing(owner)?,
        Some(Standing::Open)
    ));
    save(&s.w, &reader, quote, 0)?;
    drop(reader);
    s.w = s.w.changed(|_, _| Ok(()))?;
    let reader = s.session(s.w.people.reader)?;
    assert!(matches!(
        reader.pin()?.cached_answer::<FieldBytes>(&quote)?,
        Some(Reply::Answered(0))
    ));
    let (mut worker, rx) = s.worker::<Solve>()?;
    worker.drain_due()?;
    let token = s.w.jobs.verify(&rx.try_recv()?)?;
    let pack = s.w.jobs.upload::<Solve>(&token, &wire(&[1])?)?.0;
    assert_eq!(publish(&s, token, vec![pack])?, owner);
    let pin = reader.pin()?;
    assert!(pin.cached_answer::<FieldBytes>(&quote)?.is_none());
    let Reply::Answered(bytes) = pin.with_job(|job| job.ask::<FieldBytes>(&quote))?;
    assert_eq!(bytes, tile_bytes()?);
    Ok(())
}
