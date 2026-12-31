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
use worth_query_decl::lowering::{FamilyAnswer, PartLayout};
use worth_query_decl::{
    BlobField, EntityRef, EvidenceRef, InlineBytes, ProducerRefusal, PurposeId, WorthBinaryValue,
    WorthEntity, WorthQuery, WorthRecipe,
};
use worth_query_host::{Confined, Run, Session, SnapshotRead, Standing, Work};
use worth_query_open::{AnswerRejection, UploadedParts};
use worth_query_ops::ReclaimLimits;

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

#[derive(WorthRecipe)]
#[worth(name = "desk.grid", question = EntityRef<Quote>,  output = Cells, refusal = Flawed,
        reads(Quote::{WANTED, FIRST, SECOND, SEALED}, Artifact::DATA, Restricted::DATA),
        memo(Quote::WANTED, Quote::FIRST, Quote::SECOND, Quote::SEALED, Artifact::DATA,
        Restricted::DATA))]
pub struct Grid;

impl Grid {
    pub(crate) fn evaluate<P>(
        r: &Confined<'_, P, Self>,
        quote: &EntityRef<Quote>,
    ) -> Result<
        Cells,
        worth_query_host::Demanded<<Self as worth_query_decl::lowering::WorthProducer>::Refusal>,
    >
    where
        P: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Quote>
            + worth_query_decl::lowering::Declares<
                worth_query_decl::lowering::Entity,
                super::worker_control::Artifact,
            > + worth_query_decl::lowering::Declares<
                worth_query_decl::lowering::Entity,
                super::input_blobs::Restricted,
            >,
    {
        let quote = *quote;
        let wanted = r.field(quote, Quote::WANTED)?.present();
        let wanted = wanted.ok_or_else(|| worth_query_host::Error::not_found_entity(quote.id()))?;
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
    for row in pin
        .query_with(Fields, worth_query_host::QueryOptions::All)?
        .rows()
    {
        let row = row.id()?;
        if matches!(pin.standing(row)?, Some(Standing::Current { .. })) {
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

mod publication;
