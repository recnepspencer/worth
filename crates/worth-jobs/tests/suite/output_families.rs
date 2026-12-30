//! Real packed admission, keyed class children, storage and crash recovery.
mod limits;
mod manifest;
use super::staging_world::{Staging, BULK};
use super::world::{Attach, Desk, RenderInput, StageAttach, Test, RENDER_PURPOSE, SCOPE};
use worth_jobs::{
    open_part, pack_v1, release_parts, require_family, AdmissionMode, Error, FamilyLimits,
    FamilyManifest, FamilyPart, JobAdmission, JobBlob, JobDispatch, JobLeaseToken, JobLimits,
    JobRun, JobStatus, PartIdentity, WorthJob,
};
use worth_query_decl::{
    Action, BlobField, Declares, Effect, EntityRef, FieldRef, WorthQuery, WorthSchema, Writes,
    WritesField,
};
use worth_query_host::{PurposeId, ReclaimLimits, Run, SnapshotRead};
use worth_store::{FaultEffect, FaultPlan};

#[derive(WorthSchema)]
#[worth(entity = "desk.field")]
pub struct Field {
    pub manifest: FamilyManifest,
    pub active: bool,
}

#[derive(WorthSchema)]
#[worth(entity = "desk.tile", disclosed_with = Field)]
pub struct Tile {
    pub owner: EntityRef<Field>,
    pub key: u64,
    pub data: Option<BlobField<u64>>,
}

#[derive(WorthQuery)]
#[worth(query = "desk.fields", from = Field, ability = Read, order_by(active))]
pub struct Fields;

#[derive(WorthQuery)]
#[worth(query = "desk.tiles", from = Tile, ability = Read, order_by(key))]
pub struct Tiles;

impl FamilyPart<2> for Tile {
    type Payload = u64;
    const PAYLOAD: FieldRef<Self, Option<BlobField<u64>>, 2> = Self::DATA;
    fn child(owner: EntityRef<Field>, identity: PartIdentity) -> Self {
        Self {
            owner,
            key: identity.key,
            data: None,
        }
    }
    fn manifest(owner: &Field) -> &FamilyManifest {
        &owner.manifest
    }
    fn active(owner: &Field) -> bool {
        owner.active
    }
}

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
    type Input = RenderInput;
    type Output = Vec<JobBlob>;
    type Admit = Attach;
}

pub struct ImportField;
impl WorthJob for ImportField {
    const DESTINATION: u64 = Solve::DESTINATION;
    const OPERATION: u64 = 2;
    const PURPOSE: PurposeId = RENDER_PURPOSE;
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(BULK);
    const MAX_BLOB_CHUNK_BYTES: usize = 4096;
    const LIMITS: JobLimits = JobLimits {
        family: Some(FamilyLimits {
            max_parts: 3,
            max_part_bytes: 8,
            max_bytes: 16,
        }),
        ..JobLimits::DEFAULT
    };
    type Input = RenderInput;
    type Output = Vec<JobBlob>;
    type Admit = StageAttach;
}

fn wire(keys: &[u64]) -> Test<Vec<u8>> {
    let bodies: Vec<_> = keys.iter().map(|key| (key + 100).to_le_bytes()).collect();
    let entries: Vec<_> = keys
        .iter()
        .copied()
        .zip(bodies.iter().map(|b| b.as_slice()))
        .collect();
    Ok(pack_v1(&entries)?)
}

fn publish<J: WorthJob<Output = Vec<JobBlob>>>(
    s: &Staging,
    token: JobLeaseToken,
    packs: &Vec<JobBlob>,
    keys: &[u64],
) -> Result<(JobAdmission, EntityRef<Field>), Error>
where
    Desk: Declares<Effect, JobDispatch<J>> + Declares<Action, J::Admit>,
    J::Admit: Writes<JobRun> + Writes<Field> + Writes<Tile> + WritesField<Tile, 2>,
{
    let mut id = None;
    let receipt =
        s.w.jobs
            .complete_job::<J>(token, packs, |d, output, custody| {
                id = Some(custody.publish_family::<Tile, 2, _, _>(
                    d.in_scope(SCOPE),
                    output,
                    keys,
                    |manifest| Field {
                        manifest,
                        active: true,
                    },
                )?);
                Ok(())
            })?;
    Ok((receipt, id.ok_or(Error::Corrupt)?))
}

fn stage(s: &Staging, keys: &[u64], per_pack: usize) -> Test<(JobLeaseToken, Vec<JobBlob>)> {
    let jobs = &s.w.jobs;
    let lease = s.leases::<Solve>(&[1], s.w.workload())?.remove(0);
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
    let (_, id) = publish::<Solve>(&s, token, &packs, &keys)?;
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
    assert_eq!(storage.blob_reads() - before, 0);
    assert_eq!(
        open_part::<Tile, 2, _>(&pin, id, 255)?,
        355u64.to_le_bytes()
    );
    assert_eq!(storage.blob_reads() - before, 1);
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
        jobs.upload::<ImportField>(&token, &pack_v1(&[(0, &[0; 9])])?),
        Err(Error::FamilyTooLarge)
    ));
    let pair = jobs.upload::<ImportField>(&token, &wire(&[1, 2])?)?.0;
    assert!(matches!(
        jobs.upload::<ImportField>(&token, &pack_v1(&[(3, &[1])])?),
        Err(Error::FamilyTooLarge)
    ));
    let (receipt, id) = publish::<ImportField>(&s, token, &vec![pair], &[1, 2])?;
    let intake = receipt.intake.ok_or("no intake")?;
    let reader = s.session(s.w.people.reader)?;
    assert!(!reader.pin()?.exists(id)?);
    let lead = s.session(s.lead)?;
    let intakes = jobs.intakes();
    intakes.land(BULK, &lead, intakes.preview_land(&lead, intake)?, None)?;
    require_family::<Tile, 2, _>(&reader.pin()?, id)?;
    Ok(())
}

fn mutations(s: &Staging) -> u64 {
    let c = s.w.home.media_counters();
    c.writes + c.syncs() + c.atomic_replaces + c.removals + c.truncations
}

#[test]
fn every_publication_write_wal_append_and_sync_recovers_zero_or_all() -> Test {
    for (n, per_pack) in [(40, 1), (257, 256)] {
        let keys = (0..n).collect::<Vec<_>>();
        let s = Staging::new()?;
        let (token, packs) = stage(&s, &keys, per_pack)?;
        assert_eq!(packs.len(), keys.len().div_ceil(per_pack));
        let before = mutations(&s);
        publish::<Solve>(&s, token, &packs, &keys)?;
        let after = mutations(&s);
        assert!(after >= before + 2);
        drop(s);
        let mut outcomes = [false; 2];
        for cut in before + 1..=after {
            for fault in [
                FaultEffect::CrashBefore,
                FaultEffect::CrashAfter,
                FaultEffect::TornWrite { keep: 31 },
            ] {
                let s = Staging::crashing(FaultPlan::crash_at_mutation(cut, fault))?;
                let (token, packs) = stage(&s, &keys, per_pack)?;
                let job = token.job();
                assert_eq!(mutations(&s), before);
                let result = publish::<Solve>(&s, token, &packs, &keys);
                assert_eq!(s.w.disk.crashes(), 1, "cut {cut}, {fault:?}: {result:?}");
                let s = s.reopen()?;
                let pin = s.session(s.w.people.reader)?.pin()?;
                let fields = pin.query_all(Fields)?;
                let tiles = pin.query_all(Tiles)?;
                let landed = matches!(s.status(job)?, JobStatus::Completed { .. });
                assert_eq!(fields.len(), usize::from(landed));
                assert_eq!(tiles.len(), if landed { keys.len() } else { 0 });
                if let Some(field) = fields.first() {
                    let id = field.id()?;
                    require_family::<Tile, 2, _>(&pin, id)?;
                    for (tile, key) in tiles.iter().zip(&keys) {
                        let tile = tile.decode()?;
                        assert_eq!((tile.owner, tile.key), (id, *key));
                        assert_eq!(
                            open_part::<Tile, 2, _>(&pin, id, *key)?,
                            (key + 100).to_le_bytes()
                        );
                    }
                    outcomes[1] = true;
                } else {
                    outcomes[0] = true;
                }
            }
        }
        assert_eq!(outcomes, [true, true]);
    }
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
        (72, 7),
        (72, 9),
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
    let (_, id) = publish::<Solve>(&s, token, &packs, &[1, 2])?;
    let pin = s.session(s.w.people.reader)?.pin()?;
    require_family::<Tile, 2, _>(&pin, id)?;
    let name = "blobs/segments/0000000000000001.seg";
    let bytes = s.w.disk.contents(name).ok_or("missing segment")?;
    let at = bytes
        .windows(8)
        .position(|w| w == 102u64.to_le_bytes())
        .ok_or("no second tile")?;
    assert!(s.w.disk.corrupt(name, at, &[0xee]));
    assert_eq!(open_part::<Tile, 2, _>(&pin, id, 1)?, 101u64.to_le_bytes());
    assert!(matches!(
        require_family::<Tile, 2, _>(&pin, id),
        Err(Error::PartUnavailable)
    ));
    assert!(open_part::<Tile, 2, _>(&pin, id, 2).is_err());
    Ok(())
}

#[test]
fn rejecting_an_intake_releases_blobs_only_after_the_last_read_pin() -> Test {
    let s = Staging::new()?;
    let token =
        s.w.jobs
            .verify(&s.imported::<ImportField>(&[1])?.remove(0))?;
    let pack = s.w.jobs.upload::<ImportField>(&token, &wire(&[1, 2])?)?.0;
    let (receipt, id) = publish::<ImportField>(&s, token, &vec![pack], &[1, 2])?;
    let intake = receipt.intake.ok_or("no intake")?;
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
