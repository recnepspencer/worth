//! Real packed admission, keyed class children, storage and crash recovery.
mod limits;
mod manifest;
use super::staging_world::{Staging, BULK};
use super::world::{Attach, RenderInput, Request, StageAttach, Test, LEASE, RENDER_PURPOSE, SCOPE};
use worth_jobs::{
    enqueue, pack_v1, release_parts, require_family, AdmissionMode, Error, FamilyJob, FamilyLimits,
    FamilyManifest, JobBlob, JobLeaseToken, JobLimits, JobOptions, Parts, ReadPin, SignedJobLease,
    WorthJob,
};
use worth_query_decl::{BlobField, EntityRef, InlineBytes, WorthQuery, WorthSchema};
use worth_query_host::{PurposeId, ReclaimLimits, Run, ScopeKey, SnapshotRead};

type Body = InlineBytes<4194304>;

#[derive(WorthSchema)]
#[worth(entity = "desk.field", family = Tile)]
pub struct Field {
    pub manifest: FamilyManifest,
    pub active: bool,
}

#[derive(WorthSchema)]
#[worth(entity = "desk.tile", part_of = Field, key(key))]
pub struct Tile {
    pub owner: EntityRef<Field>,
    pub key: u64,
    #[worth(payload)]
    pub data: Option<BlobField<Body>>,
}

#[derive(WorthQuery)]
#[worth(query = "desk.fields", from = Field, ability = Read, order_by(active))]
pub struct Fields;

#[derive(WorthQuery)]
#[worth(query = "desk.tiles", from = Tile, ability = Read, order_by(key))]
pub struct Tiles;

pub struct Solve;
impl WorthJob for Solve {
    const DESTINATION: u64 = 987;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = RENDER_PURPOSE;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const MAX_BLOB_CHUNK_BYTES: usize = 64 << 20;
    const LIMITS: JobLimits = JobLimits {
        max_staged_blobs: 40,
        max_staged_bytes: (1 << 30) + 65536,
        family: Some(FamilyLimits {
            max_parts: FamilyLimits::MAX_PARTS,
            max_part_bytes: 4 << 20,
            max_bytes: 1 << 30,
        }),
        ..JobLimits::DEFAULT
    };
    type Input = Vec<u64>;
    type Output = bool;
    type Admit = Attach;
}

pub struct ImportField;
impl WorthJob for ImportField {
    const DESTINATION: u64 = Solve::DESTINATION;
    const OPERATION: u64 = 2;
    const PURPOSE: PurposeId = RENDER_PURPOSE;
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(BULK);
    const MAX_INPUT_BLOBS: usize = 1;
    const MAX_BLOB_CHUNK_BYTES: usize = 4096;
    const LIMITS: JobLimits = JobLimits {
        family: Some(FamilyLimits {
            max_parts: 3,
            max_part_bytes: 20,
            max_bytes: 40,
        }),
        ..JobLimits::DEFAULT
    };
    type Input = RenderInput;
    type Output = bool;
    type Admit = StageAttach;

    fn admit_answer(
        _: &RenderInput,
        active: &bool,
        _: &worth_jobs::JobBlobs,
        _: &worth_query_host::Work,
    ) -> Result<(), Error> {
        if !active {
            return Err(Error::ManifestRefused);
        }
        Ok(())
    }
}

impl FamilyJob for Solve {
    type Answer = Field;
    fn scope(_: &Vec<u64>) -> ScopeKey {
        SCOPE
    }
    fn layout(keys: &Vec<u64>) -> Result<Vec<(u64, ())>, Error> {
        Ok(keys.iter().map(|&key| (key, ())).collect())
    }
    fn answer(_: &Vec<u64>, active: &bool, manifest: FamilyManifest) -> Result<Field, Error> {
        Ok(Field {
            manifest,
            active: *active,
        })
    }
}

impl FamilyJob for ImportField {
    type Answer = Field;
    fn scope(_: &RenderInput) -> ScopeKey {
        SCOPE
    }
    fn layout(input: &RenderInput) -> Result<Vec<(u64, ())>, Error> {
        Ok(vec![(input.quote, ()), (input.quote + 1, ())])
    }
    fn answer(_: &RenderInput, active: &bool, manifest: FamilyManifest) -> Result<Field, Error> {
        Ok(Field {
            manifest,
            active: *active,
        })
    }
}

fn lease(s: &Staging, keys: &[u64]) -> Test<SignedJobLease> {
    let who = s.w.people.ana;
    let options = JobOptions {
        authority: s.w.workload(),
        timeout: LEASE,
        max_attempts: 3,
    };
    let input = keys.to_vec();
    s.session(who)?
        .try_act::<Request, _, Error>(Run::Fresh, who, None, |draft| {
            enqueue::<Solve>(draft, &input, options)
        })?
        .executed()?;
    let (mut worker, received) = s.worker::<Solve>()?;
    worker.drain_due()?;
    Ok(received.try_recv()?)
}

fn wire(keys: &[u64]) -> Test<Vec<u8>> {
    let entries = keys
        .iter()
        .map(|&key| Ok((key, Body::new((key + 100).to_le_bytes())?)))
        .collect::<Test<Vec<_>>>()?;
    Ok(Parts::<Field>::pack(&entries)?)
}

fn publish(s: &Staging, token: JobLeaseToken, packs: Vec<JobBlob>) -> Test<EntityRef<Field>> {
    s.w.jobs
        .complete_with::<Solve>(token, &true, Parts::new(packs))?;
    field(s)
}

fn field(s: &Staging) -> Test<EntityRef<Field>> {
    Ok(s.session(s.w.people.reader)?
        .pin()?
        .query_all(Fields)?
        .first()
        .ok_or("no owner")?
        .id()?)
}

fn intake(
    s: &Staging,
    token: JobLeaseToken,
    pack: JobBlob,
) -> Test<(worth_query_host::BranchId, EntityRef<Field>)> {
    let receipt =
        s.w.jobs
            .complete_with::<ImportField>(token, &true, Parts::new(vec![pack]))?;
    let branch = receipt.intake.ok_or("no intake")?;
    let reader = s.session(s.w.people.reader)?;
    reader.branches().switch(branch)?;
    Ok((
        branch,
        reader
            .pin()?
            .query_all(Fields)?
            .first()
            .ok_or("no owner")?
            .id()?,
    ))
}

fn stage(s: &Staging, keys: &[u64], per_pack: usize) -> Test<(JobLeaseToken, Vec<JobBlob>)> {
    let jobs = &s.w.jobs;
    let lease = lease(s, keys)?;
    let token = jobs.verify(&lease)?;
    let mut packs = Vec::new();
    for chunk in keys.chunks(per_pack).rev() {
        packs.push(jobs.upload::<Solve>(&token, &wire(chunk)?)?.0);
    }
    Ok((token, packs))
}

#[test]
fn opening_one_of_256_after_reopen_reads_one_blob() -> Test {
    let s = Staging::new()?;
    let keys = (0..256).collect::<Vec<_>>();
    let (token, packs) = stage(&s, &keys, 256)?;
    let id = publish(&s, token, packs)?;
    let s = s.reopen()?;
    let pin = s.session(s.w.people.reader)?.pin()?;
    let storage = s.w.home.storage();
    let before = storage.blob_reads();
    let field = pin.row(id)?;
    assert_eq!(
        field
            .manifest
            .entries()
            .iter()
            .map(|p| p.key)
            .collect::<Vec<_>>(),
        keys
    );
    let page = pin.parts::<Tile>(id, 251..255)?;
    assert_eq!(
        page.iter().map(|t| t.key).collect::<Vec<_>>(),
        [251, 252, 253, 254]
    );
    assert_eq!(storage.blob_reads() - before, 0);
    assert_eq!(pin.part::<Tile>(id, 255)?.as_bytes(), 355u64.to_le_bytes());
    assert_eq!(storage.blob_reads() - before, 1);
    Ok(())
}

#[test]
fn packed_admission_fences_changed_inputs_but_replays_a_landed_receipt() -> Test {
    use super::input_blobs::{attach, request};
    use worth_jobs::{JobAdmission, JobAuthority, JobStatus};
    use worth_query_host::MAIN;

    for change_before_completion in [true, false] {
        let s = Staging::new()?;
        let row = attach(&s.w, MAIN, None, b"original")?;
        let job =
            request::<ImportField>(&s.w, MAIN, &[row], JobAuthority::Workload(s.importer), 3)?;
        let (mut worker, rx) = s.worker::<ImportField>()?;
        worker.drain_due()?;
        let lease = rx.try_recv()?;
        let jobs = &s.w.jobs;
        let pack = jobs
            .upload::<ImportField>(&jobs.verify(&lease)?, &wire(&[1, 2])?)?
            .0;
        let complete = |active| {
            jobs.complete_with::<ImportField>(jobs.verify(&lease)?, &active, Parts::new(vec![pack]))
        };
        let reader = s.session(s.w.people.reader)?;
        assert!(matches!(jobs.status(&reader, job), Err(Error::UnknownJob)));
        if change_before_completion {
            attach(&s.w, MAIN, Some(row), b"changed")?;
            assert!(matches!(complete(true), Err(Error::JobEnded)));
            assert!(matches!(s.status(job)?, JobStatus::RefusedAuthority { .. }));
            assert!(reader.pin()?.query_all(Fields)?.is_empty());
            assert!(reader.pin()?.query_all(Tiles)?.is_empty());
        } else {
            assert!(matches!(complete(false), Err(Error::ManifestRefused)));
            let first = complete(true)?;
            let intake = first.intake.ok_or("no intake")?;
            let lead = s.session(s.lead)?;
            let intakes = jobs.intakes();
            intakes.land(BULK, &lead, intakes.preview_land(&lead, intake)?, None)?;
            attach(&s.w, MAIN, Some(row), b"changed")?;
            assert_eq!(
                complete(true)?,
                JobAdmission {
                    stamp: None,
                    ..first
                }
            );
            assert_eq!(reader.pin()?.query_all(Fields)?.len(), 1);
            assert_eq!(reader.pin()?.query_all(Tiles)?.len(), 2);
        }
        assert!(s.open(BULK)?.is_empty());
    }
    Ok(())
}

#[test]
fn staged_limits_apply_after_unpack_and_survive_landing() -> Test {
    let s = Staging::new()?;
    let lease = s.imported::<ImportField>(&[1])?.remove(0);
    let jobs = &s.w.jobs;
    let token = jobs.verify(&lease)?;
    assert_eq!(token.family_limits(), ImportField::LIMITS.family);
    assert!(matches!(
        jobs.upload::<ImportField>(&token, &pack_v1(&[(0, &[0; 21])])?),
        Err(Error::FamilyTooLarge)
    ));
    let pair = jobs.upload::<ImportField>(&token, &wire(&[1, 2])?)?.0;
    assert!(matches!(
        jobs.upload::<ImportField>(&token, &pack_v1(&[(3, &[1])])?),
        Err(Error::FamilyTooLarge)
    ));
    let (intake, id) = intake(&s, token, pair)?;
    let reader = s.session(s.w.people.reader)?;
    assert!(!reader.pin()?.exists(id)?);
    let lead = s.session(s.lead)?;
    let intakes = jobs.intakes();
    intakes.land(BULK, &lead, intakes.preview_land(&lead, intake)?, None)?;
    require_family(&reader.pin()?, id)?;
    Ok(())
}

#[test]
fn malformed_directories_and_digest_mismatches_never_spend_a_slot() -> Test {
    let s = Staging::new()?;
    let jobs = &s.w.jobs;
    let token = jobs.verify(&s.imported::<ImportField>(&[1])?.remove(0))?;
    let original = wire(&[1, 2])?;
    for (offset, value) in [
        (3, 2),
        (4, 3),
        (16, 1),
        (24, 0),
        (64, 1),
        (72, 19),
        (72, 21),
        (88, 99),
    ] {
        let mut wire = original.clone();
        *wire.get_mut(offset).ok_or("bad fixture")? = value;
        assert!(
            matches!(
                jobs.upload::<ImportField>(&token, &wire),
                Err(Error::PartsMismatch)
            ),
            "offset {offset}"
        );
    }
    let mut extra = original.clone();
    extra.push(0);
    assert!(matches!(
        jobs.upload::<ImportField>(&token, &extra),
        Err(Error::PartsMismatch)
    ));
    jobs.upload::<ImportField>(&token, &original)?;
    Ok(())
}

#[test]
fn unclaimed_packed_tickets_expire_after_crash() -> Test {
    let s = Staging::new()?;
    stage(&s, &[2, 4, 8], 3)?;
    let s = s.reopen()?;
    let storage = s.w.home.storage();
    assert_eq!(
        storage
            .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?
            .chunks_removed,
        0
    );
    s.w.advance(std::time::Duration::from_secs(86401))?;
    assert_eq!(
        storage
            .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?
            .chunks_removed,
        3
    );
    Ok(())
}

#[test]
fn a_damaged_sibling_refuses_reliance_without_reading_it_for_an_independent_open() -> Test {
    let s = Staging::new()?;
    let (token, packs) = stage(&s, &[1, 2], 2)?;
    let id = publish(&s, token, packs)?;
    let pin = s.session(s.w.people.reader)?.pin()?;
    require_family(&pin, id)?;
    let name = "blobs/segments/0000000000000001.seg";
    let bytes = s.w.disk.contents(name).ok_or("missing segment")?;
    let at = bytes
        .windows(8)
        .position(|w| w == 102u64.to_le_bytes())
        .ok_or("no second tile")?;
    assert!(s.w.disk.corrupt(name, at, &[0xee]));
    assert_eq!(pin.part::<Tile>(id, 1)?.as_bytes(), 101u64.to_le_bytes());
    assert!(matches!(
        require_family(&pin, id),
        Err(Error::PartUnavailable)
    ));
    assert!(pin.part::<Tile>(id, 2).is_err());
    Ok(())
}

#[test]
fn rejecting_an_intake_releases_blobs_only_after_the_last_read_pin() -> Test {
    let s = Staging::new()?;
    let token =
        s.w.jobs
            .verify(&s.imported::<ImportField>(&[1])?.remove(0))?;
    let pack = s.w.jobs.upload::<ImportField>(&token, &wire(&[1, 2])?)?.0;
    let (intake, id) = intake(&s, token, pack)?;
    let reader = s.session(s.w.people.reader)?;
    reader.branches().switch(intake)?;
    let pin = reader.pin()?;
    let one = pin
        .class_child_keyed::<Tile>(id, &1u64.to_le_bytes())?
        .ok_or("no tile")?;
    let hold = pin.open_blob(one, Tile::DATA)?.ok_or("no blob")?;
    drop(pin);
    drop(reader);
    let storage = s.w.home.storage();
    assert_eq!(
        storage
            .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?
            .chunks_removed,
        0
    );
    s.w.jobs
        .intakes()
        .reject(BULK, &s.session(s.lead)?, intake)?;
    assert_eq!(
        storage
            .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?
            .chunks_removed,
        1
    );
    drop(hold);
    assert_eq!(
        storage
            .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?
            .chunks_removed,
        1
    );
    Ok(())
}

#[test]
fn remote_completion_binds_handles_and_revocation_hides_the_family_before_io() -> Test {
    use worth_query_host::{Ability, GrantTarget};
    use worth_value::{encode_column, InlineBytes};
    let s = Staging::new()?;
    let signed = lease(&s, &[1, 2])?;
    let jobs = &s.w.jobs;
    let token = jobs.verify(&signed)?;
    let pack = jobs.upload::<Solve>(&token, &wire(&[1, 2])?)?.0;
    assert!(matches!(
        jobs.completions().kind::<Solve>(|_, _, _| Ok(())),
        Err(Error::InvalidConfig)
    ));
    let routes = jobs.completions().family::<Solve>()?;
    let body = worth_jobs::JobCompletion {
        lease: InlineBytes::try_new(signed.as_bytes().to_vec())?,
        output: InlineBytes::try_new(Parts::<Field>::new(vec![pack]).encode::<Solve>(&true)?)?,
    };
    let bytes = encode_column(&body)?;
    assert!(routes.complete(bytes.as_bytes())?.stamp.is_some());
    assert!(jobs
        .complete_with::<Solve>(token, &true, Parts::new(vec![pack]))?
        .stamp
        .is_none());
    assert!(matches!(
        jobs.complete_with::<Solve>(jobs.verify(&signed)?, &true, Parts::new(vec![])),
        Err(Error::JobEnded)
    ));
    let id = field(&s)?;
    let reader = s.session(s.w.people.reader)?;
    let shown = reader.durable_shown()?;
    assert_eq!(shown.parts::<Tile>(id, ..)?.len(), 2);
    assert_eq!(shown.part::<Tile>(id, 1)?.as_bytes(), 101u64.to_le_bytes());
    let g = s.w.home.governance();
    let outsider = g.register_principal(b"outsider")?;
    s.grant_main(outsider, "outsider@main", &[Ability::Enter, Ability::Read])?;
    let hidden = s.session(outsider)?.pin()?;
    let storage = s.w.home.storage();
    let before = storage.blob_reads();
    for key in [1, 3] {
        assert!(matches!(
            hidden.part::<Tile>(id, key),
            Err(Error::PartUnavailable)
        ));
        assert!(matches!(
            hidden.parts::<Tile>(id, key..),
            Err(Error::PartUnavailable)
        ));
        assert!(matches!(
            hidden.historical_part::<Tile>(id, key),
            Err(Error::PartUnavailable)
        ));
    }
    g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"reader"))?;
    assert!(shown.part::<Tile>(id, 1).is_err());
    assert!(shown.parts::<Tile>(id, ..).is_err());
    assert_eq!(storage.blob_reads(), before);
    Ok(())
}
