//! Enumerate actual mutations, including ticket writes, WAL appends and syncs.
//! The oracle derives every expected coordinate and byte from the input count.
use super::world::{config, desk, enroll, Custody, Desk, Edit, People, Request, HOME, SCOPE};
use dst_court::Rng;
use std::{
    sync::{mpsc, Arc},
    time::Duration,
};
use worth_jobs::{
    AdmissionMode, Error, FamilyLimits, JobAuthority, JobHost, JobLeaseToken, JobLimits,
    JobOptions, JobStatus, Parts, ReadPin, WorthJob,
};
use worth_query_decl::{
    BlobField, EntityRef, EvidenceRef, FamilyAnswer, PartLayout, ProducerRefusal, PurposeId,
    Timestamp, WorthEntity, WorthQuery,
};
use worth_query_host::{
    AnswerRejection, ArchivePlan, BackupArchive, BackupRequest, Confined, CursorKey, HomeConfig,
    HomeId, ManualClock, PinnedSnapshot, RamDisk, RamMedia, ReclaimLimits, RecoveryLimits, Run,
    Standing,
};
use worth_store::{FaultEffect, FaultPlan, StoreConfig};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// What a mesh is asked about: how many blocks it is to have.
#[derive(WorthEntity)]
#[worth(name = "desk.model")]
pub struct Model {
    pub count: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "desk.mesh_refusal")]
pub enum Miscounted {
    #[worth(say = "{told} blocks were told, not the {asked} asked for")]
    Blocks { asked: u32, told: u32 },
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "desk.grid", question = EntityRef<Model>, reads(Model::COUNT), memo(Model::COUNT),
        output = u32, refusal = Miscounted)]
pub struct Grid;

impl Grid {
    pub(crate) fn evaluate(
        reads: &Confined<'_, Desk, Self>,
        model: &EntityRef<Model>,
    ) -> Result<u32, worth_query_host::Demanded<<Self as worth_query_decl::WorthProducer>::Refusal>>
    {
        let model = *model;
        let count = reads.field(model, Model::COUNT)?.present();
        count
            .ok_or(worth_query_host::Error::NotFound(model.id()))
            .map_err(Into::into)
    }
}

/// The check of a mesh: its worker tells back the count it was asked for.
pub fn solved(asked: u32, told: u32) -> Result<(), AnswerRejection<Miscounted>> {
    if asked != told {
        return Err(AnswerRejection::refused(Miscounted::Blocks { asked, told }));
    }
    Ok(())
}

#[derive(WorthEntity)]
#[worth(name = "desk.mesh", answers = Grid)]
pub struct Mesh {
    pub model: EntityRef<Model>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Grid>,
    #[worth(answer = job)]
    pub count: Option<u32>,
}

#[derive(WorthEntity)]
#[worth(name = "desk.block", part_of = Mesh, key(step, region))]
pub struct Block {
    pub mesh: EntityRef<Mesh>,
    pub step: u32,
    pub region: u32,
    pub nodes: u64,
    #[worth(payload)]
    pub field: Option<BlobField<u64>>,
}

impl FamilyAnswer for Mesh {
    type Part = Block;

    fn layout(count: &u32) -> Result<Vec<PartLayout<Block>>, worth_query_decl::Error> {
        Ok((0..*count)
            .map(|i| ((i / 8, i % 8), (u64::from(i) + 10,)))
            .collect())
    }
}

#[derive(WorthQuery)]
#[worth(name = "desk.meshes", from = Mesh, ability = Read, order_by(model))]
pub struct Meshes;
#[derive(WorthQuery)]
#[worth(name = "desk.blocks", from = Block, ability = Read, order_by(step, region))]
pub struct Blocks;

pub struct Solve;
impl WorthJob for Solve {
    const DESTINATION: u64 = 987;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PurposeId::new(7);
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const LIMITS: JobLimits = JobLimits {
        max_staged_blobs: 40,
        max_upload_bytes: 65536,
        family: Some(FamilyLimits {
            max_parts: 340,
            max_part_bytes: 16,
            max_bytes: 5440,
        }),
        ..JobLimits::DEFAULT
    };
    type Answer = Mesh;
}

struct Case {
    clock: Arc<ManualClock>,
    disk: RamDisk,
    people: People,
    custody: Custody,
    jobs: JobHost<Desk>,
}

impl Case {
    fn new(plan: FaultPlan) -> Test<Self> {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        let disk = RamDisk::new();
        let cfg = HomeConfig::from_store(
            StoreConfig::new(HOME).with_blob_segment_bytes(128 << 10),
            clock.clone(),
            CursorKey::new([7; 32]),
        );
        let (home, _) = desk(RamMedia::with_faults(&disk, plan), cfg).open()?;
        let people = enroll(&home);
        let custody = Custody::new();
        let jobs = JobHost::open(home, custody.signer())?;
        Ok(Self {
            clock,
            disk,
            people,
            custody,
            jobs,
        })
    }

    fn lease(&self, n: u32) -> Test<JobLeaseToken> {
        let options = JobOptions {
            authority: JobAuthority::Workload(self.people.robot),
            timeout: Duration::from_secs(60),
            max_attempts: 3,
        };
        let home = self.jobs.home();
        let actor = self.people.clerk;
        let session = home.session(actor)?;
        let model = session
            .act::<Edit, _>(Run::Fresh, actor, None, |d| {
                d.in_scope(SCOPE).insert(Model { count: n })
            })?
            .executed()?
            .0;
        session
            .try_act::<Request, _, Error>(Run::Fresh, model.id(), None, |d| {
                let asked = d.ask::<Mesh>(model)?;
                self.jobs.dispatch::<Solve>(d, &asked, options)
            })?
            .executed()?;
        let (send, recv) = mpsc::channel();
        let mut worker = self
            .jobs
            .serve::<Solve>(home.worker(), move |issued| {
                send.send(issued.lease).map_err(|_| Error::InvalidConfig)
            })?
            .build()?;
        worker.drain_due()?;
        Ok(self.jobs.verify(&recv.try_recv()?)?)
    }

    fn upload(&self, lease: &JobLeaseToken, n: u32, per_pack: usize) -> Test<Parts<Mesh>> {
        let mut handles = Vec::new();
        let entries = (0..n)
            .map(|i| ((i / 8, i % 8), u64::from(i) + 100))
            .collect::<Vec<_>>();
        for group in entries.chunks(per_pack).rev() {
            handles.push(
                self.jobs
                    .upload::<Solve>(lease, &Parts::<Mesh>::pack(group)?)?
                    .0,
            );
        }
        Ok(Parts::new(handles))
    }

    fn mutations(&self) -> u64 {
        let c = self.jobs.home().media_counters();
        c.writes + c.syncs() + c.atomic_replaces + c.removals + c.truncations
    }

    fn reopen(self) -> Test<Self> {
        drop(self.jobs);
        self.disk.crash();
        let (home, _) = desk(RamMedia::new(&self.disk), config(HOME, &self.clock)).open()?;
        let jobs = JobHost::open(home, self.custody.signer())?;
        Ok(Self { jobs, ..self })
    }

    fn pin(&self) -> Test<PinnedSnapshot<Desk>> {
        Ok(self.jobs.home().session(self.people.reader)?.pin()?)
    }
}

/// The one mesh solved, whose question still stands, and its count.
fn mesh(pin: &PinnedSnapshot<Desk>) -> Test<Option<(EntityRef<Mesh>, u32)>> {
    let mut landed = Vec::new();
    for row in pin.query_all(Meshes)? {
        let row = row.id()?;
        if let Some(Standing::Current(found)) = pin.standing(row)? {
            landed.push((row, *found.value()));
        }
    }
    assert!(landed.len() < 2, "one mesh was asked for");
    Ok(landed.pop())
}

fn verify(pin: &PinnedSnapshot<Desk>, n: u32) -> Test {
    let landed = mesh(pin)?;
    assert_eq!(landed.is_some(), n != 0);
    let blocks = pin.query_all(Blocks)?;
    assert_eq!(blocks.len(), n as usize);
    if let Some((id, count)) = landed {
        assert_eq!(count, n);
        assert_eq!(pin.parts::<Block>(id, ..)?.len(), n as usize);
        for (i, block) in blocks.iter().enumerate() {
            let row = block.decode()?;
            assert_eq!(row.mesh, id);
            assert_eq!(
                (row.step as usize, row.region as usize, row.nodes),
                (i / 8, i % 8, i as u64 + 10)
            );
            assert_eq!(
                pin.part::<Block>(id, (row.step, row.region))?,
                i as u64 + 100
            );
        }
    }
    Ok(())
}

#[test]
fn every_upload_cut_recovers_empty_and_collects_orphans() -> Test {
    cuts(3, 3, true)
}

#[test]
fn every_publication_cut_recovers_every_pack_or_none_and_collects_orphans() -> Test {
    cuts(40, 1, false)
}

/// Loses power at every storage mutation of the upload of `n` parts, or of
/// their publication, before it, after it and halfway through it.
fn cuts(n: u32, per_pack: usize, uploading: bool) -> Test {
    let baseline = Case::new(FaultPlan::none())?;
    let token = baseline.lease(n)?;
    let start = baseline.mutations();
    let parts = baseline.upload(&token, n, per_pack)?;
    let staged = baseline.mutations();
    baseline.jobs.complete_with::<Solve>(token, &n, parts)?;
    let (before, after) = if uploading {
        (start, staged)
    } else {
        (staged, baseline.mutations())
    };
    assert!(after > before);
    drop(baseline);
    let mut outcomes = [0; 2];
    for cut in before + 1..=after {
        for fault in [
            FaultEffect::CrashBefore,
            FaultEffect::CrashAfter,
            FaultEffect::TornWrite { keep: 31 },
        ] {
            let case = Case::new(FaultPlan::crash_at_mutation(cut, fault))?;
            let token = case.lease(n)?;
            let job = token.job();
            if uploading {
                assert_eq!(case.mutations(), before);
                drop(case.upload(&token, n, per_pack));
            } else {
                let parts = case.upload(&token, n, per_pack)?;
                assert_eq!(case.mutations(), before);
                drop(case.jobs.complete_with::<Solve>(token, &n, parts));
            }
            assert_eq!(case.disk.crashes(), 1, "cut {cut}, {fault:?}");
            let case = case.reopen()?;
            let viewer = case.jobs.home().session(case.people.clerk)?;
            let landed = matches!(case.jobs.status(&viewer, job)?, JobStatus::Completed { .. });
            outcomes[usize::from(landed)] += 1;
            let expected = if landed { n } else { 0 };
            verify(&case.pin()?, expected)?;
            case.clock.advance(Duration::from_secs(86401))?;
            let storage = case.jobs.home().storage();
            // Home expires custody in bounded batches. The ordinary effect
            // probe then fences the expired attempt and clears its spilled
            // upload directory, which is a live record until that fence.
            for _ in 0..=n {
                if !storage
                    .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?
                    .more_remaining
                {
                    break;
                }
            }
            if !landed {
                case.jobs
                    .serve::<Solve>(case.jobs.home().worker(), |_| Ok(()))?
                    .build()?
                    .drain_due()?;
                storage.reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
            }
            let scrub = storage.scrub_step(512)?;
            assert!(scrub.completed_pass && scrub.corrupt_chunks.is_empty());
            assert_eq!(
                scrub.chunks_checked,
                u64::from(expected),
                "cut {cut}, {fault:?}"
            );
            if landed {
                let pin = case.pin()?;
                let (id, _) = mesh(&pin)?.ok_or("no mesh landed")?;
                let reads = storage.blob_reads();
                assert_eq!(
                    pin.part::<Block>(id, ((n - 1) / 8, (n - 1) % 8))?,
                    u64::from(n) + 99
                );
                assert_eq!(storage.blob_reads() - reads, 1);
            }
        }
    }
    eprintln!(
        "{n} parts, {} mutations, empty {}, complete {}",
        after - before,
        outcomes[0],
        outcomes[1]
    );
    assert!(outcomes[0] > 0);
    assert_eq!(outcomes[1] == 0, uploading);
    Ok(())
}

mod upload_recovery;
