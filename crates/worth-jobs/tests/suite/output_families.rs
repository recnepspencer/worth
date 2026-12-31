//! Real packed admission, keyed part rows, storage and crash recovery.
mod limits;
mod manifest;
use super::input_blobs::Restricted;
use super::staging_world::{Staging, BULK};
use super::worker_control::Artifact;
use super::world::{files, Desk, Edit, Quote, Sheet, Test, LEASE, RENDER_PURPOSE, SCOPE};
use worth_jobs::{
    pack_v1, release_parts, require_family, AdmissionMode, Error, FamilyLimits, JobBlob,
    JobLeaseToken, JobLimits, JobOptions, Parts, ReadPin, SignedJobLease, WorthJob,
};
use worth_query_decl::{
    BlobField, EntityRef, EvidenceRef, FamilyAnswer, InlineBytes, PartLayout, ProducerRefusal,
    PurposeId, WorthBinaryValue, WorthEntity, WorthQuery,
};
use worth_query_host::{
    AnswerRejection, Confined, ReclaimLimits, Run, Session, Standing, UploadedParts, Work,
};

pub(super) type Body = InlineBytes<4194304>;

/// What a solver is told: the tiles to solve, over the quote's files.
#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "desk.cells")]
pub struct Cells {
    pub keys: Vec<u64>,
    pub files: Vec<BlobField<Sheet>>,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "desk.solve_refusal")]
pub enum Flawed {
    #[worth(say = "the solution is inactive")]
    Inactive,
    #[worth(say = "tile {key} holds nothing")]
    Hollow { key: u64 },
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "desk.grid", question = EntityRef<Quote>, output = Cells, refusal = Flawed,
        reads(Quote::{WANTED, FIRST, SECOND, SEALED}, Artifact::DATA, Restricted::DATA),
        memo(Quote::WANTED, Quote::FIRST, Quote::SECOND, Quote::SEALED, Artifact::DATA,
        Restricted::DATA))]
pub struct Grid;

impl Grid {
    pub(crate) fn evaluate<P>(
        r: &Confined<'_, P, Self>,
        quote: &EntityRef<Quote>,
    ) -> Result<Cells, worth_query_host::Demanded<<Self as worth_query_decl::WorthProducer>::Refusal>>
    where
        P: worth_query_decl::Declares<worth_query_decl::Entity, Quote>
            + worth_query_decl::Declares<worth_query_decl::Entity, super::worker_control::Artifact>
            + worth_query_decl::Declares<worth_query_decl::Entity, super::input_blobs::Restricted>,
    {
        let quote = *quote;
        let wanted = r.field(quote, Quote::WANTED)?.present();
        let wanted = wanted.ok_or(worth_query_host::Error::NotFound(quote.id()))?;
        Ok(Cells {
            files: files(r, quote)?,
            keys: wanted.tiles,
        })
    }
}

/// A solved field, whose tiles come with it.
#[derive(WorthEntity)]
#[worth(name = "desk.field", answers = Grid)]
pub struct Field {
    pub quote: EntityRef<Quote>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Grid>,
    #[worth(answer = job)]
    pub active: Option<bool>,
}

#[derive(WorthEntity)]
#[worth(name = "desk.tile", part_of = Field, key(key))]
pub struct Tile {
    pub owner: EntityRef<Field>,
    pub key: u64,
    #[worth(payload)]
    pub data: Option<BlobField<Body>>,
}

impl FamilyAnswer for Field {
    type Part = Tile;
    fn layout(cells: &Cells) -> Result<Vec<PartLayout<Tile>>, worth_query_decl::Error> {
        Ok(cells.keys.iter().map(|&key| (key, ())).collect())
    }
}

/// The desk's check of a field: it is active and no tile of it is hollow.
pub(super) fn tiled(
    active: bool,
    parts: &UploadedParts<'_, Field>,
    work: &Work,
) -> Result<(), AnswerRejection<Flawed>> {
    if !active {
        return Err(AnswerRejection::refused(Flawed::Inactive));
    }
    // Only the shortest payloads can be empty, so only those are opened.
    for (key, _) in parts.entries().filter(|(_, bytes)| *bytes < 16) {
        let tile = parts.open(key, work)?;
        if tile.is_none_or(|tile| tile.as_bytes().is_empty()) {
            return Err(AnswerRejection::refused(Flawed::Hollow { key }));
        }
    }
    Ok(())
}

#[derive(WorthQuery)]
#[worth(name = "desk.fields", from = Field, ability = Read, order_by(quote))]
pub struct Fields;

#[derive(WorthQuery)]
#[worth(name = "desk.tiles", from = Tile, ability = Read, order_by(key))]
pub struct Tiles;

pub struct Solve;
impl WorthJob for Solve {
    const DESTINATION: u64 = 987;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = RENDER_PURPOSE;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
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
    type Answer = Field;
}

pub struct ImportField;
impl WorthJob for ImportField {
    const DESTINATION: u64 = Solve::DESTINATION;
    const OPERATION: u64 = 2;
    const PURPOSE: PurposeId = RENDER_PURPOSE;
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(BULK);
    const LIMITS: JobLimits = JobLimits {
        max_upload_bytes: 4096,
        family: Some(FamilyLimits {
            max_parts: 3,
            max_part_bytes: 20,
            max_bytes: 40,
        }),
        ..JobLimits::DEFAULT
    };
    type Answer = Field;
}

/// Asks for a field, whose tiles come with it, and sets no limits for them.
pub struct Unlimited;
impl WorthJob for Unlimited {
    const DESTINATION: u64 = Solve::DESTINATION;
    const OPERATION: u64 = 3;
    const PURPOSE: PurposeId = RENDER_PURPOSE;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Answer = Field;
}

/// A quote asking for the tiles `keys`.
fn grid(keys: &[u64]) -> Quote {
    Quote {
        wanted: keys.to_vec().into(),
        ..Quote::of(1)
    }
}

fn lease(s: &Staging, keys: &[u64]) -> Test<SignedJobLease> {
    Ok(s.attempted::<Solve>([grid(keys)], s.w.workload(), 3)?
        .remove(0))
}

/// The fields solved on `session`'s branch whose question still stands.
pub(super) fn solved(session: &Session<Desk>) -> Test<Vec<EntityRef<Field>>> {
    let pin = session.pin()?;
    let mut fields = Vec::new();
    for row in pin.query_all(Fields)? {
        let row = row.id()?;
        if matches!(pin.standing(row)?, Some(Standing::Current(_))) {
            fields.push(row);
        }
    }
    Ok(fields)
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
    let fields = solved(&s.session(s.w.people.reader)?)?;
    Ok(*fields.first().ok_or("no owner")?)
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
    Ok((branch, *solved(&reader)?.first().ok_or("no owner")?))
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
    assert_eq!(
        pin.manifest(id)?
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
        let complete = || {
            jobs.complete_with::<ImportField>(jobs.verify(&lease)?, &true, Parts::new(vec![pack]))
        };
        let reader = s.session(s.w.people.reader)?;
        assert!(matches!(jobs.status(&reader, job), Err(Error::UnknownJob)));
        if change_before_completion {
            attach(&s.w, MAIN, Some(row), b"changed")?;
            assert!(matches!(complete(), Err(Error::JobEnded)));
            assert!(matches!(s.status(job)?, JobStatus::RefusedAuthority { .. }));
            assert!(solved(&reader)?.is_empty());
            assert!(reader.pin()?.query_all(Tiles)?.is_empty());
        } else {
            let first = complete()?;
            let intake = first.intake.ok_or("no intake")?;
            let lead = s.session(s.lead)?;
            let intakes = jobs.intakes();
            intakes.land(BULK, &lead, intakes.preview_land(&lead, intake)?, None)?;
            assert_eq!(solved(&reader)?.len(), 1);
            attach(&s.w, MAIN, Some(row), b"changed")?;
            assert_eq!(
                complete()?,
                JobAdmission {
                    stamp: None,
                    ..first
                }
            );
            assert!(solved(&reader)?.is_empty(), "the edit retired the field");
            assert_eq!(reader.pin()?.query_all(Tiles)?.len(), 2);
        }
        assert!(s.open(BULK)?.is_empty());
    }
    Ok(())
}

#[test]
fn family_answer_job_without_family_limits_is_refused() -> Test {
    let s = Staging::new()?;
    let jobs = &s.w.jobs;
    let options = JobOptions {
        authority: s.w.workload(),
        timeout: LEASE,
        max_attempts: 3,
    };
    let asked = s.w.ask::<Unlimited>(grid(&[1]), options);
    let refused = asked
        .is_err_and(|error| matches!(error.downcast_ref::<Error>(), Some(Error::InvalidConfig)));
    assert!(refused, "dispatched");
    let reader = s.session(s.w.people.reader)?;
    assert!(reader.pin()?.query_all(Fields)?.is_empty());

    let mounted = jobs.completions().kind::<Unlimited>();
    assert!(matches!(mounted, Err(Error::InvalidConfig)));
    let served = jobs.serve::<Unlimited>(s.w.home.worker(), |_| Ok(()));
    assert!(matches!(served, Err(Error::InvalidConfig)));

    // A live lease does not open the door, and the refusal costs it nothing.
    let lease = lease(&s, &[1])?;
    let token = || jobs.verify(&lease);
    let pack = jobs.upload::<Solve>(&token()?, &wire(&[1])?)?.0;
    let landed = jobs.complete::<Unlimited>(token()?, &true);
    assert!(matches!(landed, Err(Error::InvalidConfig)), "{landed:?}");
    assert!(solved(&reader)?.is_empty());
    let id = publish(&s, token()?, vec![pack])?;
    require_family(&reader.pin()?, id)?;
    Ok(())
}

mod packed_intake;
