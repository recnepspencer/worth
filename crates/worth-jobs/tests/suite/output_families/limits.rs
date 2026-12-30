//! End-to-end logical and directory bounds before and after deduplication.
use super::{
    open_part, pack_v1, publish, stage, wire, Error, FamilyLimits, Solve, Staging, Test, Tile,
};

#[test]
fn full_logical_gibibyte_fits_plus_framing_and_refuses_one_more_byte() -> Test {
    let s = Staging::new()?;
    let jobs = &s.w.jobs;
    let token = jobs.verify(&s.leases::<Solve>(&[1], s.w.workload())?.remove(0))?;
    // Repeated content keeps physical storage small. Every logical byte
    // must still count against the signed bound, before deduplication.
    let bytes = vec![0x52; 4 << 20];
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
    let (_, owner) = publish::<Solve>(&s, token, &packs, &keys)?;
    let pin = s.session(s.w.people.reader)?.pin()?;
    assert_eq!(open_part::<Tile, 2, _>(&pin, owner, 255)?, bytes);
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
    let (_, owner) = publish::<Solve>(&s, token, &packs, &keys)?;
    let s = s.reopen()?;
    let storage = s.w.home.storage();
    let pin = s.session(s.w.people.reader)?.pin()?;
    let before = storage.blob_reads();
    assert_eq!(
        open_part::<Tile, 2, _>(&pin, owner, 0)?,
        100u64.to_le_bytes()
    );
    assert_eq!(storage.blob_reads() - before, 1);
    Ok(())
}
