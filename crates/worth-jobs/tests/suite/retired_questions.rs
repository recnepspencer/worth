//! A worker answers a question only while it stands. Whatever it read, a
//! value, a set of neighbours or a region of space, an edit made and undone
//! since it was asked ends the job, and asking again is another job.
use std::sync::{mpsc, Arc};
use worth_query_host::SnapshotRead;

use super::plugin_world::key;
use super::world::{config, Test, HOME, LEASE, SCOPE};
use worth_jobs::{
    AdmissionMode, Error, JobAuthority, JobDispatch, JobHost, JobId, JobLeaseToken, JobOptions,
    JobRun, JobStatus, WorthJob,
};
use worth_query_decl::lowering::{Declares, Effect, Entity, Producer, WorthAnswer};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, EvidenceRef, PurposeId, RebacPolicy,
    Rights, SpatialBox, Timestamp, WorthEntity, WorthIndex,
};
use worth_query_host::{Confined, Draft, Grant, GrantTarget, Home, Session, Standing, MAIN};
use worth_query_open::{ManualClock, RamDisk, RamMedia};

type Host<T> = Result<T, worth_query_host::Error>;

#[derive(WorthEntity)]
#[worth(name = "yard.pallet")]
pub struct Pallet {
    pub weight: u64,
    pub note: u64,
    pub area: SpatialBox<2>,
}

#[derive(WorthIndex)]
#[worth(name = "yard.areas", on = Pallet, spatial(area))]
pub struct Areas;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "yard.stacked", from = Pallet, to = Pallet)]
pub struct Stacked;

/// What a pallet weighs.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "yard.scale", question = EntityRef<Pallet>, output = u64, reads(Pallet::WEIGHT), memo(Pallet::WEIGHT))]
pub struct Scale;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "yard.weight", uses(Scale), question = EntityRef<Pallet>, output = u64, reads(Pallet::WEIGHT), memo(Pallet::WEIGHT))]
pub struct Weight;

/// How many pallets are stacked on it.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "yard.load", question = EntityRef<Pallet>, output = u64, reads(Pallet::WEIGHT), incoming(Stacked), memo(Pallet::WEIGHT))]
pub struct Load;

/// How many pallets stand at the gate.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "yard.gate", question = EntityRef<Pallet>, output = u64, reads(Pallet::AREA), probes(Areas), memo(Pallet::AREA))]
pub struct Gate;

impl Scale {
    fn evaluate(
        r: &Confined<'_, Yard, Self>,
        pallet: &EntityRef<Pallet>,
    ) -> Result<
        u64,
        worth_query_host::Demanded<<Self as worth_query_decl::lowering::WorthProducer>::Refusal>,
    > {
        let pallet = *pallet;
        Ok(r.field(pallet, Pallet::WEIGHT)?.present().unwrap_or(0))
    }
}

impl Load {
    fn evaluate(
        r: &Confined<'_, Yard, Self>,
        pallet: &EntityRef<Pallet>,
    ) -> Result<
        u64,
        worth_query_host::Demanded<<Self as worth_query_decl::lowering::WorthProducer>::Refusal>,
    > {
        let pallet = *pallet;
        let load = r.neighbor_ids_in::<Stacked>(pallet, 8)?;
        Ok(u64::try_from(load.len()).unwrap_or(u64::MAX))
    }
}

impl Gate {
    fn evaluate(
        r: &Confined<'_, Yard, Self>,
        _: &EntityRef<Pallet>,
    ) -> Result<
        u64,
        worth_query_host::Demanded<<Self as worth_query_decl::lowering::WorthProducer>::Refusal>,
    > {
        let window = SpatialBox::new([0.; 2], [2.; 2])?;
        let near = r.probe_ids::<Areas>(window)?;
        Ok(u64::try_from(near.len()).unwrap_or(u64::MAX))
    }
}

/// One question of a pallet, the answer that carries it and its job.
macro_rules! asked {
    ($($job:ident $answer:ident $question:ident $name:literal $operation:literal)*) => {$(
        #[derive(WorthEntity)]
        #[worth(name = $name, answers = $question)]
        pub struct $answer {
            pub pallet: EntityRef<Pallet>,
            #[worth(evidence)]
            pub asked: EvidenceRef<$question>,
            #[worth(answer = job)]
            pub verdict: Option<u64>,
        }

        pub struct $job;

        impl WorthJob for $job {
            const DESTINATION: u64 = 0x5941_5244;
            const OPERATION: u64 = $operation;
            const PURPOSE: PurposeId = PurposeId::new(31);
            const ADMISSION: AdmissionMode = AdmissionMode::Direct;
            type Answer = $answer;
        }
    )*};
}

asked! {
    Weigh Weighed Weight "yard.weighed" 1
    Inspect Inspected Load "yard.inspected" 2
    Clear Cleared Gate "yard.cleared" 3
}

#[derive(Clone, Copy, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "yard.shift_op")]
#[repr(u8)]
pub enum YardOp {
    SetNote {
        pallet: EntityRef<Pallet>,
        note: u64,
    } = 0,
    SetWeight {
        pallet: EntityRef<Pallet>,
        weight: u64,
    } = 1,
    RelateStacked {
        from: EntityRef<Pallet>,
        to: EntityRef<Pallet>,
    } = 2,
    UnrelateStacked {
        from: EntityRef<Pallet>,
        to: EntityRef<Pallet>,
    } = 3,
    SetArea {
        pallet: EntityRef<Pallet>,
        area: SpatialBox<2>,
    } = 4,
}

#[worth_query_host::action(name = "yard.seed_pallets", writes(Pallet))]
pub fn seed_pallets(
    d: &mut Draft<'_, Yard, SeedPallets>,
) -> Result<(EntityRef<Pallet>, EntityRef<Pallet>), worth_query_host::Error> {
    let mut stand = |x| {
        d.in_scope(SCOPE).insert(Pallet {
            weight: 7,
            note: 0,
            area: area(x)?,
        })
    };
    Ok((stand(10.)?, stand(20.)?))
}

#[worth_query_host::action(
    name = "yard.shift",
    subject = subject,
    writes(Pallet, Stacked)
)]
pub fn shift(
    d: &mut Draft<'_, Yard, Shift>,
    subject: EntityRef<Pallet>,
    op: YardOp,
) -> Result<(), worth_query_host::Error> {
    let _ = subject;
    match op {
        YardOp::SetNote { pallet, note } => d.set(pallet, Pallet::NOTE, note),
        YardOp::SetWeight { pallet, weight } => d.set(pallet, Pallet::WEIGHT, weight),
        YardOp::RelateStacked { from, to } => d.relate::<Stacked>(from, to),
        YardOp::UnrelateStacked { from, to } => d.unrelate::<Stacked>(from, to).map(drop),
        YardOp::SetArea { pallet, area } => d.set(pallet, Pallet::AREA, area),
    }
}

#[worth_query_host::action(
    name = "yard.ask_weigh",
    subject = pallet,
    writes(Weighed),
    effect = external,
    with = worth_jobs::JobDispatcher<Yard>
)]
pub fn ask_weigh(
    d: &mut Draft<'_, Yard, AskWeigh>,
    jobs: &worth_jobs::JobDispatcher<Yard>,
    pallet: EntityRef<Pallet>,
    robot: [u8; 16],
) -> Result<(EntityRef<Weighed>, JobId), Error> {
    let asked = d.request_answer::<Weighed>(pallet)?;
    let options = JobOptions {
        authority: JobAuthority::Workload(worth_query_decl::EntityId::from_le_bytes(robot)),
        timeout: LEASE,
        max_attempts: 1,
    };
    Ok((asked.row(), jobs.dispatch::<Weigh>(d, &asked, options)?))
}

#[worth_query_host::action(
    name = "yard.ask_inspect",
    subject = pallet,
    writes(Inspected),
    effect = external,
    with = worth_jobs::JobDispatcher<Yard>
)]
pub fn ask_inspect(
    d: &mut Draft<'_, Yard, AskInspect>,
    jobs: &worth_jobs::JobDispatcher<Yard>,
    pallet: EntityRef<Pallet>,
    robot: [u8; 16],
) -> Result<(EntityRef<Inspected>, JobId), Error> {
    let asked = d.request_answer::<Inspected>(pallet)?;
    let options = JobOptions {
        authority: JobAuthority::Workload(worth_query_decl::EntityId::from_le_bytes(robot)),
        timeout: LEASE,
        max_attempts: 1,
    };
    Ok((asked.row(), jobs.dispatch::<Inspect>(d, &asked, options)?))
}

#[worth_query_host::action(
    name = "yard.ask_clear",
    subject = pallet,
    writes(Cleared),
    effect = external,
    with = worth_jobs::JobDispatcher<Yard>
)]
pub fn ask_clear(
    d: &mut Draft<'_, Yard, AskClear>,
    jobs: &worth_jobs::JobDispatcher<Yard>,
    pallet: EntityRef<Pallet>,
    robot: [u8; 16],
) -> Result<(EntityRef<Cleared>, JobId), Error> {
    let asked = d.request_answer::<Cleared>(pallet)?;
    let options = JobOptions {
        authority: JobAuthority::Workload(worth_query_decl::EntityId::from_le_bytes(robot)),
        timeout: LEASE,
        max_attempts: 1,
    };
    Ok((asked.row(), jobs.dispatch::<Clear>(d, &asked, options)?))
}

worth_program! {
    pub struct Yard;
    name: "yard",
    version: 1,
    resources: [worth_jobs::JobDispatcher<Yard>],

    declare: [
        Areas, Pallet, Weighed, Inspected, Cleared,
        SeedPallets, Shift, AskWeigh, AskInspect, AskClear,
        JobRun, JobDispatch<Weigh>, JobDispatch<Inspect>, JobDispatch<Clear>,
        Scale, Weight, Load, Gate, Stacked,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn area(x: f64) -> Host<SpatialBox<2>> {
    Ok(SpatialBox::new([x; 2], [x + 1.; 2])?)
}

struct World {
    home: Home<Yard>,
    jobs: JobHost<Yard>,
    foreman: Session<Yard>,
    robot: worth_query_decl::EntityId,
    pallet: EntityRef<Pallet>,
    other: EntityRef<Pallet>,
}

impl World {
    fn new() -> Test<Self> {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        let media = RamMedia::new(&RamDisk::new());
        let (home, _) = worth_query_open::HomeBuilder::<Yard>::new(media, config(HOME, &clock))
            .provide_from(worth_jobs::JobDispatcher::open)
            .bind_recipe::<Scale>(Scale::evaluate)
            .bind_recipe::<Weight>(|r, subject| match r.ask::<Scale>(subject)? {
                worth_query_decl::Answer::Answered(value) => Ok(value),
                worth_query_decl::Answer::Declined(never) => match never {},
            })
            .bind_recipe::<Load>(Load::evaluate)
            .bind_recipe::<Gate>(Gate::evaluate)
            .bind_answer_check::<Weighed>(|_, _, _, _| Ok(()))
            .bind_answer_check::<Inspected>(|_, _, _, _| Ok(()))
            .bind_answer_check::<Cleared>(|_, _, _, _| Ok(()))
            .open()?;
        let rows = [Ability::Read, Ability::Write];
        let branch = [
            Ability::Enter,
            Ability::Commit,
            Ability::Read,
            Ability::Write,
        ];
        let mut people = Vec::new();
        for name in ["foreman", "robot"] {
            let who = home.govern(|tx| tx.set_principal(name.as_bytes(), true))?.0;
            for (label, rights, target) in [
                ("rows", &rows[..], GrantTarget::Scope(SCOPE)),
                ("main", &branch[..], GrantTarget::Branch(MAIN)),
            ] {
                let id = worth_query_host::grant_named(format!("{name}@{label}").as_bytes());
                home.govern(|tx| tx.grant(&Grant::allow(id, who, Rights::of(rights), target)))?;
            }
            people.push(who);
        }
        let [foreman, robot] = people[..] else {
            return Err("two principals".into());
        };
        let foreman = home.session(foreman)?;
        let (pallet, other) = foreman.act(SeedPallets {})?;
        let jobs = JobHost::open(home.clone(), key("yard")?)?;
        Ok(Self {
            home,
            jobs,
            foreman,
            robot,
            pallet,
            other,
        })
    }

    fn edit(&self, op: YardOp) -> Test {
        self.foreman.act(Shift {
            subject: self.pallet,
            op,
        })?;
        Ok(())
    }

    /// Asks `J`'s question of the pallet and leases its job.
    fn ask<J: AskYard>(&self) -> Test<(EntityRef<J::Answer>, JobLeaseToken)>
    where
        J::Answer: WorthAnswer<Subject = Pallet>,
        Yard: Declares<Entity, J::Answer>
            + Declares<Producer, <J::Answer as WorthAnswer>::Question>
            + Declares<Effect, JobDispatch<J>>,
    {
        let (row, job) = J::ask_yard(&self.foreman, self.pallet, self.robot)?;
        let (sent, leased) = mpsc::channel();
        let worker = worth_query_ops::HomeWorkerBuilder::new(&self.home);
        let worker = self.jobs.serve::<J>(worker, move |job| {
            sent.send(job.lease).map_err(|_| Error::InvalidConfig)
        })?;
        worker.build()?.drain_due()?;
        let token = self.jobs.verify(&leased.try_recv()?)?;
        assert_eq!(token.job(), job);
        assert_eq!(self.jobs.issued::<J>(&self.foreman, row)?, job);
        Ok((row, token))
    }

    /// `unrelated` leaves `J`'s question standing; `there` then `back` ends
    /// it, though they leave everything as it was.
    fn retires<J: AskYard>(&self, unrelated: YardOp, there: YardOp, back: YardOp) -> Test
    where
        J::Answer: WorthAnswer<Subject = Pallet, Value = u64>,
        Yard: Declares<Entity, J::Answer>
            + Declares<Producer, <J::Answer as WorthAnswer>::Question>
            + Declares<Effect, JobDispatch<J>>,
    {
        let (kept, token) = self.ask::<J>()?;
        self.edit(unrelated)?;
        self.jobs.complete::<J>(token, &5)?;
        let standing = |row| -> Test<_> {
            Ok(match self.foreman.pin()?.standing(row)? {
                Some(Standing::Current { value, .. }) => Some(value),
                Some(Standing::Retired { historical, .. }) => {
                    assert_eq!(historical, None);
                    None
                }
                Some(Standing::Open | Standing::Expired { .. }) | None => {
                    return Err("neither answered nor retired".into())
                }
            })
        };
        assert_eq!(standing(kept)?, Some(5));

        let (stale, token) = self.ask::<J>()?;
        let ended = token.job();
        self.edit(there)?;
        self.edit(back)?;
        let refused = self.jobs.complete::<J>(token, &6);
        assert!(matches!(refused, Err(Error::JobEnded)), "{refused:?}");
        assert!(matches!(
            self.jobs.status(&self.foreman, ended)?,
            JobStatus::RefusedAuthority { .. }
        ));
        assert_eq!(standing(stale)?, None);

        let (again, token) = self.ask::<J>()?;
        assert_ne!((again, token.job()), (stale, ended));
        self.jobs.complete::<J>(token, &6)?;
        assert_eq!((standing(again)?, standing(stale)?), (Some(6), None));
        Ok(())
    }
}

trait AskYard: WorthJob {
    fn ask_yard(
        foreman: &Session<Yard>,
        pallet: EntityRef<Pallet>,
        robot: worth_query_decl::EntityId,
    ) -> Result<(EntityRef<Self::Answer>, JobId), Error>;
}

impl AskYard for Weigh {
    fn ask_yard(
        foreman: &Session<Yard>,
        pallet: EntityRef<Pallet>,
        robot: worth_query_decl::EntityId,
    ) -> Result<(EntityRef<Weighed>, JobId), Error> {
        foreman.execute_checked(
            &foreman
                .plan(AskWeigh {
                    pallet,
                    robot: robot.to_le_bytes(),
                })
                .map_err(worth_query_host::Error::from)?,
            None,
            |_| Ok::<(), worth_jobs::Error>(()),
        )
    }
}

impl AskYard for Inspect {
    fn ask_yard(
        foreman: &Session<Yard>,
        pallet: EntityRef<Pallet>,
        robot: worth_query_decl::EntityId,
    ) -> Result<(EntityRef<Inspected>, JobId), Error> {
        foreman.execute_checked(
            &foreman
                .plan(AskInspect {
                    pallet,
                    robot: robot.to_le_bytes(),
                })
                .map_err(worth_query_host::Error::from)?,
            None,
            |_| Ok::<(), worth_jobs::Error>(()),
        )
    }
}

impl AskYard for Clear {
    fn ask_yard(
        foreman: &Session<Yard>,
        pallet: EntityRef<Pallet>,
        robot: worth_query_decl::EntityId,
    ) -> Result<(EntityRef<Cleared>, JobId), Error> {
        foreman.execute_checked(
            &foreman
                .plan(AskClear {
                    pallet,
                    robot: robot.to_le_bytes(),
                })
                .map_err(worth_query_host::Error::from)?,
            None,
            |_| Ok::<(), worth_jobs::Error>(()),
        )
    }
}

#[test]
fn a_value_edited_there_and_back_ends_the_job_that_was_told_it() -> Test {
    let w = World::new()?;
    w.retires::<Weigh>(
        YardOp::SetNote {
            pallet: w.pallet,
            note: 1,
        },
        YardOp::SetWeight {
            pallet: w.pallet,
            weight: 8,
        },
        YardOp::SetWeight {
            pallet: w.pallet,
            weight: 7,
        },
    )
}

#[test]
fn a_neighbour_that_came_and_went_ends_the_job_that_counted_them() -> Test {
    let w = World::new()?;
    w.retires::<Inspect>(
        YardOp::RelateStacked {
            from: w.pallet,
            to: w.other,
        },
        YardOp::RelateStacked {
            from: w.other,
            to: w.pallet,
        },
        YardOp::UnrelateStacked {
            from: w.other,
            to: w.pallet,
        },
    )
}

#[test]
fn a_pallet_that_crossed_the_gate_ends_the_job_that_looked_there() -> Test {
    let w = World::new()?;
    w.retires::<Clear>(
        YardOp::SetArea {
            pallet: w.other,
            area: area(5.)?,
        },
        YardOp::SetArea {
            pallet: w.other,
            area: area(1.)?,
        },
        YardOp::SetArea {
            pallet: w.other,
            area: area(5.)?,
        },
    )
}
