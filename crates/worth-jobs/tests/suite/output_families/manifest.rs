//! Compare Lean's admission and retirement decisions with actual stored rows.
use super::{
    open_part, pack_v1, publish, release_parts, require_family, stage, wire, Attach, Error, Fields,
    JobBlob, Run, SnapshotRead, Solve, Staging, Test, Tile, Tiles,
};
use crate::suite::formal_vectors::lean_vector;
use worth_query_host::{Derivation, Domain};

const MODEL: &str = include_str!("../../../../../proofs/lean/AdmissionSoundness/AnswerFamily.lean");

fn digest(entries: &[(u64, u64)]) -> Test<[u8; 32]> {
    let s = Staging::new()?;
    let jobs = &s.w.jobs;
    let token = jobs.verify(&s.leases::<Solve>(&[1], s.w.workload())?.remove(0))?;
    let mut keys = Vec::new();
    let mut packs = Vec::new();
    for &(key, value) in entries {
        keys.push(key);
        packs.push(
            jobs.upload::<Solve>(&token, &pack_v1(&[(key, &value.to_le_bytes())])?)?
                .0,
        );
    }
    let (_, id) = publish::<Solve>(&s, token, &packs, &keys)?;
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
    let lease = s.leases::<Solve>(&[1], s.w.workload())?.remove(0);
    let first = jobs.upload::<Solve>(&jobs.verify(&lease)?, &wire(&[1])?)?.0;
    let missing = publish::<Solve>(&s, jobs.verify(&lease)?, &vec![first], &[1, 2]);
    observed.push(u8::from(missing.is_ok()));
    assert!(matches!(missing, Err(Error::PartsMismatch)));
    let second = jobs.upload::<Solve>(&jobs.verify(&lease)?, &wire(&[2])?)?.0;
    let handles = vec![second, first];
    let replaced = publish::<Solve>(&s, jobs.verify(&lease)?, &handles, &[1, 3]);
    observed.push(u8::from(replaced.is_ok()));
    assert!(matches!(replaced, Err(Error::PartsMismatch)));
    let reader = s.session(s.w.people.reader)?;
    assert!(reader.pin()?.query_all(Fields)?.is_empty());
    assert!(reader.pin()?.query_all(Tiles)?.is_empty());
    let result = publish::<Solve>(&s, jobs.verify(&lease)?, &handles, &[1, 2]);
    observed.push(u8::from(result.is_ok()));
    let (_, id) = result?;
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
        let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &(100 + k).to_le_bytes());
        expected = expected.u64(k).fixed(hash.as_ref()).u64(8);
        observed.push(u8::from(open_part::<Tile, 2, _>(&pin, id, k).is_ok()));
    }
    assert_eq!(root, expected.finish());
    let actor = s.w.people.ana;
    let writer = s.session(actor)?;
    let premature = writer.try_act::<Attach, _, Error>(Run::Fresh, actor, None, |d| {
        release_parts::<Tile, 2, _, _>(d, id, &[1])
    });
    assert!(matches!(premature, Err(Error::PartsMismatch)));
    writer
        .try_act::<Attach, _, Error>(Run::Fresh, actor, None, |d| {
            d.set(id, super::Field::ACTIVE, false)?;
            release_parts::<Tile, 2, _, _>(d, id, &[1])
        })?
        .executed()?;
    let retired = reader.pin()?;
    assert_eq!(retired.row(id)?.manifest, manifest);
    for key in [1u64, 2] {
        let part = retired
            .class_child_keyed::<Tile>(id, &key.to_le_bytes())?
            .ok_or("missing identity")?;
        assert_eq!(retired.row(part)?.data.is_some(), key == 2);
        observed.push(u8::from(open_part::<Tile, 2, _>(&retired, id, key).is_ok()));
    }
    assert!(matches!(
        require_family::<Tile, 2, _>(&retired, id),
        Err(Error::PartUnavailable)
    ));
    observed.push(u8::from(require_family::<Tile, 2, _>(&pin, id).is_ok()));
    let other = Staging::new()?;
    let (token, packs) = stage(&other, &[1, 2], 2)?;
    let (_, owner) = publish::<Solve>(&other, token, &packs, &[1, 2])?;
    let ana = other.w.people.ana;
    let session = other.session(ana)?;
    let tile = session
        .pin()?
        .class_child_keyed::<Tile>(owner, &2u64.to_le_bytes())?
        .ok_or("no tile")?;
    session
        .try_act::<Attach, _, Error>(Run::Fresh, ana, None, |d| {
            d.clear(tile, Tile::DATA)?;
            Ok(())
        })?
        .executed()?;
    let missing = require_family::<Tile, 2, _>(&session.pin()?, owner);
    observed.push(u8::from(missing.is_ok()));
    assert!(matches!(missing, Err(Error::PartUnavailable)));
    assert_eq!(observed, lean_vector(MODEL, "familyVector")?);
    Ok(())
}

#[test]
fn duplicate_cross_pack_keys_and_replayed_handles_cannot_publish_or_spend_tickets() -> Test {
    let s = Staging::new()?;
    let jobs = &s.w.jobs;
    let lease = s.leases::<Solve>(&[1], s.w.workload())?.remove(0);
    let token = jobs.verify(&lease)?;
    let a = jobs.upload::<Solve>(&token, &wire(&[1, 2])?)?.0;
    let b = jobs.upload::<Solve>(&token, &wire(&[2, 3])?)?.0;
    for handles in [vec![a, b], vec![a, a], vec![b]] {
        let refused = publish::<Solve>(&s, jobs.verify(&lease)?, &handles, &[1, 2, 3, 4]);
        assert!(matches!(refused, Err(Error::PartsMismatch)));
    }
    let empty: Vec<JobBlob> = Vec::new();
    assert!(matches!(
        jobs.complete_job::<Solve>(token, &empty, |_, _, _| Ok(())),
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
fn swallowing_a_failed_publication_cannot_commit_the_drafted_rows() -> Test {
    let s = Staging::new()?;
    let (token, packs) = stage(&s, &[1, 2], 2)?;
    let mut reached = false;
    let result =
        s.w.jobs
            .complete_job::<Solve>(token, &packs, |draft, output, custody| {
                let failed = custody.publish_family::<Tile, 2, _, _>(
                    draft.in_scope(super::SCOPE),
                    output,
                    &[1, 2],
                    |manifest| super::Field {
                        manifest,
                        active: false,
                    },
                );
                assert!(matches!(failed, Err(Error::PartsMismatch)));
                reached = true;
                Ok(())
            });
    assert!(reached);
    assert!(matches!(result, Err(Error::PartsMismatch)));
    let pin = s.session(s.w.people.reader)?.pin()?;
    assert!(pin.query_all(Fields)?.is_empty());
    assert!(pin.query_all(Tiles)?.is_empty());
    Ok(())
}
