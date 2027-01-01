//! Compare Lean's admission and retirement decisions with actual stored rows.
use super::{
    field, lease, publish, require_family, solved, stage, wire, Body, Error, Field, Flawed, Parts,
    Quote, ReadPin, Solve, Staging, Test, Tile, Tiles,
};
use crate::suite::formal_vectors::lean_vector;
use worth_id::Domain;
use worth_query_decl::lowering::Derivation;
use worth_query_host::SnapshotRead;
use worth_query_ops::PinnedSnapshotOpsExt;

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
    Ok(s.session(s.w.people.reader)?.pin()?.manifest(id)?.digest())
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
    assert!(solved(&reader)?.is_empty());
    assert!(reader
        .pin()?
        .query_with(Tiles, worth_query_host::QueryOptions::All)?
        .into_rows()
        .is_empty());
    let result = jobs.complete_with::<Solve>(jobs.verify(&lease)?, &true, Parts::new(handles));
    observed.push(u8::from(result.is_ok()));
    result?;
    let id = field(&s)?;
    let pin = reader.pin()?;
    let manifest = pin.manifest(id)?;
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
    let writer = s.session(s.w.people.ana)?;
    let quote = pin.view(id)?;
    let release = || -> Result<_, Error> {
        Ok(writer.execute_checked(
            &writer
                .plan(crate::suite::world::ReleaseTiles {
                    quote,
                    field: id,
                    keys: worth_query_decl::BoundedVec::new(vec![1])
                        .map_err(|_| Error::InvalidConfig)?,
                })
                .unwrap(),
            None,
            |_| Ok::<(), worth_jobs::Error>(()),
        )?)
    };
    // Only an answer whose question was edited gives up its payloads.
    assert!(matches!(release(), Err(Error::PartsMismatch)));
    writer.act(crate::suite::world::SetQuoteWanted {
        quote,
        wanted: vec![3].into(),
    })?;
    let last = reader.pin()?;
    release()?;
    let retired = reader.pin()?;
    for (key, entry) in [1u64, 2].into_iter().zip(manifest.entries()) {
        let part = retired.part_ref::<Tile>(id, key)?;
        assert_eq!(retired.row(part)?.data.is_some(), key == 2);
        assert_eq!(last.historical_part::<Tile>(id, key)?.identity, *entry);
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
        jobs.complete::<Solve>(token, &true),
        Err(Error::PartsMismatch)
    ));
    assert!(s
        .session(s.w.people.reader)?
        .pin()?
        .query_with(Tiles, worth_query_host::QueryOptions::All)?
        .into_rows()
        .is_empty());
    Ok(())
}

#[test]
fn the_check_reads_the_uploaded_parts_and_its_refusal_reaches_only_the_requester() -> Test {
    for (active, hollow, reason) in [
        (false, false, Flawed::Inactive),
        (true, true, Flawed::Hollow { key: 2 }),
    ] {
        let s = Staging::new()?;
        let jobs = &s.w.jobs;
        let token = jobs.verify(&lease(&s, &[1, 2])?)?;
        let job = token.job();
        let tile = |key, empty: bool| -> Test<_> {
            Ok((key, Body::new(if empty { vec![] } else { vec![7] })?))
        };
        let pack = Parts::<Field>::pack(&[tile(1, false)?, tile(2, hollow)?])?;
        let (pack, _) = jobs.upload::<Solve>(&token, &pack)?;
        let refused = jobs.complete_with::<Solve>(token, &active, Parts::new(vec![pack]));
        assert!(matches!(refused, Err(Error::AnswerRefused)), "{refused:?}");
        let ana = s.session(s.w.people.ana)?;
        assert_eq!(
            s.status(job)?,
            worth_jobs::JobStatus::AnswerRefused { attempt: 1 }
        );
        assert_eq!(jobs.refusal::<Solve>(&ana, job)?, Some(reason));
        let reader = s.session(s.w.people.reader)?;
        assert!(matches!(
            jobs.refusal::<Solve>(&reader, job),
            Err(Error::UnknownJob)
        ));
        assert!(solved(&reader)?.is_empty());
        assert!(reader
            .pin()?
            .query_with(Tiles, worth_query_host::QueryOptions::All)?
            .into_rows()
            .is_empty());
    }
    Ok(())
}

#[test]
fn an_ill_typed_payload_publishes_no_part_of_its_answer() -> Test {
    let s = Staging::new()?;
    let jobs = &s.w.jobs;
    let token = jobs.verify(&lease(&s, &[3])?)?;
    let (pack, _) = jobs.upload::<Solve>(&token, &worth_jobs::pack_v1(&[(3, &[9; 20])])?)?;
    assert!(jobs
        .complete_with::<Solve>(token, &true, Parts::new(vec![pack]))
        .is_err());
    let reader = s.session(s.w.people.reader)?;
    assert!(solved(&reader)?.is_empty());
    assert!(reader
        .pin()?
        .query_with(Tiles, worth_query_host::QueryOptions::All)?
        .into_rows()
        .is_empty());
    Ok(())
}

#[test]
fn picking_only_a_release_cannot_strip_a_current_family() -> Test {
    let s = Staging::new()?;
    let (token, packs) = stage(&s, &[1, 2], 2)?;
    let id = publish(&s, token, packs)?;
    let writer = s.session(s.w.people.ana)?;
    let quote = writer.pin()?.view(id)?;
    let fork = crate::suite::staging_world::feature(&s)?;
    writer.branches().switch(fork)?;
    writer.act(crate::suite::world::SetQuoteWanted {
        quote,
        wanted: vec![3].into(),
    })?;
    writer.execute_checked(
        &writer
            .plan(crate::suite::world::ReleaseTiles {
                quote,
                field: id,
                keys: worth_query_decl::BoundedVec::new(vec![1])?,
            })
            .unwrap(),
        None,
        |_| Ok::<(), worth_jobs::Error>(()),
    )?;
    let release = writer.branch_head()?.head();
    writer.branches().switch(worth_query_host::MAIN)?;
    let before = writer.branch_head()?;
    let result = writer.branches().cherry_pick(release);
    assert_eq!(
        result
            .err()
            .ok_or("release landed on current family")?
            .kind(),
        worth_query_host::RefusalKind::StalePlan
    );
    assert_eq!(writer.branch_head()?, before);
    assert_eq!(solved(&writer)?, [id]);
    require_family(&writer.pin()?, id)?;

    // The fork restores the input, so its net change only removes a tile.
    // Force a three-way merge onto a target whose question still stands.
    writer.branches().switch(fork)?;
    writer.act(crate::suite::world::SetQuoteWanted {
        quote,
        wanted: vec![1, 2].into(),
    })?;
    writer.branches().switch(worth_query_host::MAIN)?;
    s.grant_main(s.w.people.ana, "merge", &[worth_query_decl::Ability::Merge])?;
    crate::suite::world::quoted(&writer, Quote::of(8))?;
    let before = writer.branch_head()?;
    let review = writer
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(fork));
    assert_eq!(
        review.err().ok_or("review cleared a current tile")?.kind(),
        worth_query_host::RefusalKind::StalePlan
    );
    assert!(writer.branches().merge_branch(fork, None, None).is_err());
    assert_eq!(writer.branch_head()?, before);
    require_family(&writer.pin()?, id)?;

    // The same release is legal once this destination retires the owner.
    writer.act(crate::suite::world::SetQuoteWanted {
        quote,
        wanted: vec![4].into(),
    })?;
    writer.branches().cherry_pick(release)?;
    let pin = writer.pin()?;
    assert!(pin.row(pin.part_ref::<Tile>(id, 1)?)?.data.is_none());
    assert!(pin.row(pin.part_ref::<Tile>(id, 2)?)?.data.is_some());
    Ok(())
}

#[test]
fn a_merge_can_retire_an_answer_and_release_its_tile_together() -> Test {
    let s = Staging::new()?;
    let (token, packs) = stage(&s, &[1, 2], 2)?;
    let id = publish(&s, token, packs)?;
    let writer = s.session(s.w.people.ana)?;
    let quote = writer.pin()?.view(id)?;
    let fork = crate::suite::staging_world::feature(&s)?;
    writer.branches().switch(fork)?;
    writer.act(crate::suite::world::SetQuoteWanted {
        quote,
        wanted: vec![3].into(),
    })?;
    writer.execute_checked(
        &writer
            .plan(crate::suite::world::ReleaseTiles {
                quote,
                field: id,
                keys: worth_query_decl::BoundedVec::new(vec![1])?,
            })
            .unwrap(),
        None,
        |_| Ok::<(), worth_jobs::Error>(()),
    )?;
    writer.branches().switch(worth_query_host::MAIN)?;
    s.grant_main(s.w.people.ana, "merge", &[worth_query_decl::Ability::Merge])?;
    crate::suite::world::quoted(&writer, Quote::of(8))?;
    require_family(&writer.pin()?, id)?;
    let _review = writer
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(fork))?;
    writer.branches().merge_branch(fork, None, None)?;
    let pin = writer.pin()?;
    assert!(matches!(
        pin.standing(id)?,
        Some(worth_query_host::Standing::Retired { .. })
    ));
    assert!(pin.row(pin.part_ref::<Tile>(id, 1)?)?.data.is_none());
    assert!(pin.row(pin.part_ref::<Tile>(id, 2)?)?.data.is_some());
    Ok(())
}

#[test]
fn reverting_publication_restores_the_open_question_without_its_tiles() -> Test {
    let s = Staging::new()?;
    let (token, packs) = stage(&s, &[1, 2], 2)?;
    let id = publish(&s, token, packs)?;
    let writer = s.session(s.w.people.ana)?;
    let published = writer.branch_head()?.head();
    let before = writer.pin()?;
    require_family(&before, id)?;
    assert_eq!(
        before
            .query_with(Tiles, worth_query_host::QueryOptions::All)?
            .into_rows()
            .len(),
        2
    );
    writer.branches().revert_commit(published)?;
    let reverted = writer.pin()?;
    assert!(matches!(
        reverted.standing(id)?,
        Some(worth_query_host::Standing::Open)
    ));
    assert!(reverted
        .query_with(Tiles, worth_query_host::QueryOptions::All)?
        .into_rows()
        .is_empty());
    assert!(matches!(reverted.manifest(id), Err(Error::PartUnavailable)));
    require_family(&before, id)?;
    Ok(())
}

#[test]
fn reverting_publication_after_an_input_edit_withdraws_the_retired_family() -> Test {
    let s = Staging::new()?;
    let (token, packs) = stage(&s, &[1, 2], 2)?;
    let id = publish(&s, token, packs)?;
    let writer = s.session(s.w.people.ana)?;
    let published = writer.branch_head()?.head();
    let quote = writer.pin()?.view(id)?;
    writer.act(crate::suite::world::SetQuoteWanted {
        quote,
        wanted: vec![3].into(),
    })?;
    let before = writer.pin()?;
    assert!(matches!(
        before.standing(id)?,
        Some(super::Standing::Retired {
            historical: Some(true),
            ..
        })
    ));
    assert_eq!(
        before
            .query_with(Tiles, worth_query_host::QueryOptions::All)?
            .into_rows()
            .len(),
        2
    );
    writer.branches().revert_commit(published)?;
    let reverted = writer.pin()?;
    assert!(matches!(
        reverted.standing(id)?,
        Some(super::Standing::Retired {
            historical: None,
            ..
        })
    ));
    assert_eq!(reverted.row(quote)?.wanted.tiles, [3]);
    assert!(reverted
        .query_with(Tiles, worth_query_host::QueryOptions::All)?
        .into_rows()
        .is_empty());
    assert!(matches!(reverted.manifest(id), Err(Error::PartUnavailable)));
    Ok(())
}

#[test]
fn reverting_publication_after_the_deadline_withdraws_the_expired_family() -> Test {
    let s = Staging::new()?;
    let deadline =
        s.w.home
            .clock()?
            .checked_add_whole_micros(std::time::Duration::from_secs(1))?;
    let quote = Quote {
        until: Some(deadline),
        ..Quote::of(1)
    };
    let leases = s.attempted::<Solve>([quote], s.w.workload(), 3)?;
    let jobs = &s.w.jobs;
    let token = jobs.verify(leases.first().ok_or("no lease")?)?;
    let pack = jobs.upload::<Solve>(&token, &wire(&[1, 2])?)?.0;
    let id = publish(&s, token, vec![pack])?;
    let writer = s.session(s.w.people.ana)?;
    let published = writer.branch_head()?.head();
    require_family(&writer.pin()?, id)?;
    s.w.advance(std::time::Duration::from_secs(2))?;
    let before = writer.pin()?;
    assert!(matches!(
        before.standing(id)?,
        Some(super::Standing::Expired { at }) if at == deadline
    ));
    assert_eq!(
        before
            .query_with(Tiles, worth_query_host::QueryOptions::All)?
            .into_rows()
            .len(),
        2
    );
    assert!(before.answer_family(id)?.is_some());
    writer.branches().revert_commit(published)?;
    let reverted = writer.pin()?;
    assert!(matches!(
        reverted.standing(id)?,
        Some(super::Standing::Expired { at }) if at == deadline
    ));
    assert!(reverted.answer_family(id)?.is_none());
    assert!(reverted
        .query_with(Tiles, worth_query_host::QueryOptions::All)?
        .into_rows()
        .is_empty());
    assert!(matches!(reverted.manifest(id), Err(Error::PartUnavailable)));
    Ok(())
}
