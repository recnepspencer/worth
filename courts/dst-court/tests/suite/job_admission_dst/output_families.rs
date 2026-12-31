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
use worth_query_decl::lowering::{FamilyAnswer, PartLayout};
use worth_query_decl::{
    BlobField, EntityRef, EvidenceRef, ProducerRefusal, PurposeId, Timestamp, WorthEntity,
    WorthQuery, WorthRecipe,
};
use worth_query_host::{Confined, HomeId, PinnedSnapshot, Run, SnapshotRead, Standing};
use worth_query_open::{
    AnswerRejection, CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia, RecoveryLimits,
};
use worth_query_ops::{ArchivePlan, BackupArchive, BackupRequest, ReclaimLimits};
use worth_store::{FaultEffect, FaultPlan, StoragePolicy};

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

#[derive(WorthRecipe)]
#[worth(name = "desk.grid", question = EntityRef<Model>,  reads(Model::COUNT), memo(Model::COUNT),
        output = u32, refusal = Miscounted)]
pub struct Grid;

impl Grid {
    pub(crate) fn evaluate(
        reads: &Confined<'_, Desk, Self>,
        model: &EntityRef<Model>,
    ) -> Result<
        u32,
        worth_query_host::Demanded<<Self as worth_query_decl::lowering::WorthProducer>::Refusal>,
    > {
        let model = *model;
        let count = reads.field(model, Model::COUNT)?.present();
        count
            .ok_or_else(|| worth_query_host::Error::not_found_entity(model.id()))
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
        let cfg = HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]))
            .birth_key(crate::suite::birth_key())
            .storage(StoragePolicy {
                blob_segment_bytes: 128 << 10,
                ..Default::default()
            });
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
            .act(Run::fresh(actor, Edit {}), |d, _| {
                d.in_scope(SCOPE).insert(Model { count: n })
            })?
            .executed()?
            .0;
        session
            .try_act::<_, _, Error>(Run::fresh(model, Request {}), |d, _| {
                let asked = d.request_answer::<Mesh>(model)?;
                self.jobs.dispatch::<Solve>(d, &asked, options)
            })?
            .executed()?;
        let (send, recv) = mpsc::channel();
        let mut worker = self
            .jobs
            .serve::<Solve>(
                worth_query_ops::HomeWorkerBuilder::new(home),
                move |issued| send.send(issued.lease).map_err(|_| Error::InvalidConfig),
            )?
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
        let c = worth_query_ops::OpsHome::new(self.jobs.home()).media_counters();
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
    for row in pin
        .query_with(Meshes, worth_query_host::QueryOptions::All)?
        .into_rows()
    {
        let row = row.id()?;
        if let Some(Standing::Current { value, .. }) = pin.standing(row)? {
            landed.push((row, value));
        }
    }
    assert!(landed.len() < 2, "one mesh was asked for");
    Ok(landed.pop())
}

fn verify(pin: &PinnedSnapshot<Desk>, n: u32) -> Test {
    let landed = mesh(pin)?;
    assert_eq!(landed.is_some(), n != 0);
    let blocks = pin
        .query_with(Blocks, worth_query_host::QueryOptions::All)?
        .into_rows();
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

mod recovery;
