//! End-to-end logical and directory bounds before and after deduplication.
use super::{
    lease, pack_v1, publish, stage, wire, Body, Error, FamilyLimits, ReadPin, Solve, Staging, Test,
    Tile,
};

#[test]
fn full_logical_gibibyte_fits_plus_framing_and_refuses_one_more_byte() -> Test {
    let s = Staging::new()?;
    let jobs = &s.w.jobs;
    let token = jobs.verify(&lease(&s, &(0..256).collect::<Vec<_>>())?)?;
    // Repeated content keeps physical storage small. Every logical byte
    // must still count against the signed bound, before deduplication.
    let overhead = worth_value::encode_column(&Body::new([])?)?
        .as_bytes()
        .len();
    let payload = Body::new(vec![0x52; (4 << 20) - overhead])?;
    let bytes = worth_value::encode_column(&payload)?.into_vec();
    let keys = (0..256).collect::<Vec<_>>();
    let mut packs = Vec::new();
    let mut total = 0;
    for chunk in keys.chunks(15) {
        let entries = chunk
            .iter()
            .map(|&k| (k, bytes.as_slice()))
            .collect::<Vec<_>>();
        let pack = pack_v1(&entries)?;
        let (handle, ledger) = jobs.upload::<Solve>(&token, &pack)?;
        packs.push(handle);
        total += ledger.charged_bytes().get();
    }
    assert_eq!(total, 1 << 30);
    assert!(matches!(
        jobs.upload::<Solve>(&token, &pack_v1(&[(256, &[1])])?),
        Err(Error::FamilyTooLarge)
    ));
    let owner = publish(&s, token, packs)?;
    let pin = s.session(s.w.people.reader)?.pin()?;
    assert_eq!(pin.part::<Tile>(owner, 255)?, payload);
    Ok(())
}

#[test]
fn largest_directory_stays_inline_and_rejects_a_further_key() -> Test {
    let s = Staging::new()?;
    let keys = (0..FamilyLimits::MAX_PARTS).collect::<Vec<_>>();
    let (token, packs) = stage(&s, &keys, 256)?;
    assert!(matches!(
        s.w.jobs
            .upload::<Solve>(&token, &wire(&[FamilyLimits::MAX_PARTS])?),
        Err(Error::FamilyTooLarge)
    ));
    let owner = publish(&s, token, packs)?;
    let s = s.reopen()?;
    let storage = &s.w.home;
    let pin = s.session(s.w.people.reader)?.pin()?;
    let before = worth_query_ops::OpsHome::new(storage).blob_reads();
    assert_eq!(pin.parts::<Tile>(owner, ..)?.len(), 340);
    assert_eq!(worth_query_ops::OpsHome::new(storage).blob_reads(), before);
    assert_eq!(pin.part::<Tile>(owner, 0)?.as_bytes(), 100u64.to_le_bytes());
    assert_eq!(
        worth_query_ops::OpsHome::new(storage).blob_reads() - before,
        1
    );
    Ok(())
}
