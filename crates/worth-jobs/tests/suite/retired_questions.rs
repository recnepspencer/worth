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
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, Declares, Effect, Entity, EntityRef, EvidenceRef,
    IndexProbe, Producer, PurposeId, RebacPolicy, Rights, SpatialBox, Timestamp, WorthAction,
    WorthAnswer, WorthEntity, WorthMultikeyIndex,
};
use worth_query_host::{Confined, Draft, Grant, GrantTarget, Home, Run, Session, Standing, MAIN};
use worth_query_open::{ManualClock, RamDisk, RamMedia};

type Host<T> = Result<T, worth_query_host::Error>;

#[derive(WorthEntity)]
#[worth(name = "yard.pallet")]
pub struct Pallet {
    pub weight: u64,
    pub note: u64,
    pub area: SpatialBox<2>,
}

#[derive(WorthMultikeyIndex)]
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
    ) -> Result<u64, worth_query_host::Demanded<<Self as worth_query_decl::WorthProducer>::Refusal>>
    {
        let pallet = *pallet;
        Ok(r.field(pallet, Pallet::WEIGHT)?.present().unwrap_or(0))
    }
}

impl Load {
    fn evaluate(
        r: &Confined<'_, Yard, Self>,
        pallet: &EntityRef<Pallet>,
    ) -> Result<u64, worth_query_host::Demanded<<Self as worth_query_decl::WorthProducer>::Refusal>>
    {
        let pallet = *pallet;
        let load = r.neighbor_ids_in::<Stacked>(pallet, 8)?;
        Ok(u64::try_from(load.len()).unwrap_or(u64::MAX))
    }
}

impl Gate {
    fn evaluate(
        r: &Confined<'_, Yard, Self>,
        _: &EntityRef<Pallet>,
    ) -> Result<u64, worth_query_host::Demanded<<Self as worth_query_decl::WorthProducer>::Refusal>>
    {
        let window = SpatialBox::new([0.; 2], [2.; 2])?;
        let near = r.probe_ids::<Areas>(&IndexProbe::overlapping(window)?)?;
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

#[derive(WorthAction)]
#[worth(
    name = "yard.shift",
    writes(Pallet, Stacked, Weighed, Inspected, Cleared, JobRun),
    effect = external
)]
pub struct Shift {}

worth_program! {
    pub struct Yard;
    name: "yard",
    version: 1,
    entities: [Pallet, Weighed, Inspected, Cleared],
    relations: [Stacked],
    indexes: [Areas],
    records: [JobRun],
    actions: [Shift],
    recipes: [Scale, Weight, Load, Gate],
    effects: [JobDispatch<Weigh>, JobDispatch<Inspect>, JobDispatch<Clear>],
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
        let (pallet, other) = foreman
            .act(Run::fresh(foreman.principal(), Shift {}), |d, _| {
                let mut stand = |x| {
                    d.in_scope(SCOPE).insert(Pallet {
                        weight: 7,
                        note: 0,
                        area: area(x)?,
                    })
                };
                Ok((stand(10.)?, stand(20.)?))
            })?
            .executed()?
            .0;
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

    fn edit(&self, mut f: impl FnMut(&mut Draft<'_, Yard, Shift>) -> Host<()>) -> Test {
        let acted = (self.foreman).act(Run::fresh(self.pallet, Shift {}), |draft, _| f(draft))?;
        acted.executed()?;
        Ok(())
    }

    /// Asks `J`'s question of the pallet and leases its job.
    fn ask<J>(&self) -> Test<(EntityRef<J::Answer>, JobLeaseToken)>
    where
        J: WorthJob,
        J::Answer: WorthAnswer<Subject = Pallet>,
        Shift: worth_query_decl::Writes<J::Answer>,
        Yard: Declares<Entity, J::Answer>
            + Declares<Producer, <J::Answer as WorthAnswer>::Question>
            + Declares<Effect, JobDispatch<J>>,
    {
        let options = JobOptions {
            authority: JobAuthority::Workload(self.robot),
            timeout: LEASE,
            max_attempts: 1,
        };
        let (row, job): (_, JobId) = self
            .foreman
            .try_act::<_, _, Error>(Run::fresh(self.pallet, Shift {}), |d, _| {
                let asked = d.request_answer::<J::Answer>(self.pallet)?;
                Ok((asked.row(), self.jobs.dispatch::<J>(d, &asked, options)?))
            })?
            .executed()?
            .0;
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
    fn retires<J>(
        &self,
        unrelated: impl FnMut(&mut Draft<'_, Yard, Shift>) -> Host<()>,
        there: impl FnMut(&mut Draft<'_, Yard, Shift>) -> Host<()>,
        back: impl FnMut(&mut Draft<'_, Yard, Shift>) -> Host<()>,
    ) -> Test
    where
        J: WorthJob,
        J::Answer: WorthAnswer<Subject = Pallet, Value = u64>,
        Shift: worth_query_decl::Writes<J::Answer>,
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

#[test]
fn a_value_edited_there_and_back_ends_the_job_that_was_told_it() -> Test {
    let w = World::new()?;
    w.retires::<Weigh>(
        |d| d.set(w.pallet, Pallet::NOTE, 1),
        |d| d.set(w.pallet, Pallet::WEIGHT, 8),
        |d| d.set(w.pallet, Pallet::WEIGHT, 7),
    )
}

#[test]
fn a_neighbour_that_came_and_went_ends_the_job_that_counted_them() -> Test {
    let w = World::new()?;
    w.retires::<Inspect>(
        |d| d.relate::<Stacked>(w.pallet, w.other),
        |d| d.relate::<Stacked>(w.other, w.pallet),
        |d| d.unrelate::<Stacked>(w.other, w.pallet).map(drop),
    )
}

#[test]
fn a_pallet_that_crossed_the_gate_ends_the_job_that_looked_there() -> Test {
    let w = World::new()?;
    w.retires::<Clear>(
        |d| d.set(w.other, Pallet::AREA, area(5.)?),
        |d| d.set(w.other, Pallet::AREA, area(1.)?),
        |d| d.set(w.other, Pallet::AREA, area(5.)?),
    )
}
