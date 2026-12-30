//! Compare Lean's admission and retirement decisions with actual stored rows.
use super::{
    field, lease, publish, release_parts, require_family, stage, wire, Attach, Body, Error, Field,
    Fields, Parts, ReadPin, Run, SnapshotRead, Solve, Staging, Test, Tile, Tiles,
};
use crate::suite::formal_vectors::lean_vector;
use worth_query_host::{Derivation, Domain};

const MODEL: &str = include_str!("../../../../../proofs/lean/AdmissionSoundness/AnswerFamily.lean");

fn digest(entries: &[(u64, u64)]) -> Test<[u8; 32]> {
    let s = Staging::new()?;
    let jobs = &s.w.jobs;
    let token = jobs.verify(&lease(
        &s,
        &entries.iter().map(|e| e.0).collect::<Vec<_>>(),
    )?)?;
    let mut packs = Vec::new();
    for &(key, value) in entries {
        packs.push(
            jobs.upload::<Solve>(
                &token,
                &Parts::<Field>::pack(&[(key, Body::new(value.to_le_bytes())?)])?,
            )?
            .0,
        );
    }
    let id = publish(&s, token, packs)?;
    Ok(s.session(s.w.people.reader)?
        .pin()?
        .row(id)?
        .manifest
        .digest())
}

#[test]
fn lean_family_vector_matches_atomic_publication_membership_and_shared_retirement() -> Test {
    let mut observed = Vec::new();
    let s = Staging::new()?;
    let jobs = &s.w.jobs;
    let lease = lease(&s, &[1, 2])?;
    let first = jobs.upload::<Solve>(&jobs.verify(&lease)?, &wire(&[1])?)?.0;
    let missing = jobs.complete_with::<Solve>(jobs.verify(&lease)?, &true, Parts::new(vec![first]));
    observed.push(u8::from(missing.is_ok()));
    assert!(matches!(missing, Err(Error::PartsMismatch)));
    let second = jobs.upload::<Solve>(&jobs.verify(&lease)?, &wire(&[2])?)?.0;
    let handles = vec![second, first];
    let other = Staging::new()?;
    let other_jobs = &other.w.jobs;
    let wrong = super::lease(&other, &[1, 3])?;
    let token = other_jobs.verify(&wrong)?;
    let (pack, _) = other_jobs.upload::<Solve>(&token, &wire(&[1, 2])?)?;
    let replaced = other_jobs.complete_with::<Solve>(token, &true, Parts::new(vec![pack]));
    observed.push(u8::from(replaced.is_ok()));
    assert!(matches!(replaced, Err(Error::PartsMismatch)));
    let reader = s.session(s.w.people.reader)?;
    assert!(reader.pin()?.query_all(Fields)?.is_empty());
    assert!(reader.pin()?.query_all(Tiles)?.is_empty());
    let result = jobs.complete_with::<Solve>(jobs.verify(&lease)?, &true, Parts::new(handles));
    observed.push(u8::from(result.is_ok()));
    result?;
    let id = field(&s)?;
    let pin = reader.pin()?;
    let manifest = pin.row(id)?.manifest;
    let root = manifest.digest();
    assert_eq!(root, digest(&[(1, 101), (2, 102)])?);
    observed.push(u8::from(root != digest(&[(1, 101)])?));
    observed.push(u8::from(root != digest(&[(1, 101), (3, 102)])?));
    assert_ne!(root, digest(&[(1, 101), (2, 103)])?);
    let mut expected = Derivation::new(Domain::Effect)
        .fixed(b"worth.jobs.family.v1\0")
        .u64(2);
    for k in [1u64, 2] {
        let encoded = worth_value::encode_column(&Body::new((100 + k).to_le_bytes())?)?;
        let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, encoded.as_bytes());
        expected = expected
            .u64(k)
            .fixed(hash.as_ref())
            .u64(u64::try_from(encoded.as_bytes().len())?);
        observed.push(u8::from(pin.part::<Tile>(id, k).is_ok()));
    }
    assert_eq!(root, expected.finish());
    let actor = s.w.people.ana;
    let writer = s.session(actor)?;
    let premature =
        writer.try_act::<Attach, _, Error>(Run::Fresh, actor, None, |d| release_parts(d, id, &[1]));
    assert!(matches!(premature, Err(Error::PartsMismatch)));
    writer
        .try_act::<Attach, _, Error>(Run::Fresh, actor, None, |d| {
            d.retire_family(id)?;
            release_parts(d, id, &[1])
        })?
        .executed()?;
    let retired = reader.pin()?;
    assert_eq!(retired.row(id)?.manifest, manifest);
    for key in [1u64, 2] {
        let part = retired
            .class_child_keyed::<Tile>(id, &key.to_le_bytes())?
            .ok_or("missing identity")?;
        assert_eq!(retired.row(part)?.data.is_some(), key == 2);
        observed.push(u8::from(retired.part::<Tile>(id, key).is_ok()));
    }
    assert!(matches!(
        require_family(&retired, id),
        Err(Error::PartUnavailable)
    ));
    observed.push(u8::from(require_family(&pin, id).is_ok()));
    assert!(retired.historical_part::<Tile>(id, 1).is_err());
    assert_eq!(
        retired.historical_part::<Tile>(id, 2)?.value.as_bytes(),
        102u64.to_le_bytes()
    );
    assert!(pin.historical_part::<Tile>(id, 2).is_err());
    let other = Staging::new()?;
    let (token, packs) = stage(&other, &[1, 2], 2)?;
    let owner = publish(&other, token, packs)?;
    let name = "blobs/segments/0000000000000001.seg";
    let bytes = other.w.disk.contents(name).ok_or("missing segment")?;
    let at = bytes
        .windows(8)
        .position(|w| w == 102u64.to_le_bytes())
        .ok_or("no second tile")?;
    assert!(other.w.disk.corrupt(name, at, &[0xee]));
    let missing = require_family(&other.session(other.w.people.reader)?.pin()?, owner);
    observed.push(u8::from(missing.is_ok()));
    assert!(matches!(missing, Err(Error::PartUnavailable)));
    assert_eq!(observed, lean_vector(MODEL, "familyVector")?);
    Ok(())
}

#[test]
fn duplicate_cross_pack_keys_and_replayed_handles_cannot_publish_or_spend_tickets() -> Test {
    let s = Staging::new()?;
    let jobs = &s.w.jobs;
    let lease = lease(&s, &[1, 2, 3, 4])?;
    let token = jobs.verify(&lease)?;
    let a = jobs.upload::<Solve>(&token, &wire(&[1, 2])?)?.0;
    let b = jobs.upload::<Solve>(&token, &wire(&[2, 3])?)?.0;
    for handles in [vec![a, b], vec![a, a], vec![b]] {
        let refused = jobs.complete_with::<Solve>(jobs.verify(&lease)?, &true, Parts::new(handles));
        assert!(matches!(refused, Err(Error::PartsMismatch)));
    }
    assert!(matches!(
        jobs.complete_job::<Solve>(token, &true, |_, _, _| Ok(())),
        Err(Error::PartsMismatch)
    ));
    assert!(s
        .session(s.w.people.reader)?
        .pin()?
        .query_all(Tiles)?
        .is_empty());
    Ok(())
}

#[test]
fn inactive_answer_and_ill_typed_payload_cannot_publish() -> Test {
    let s = Staging::new()?;
    let (token, packs) = stage(&s, &[1, 2], 2)?;
    let result =
        s.w.jobs
            .complete_with::<Solve>(token, &false, Parts::new(packs));
    assert!(matches!(result, Err(Error::PartsMismatch)));
    let jobs = &s.w.jobs;
    let token = jobs.verify(&lease(&s, &[3])?)?;
    let (pack, _) = jobs.upload::<Solve>(&token, &worth_jobs::pack_v1(&[(3, &[9; 20])])?)?;
    assert!(jobs
        .complete_with::<Solve>(token, &true, Parts::new(vec![pack]))
        .is_err());
    let pin = s.session(s.w.people.reader)?.pin()?;
    assert!(pin.query_all(Fields)?.is_empty());
    assert!(pin.query_all(Tiles)?.is_empty());
    Ok(())
}
