//! An edit settles over the outputs it reads, not over how they came about:
//! the history behind an output that nothing changed is checked to be
//! readable, and never joins the graph.
use std::sync::Arc;

use cad_graph_court::allocations_during;
use worth_query_decl::lowering::*;
use worth_query_decl::*;
use worth_query_host::{
    Acted, DerivedReport, Draft, Error, Grant, GrantTarget, HomeId, Run, Session, MAIN,
};
use worth_query_open::{
    CursorKey, ExecutionRequestPolicy, HomeConfig, ManualClock, RamDisk, RamMedia,
};
use worth_query_ops::OpsCommittedExt;

#[derive(WorthEntity)]
#[worth(name = "history.plan")]
pub struct Plan {
    pub number: u64,
}
#[derive(WorthEntity)]
#[worth(name = "history.step", disclosed_with = Plan)]
pub struct Step {
    pub plan: EntityRef<Plan>,
    pub position: u64,
    #[worth(weak_ref = "a removed step leaves the later ones standing")]
    pub after: Option<EntityRef<Step>>,
    pub size: u64,
}
#[derive(WorthProducer)]
#[worth(name = "history.total", subject = Step, output = u64, rank = Step::POSITION, owner = Step::PLAN, uses_earlier(Total), reads(Step::{AFTER, SIZE}))]
pub struct Total;
#[worth_query_host::action(name = "history.seed", writes(Plan, Step))]
pub fn seed_steps(
    d: &mut Draft<'_, Steps, SeedSteps>,
    steps: u64,
) -> Result<EntityRef<Step>, Error> {
    let plan = d.insert(Plan { number: 1 })?;
    let mut after = None;
    for position in 0..steps {
        after = Some(d.insert(Step {
            plan,
            position,
            after,
            size: 1,
        })?);
    }
    after.ok_or_else(|| Error::unsupported("seed", "empty steps"))
}

#[worth_query_host::action(name = "history.resize_step", writes(Step::SIZE))]
pub fn resize_step(
    d: &mut Draft<'_, Steps, ResizeStep>,
    step: EntityRef<Step>,
    size: u64,
) -> Result<(), Error> {
    d.set(step, Step::SIZE, size)
}

worth_program! {
    pub struct Steps;
    name: "history.program",

    declare: [Plan, Step, Total, SeedSteps, ResizeStep],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn edit_last_of(steps: u64) -> (DerivedReport, u64) {
    let config = HomeConfig::new(
        HomeId::from_bytes([0xA8; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(10_000))),
        CursorKey::new([0xD2; 32]),
    )
    .workers(ExecutionRequestPolicy::Automatic(1.try_into().unwrap()));
    let home = worth_query_open::HomeBuilder::<Steps>::new(RamMedia::new(&RamDisk::new()), config)
        .bind_footprint(Step::PLAN, 1, |plan: EntityRef<Plan>| {
            Footprint::Keys(vec![plan.id().slot()])
        })
        .bind_producer::<Total>(|r, id| {
            let before = match r.read_field(id, Step::AFTER)? {
                Some(before) => r.earlier().output::<Total>(before)?.unwrap_or(0),
                None => 0,
            };
            Ok(before + r.read_field(id, Step::SIZE)?)
        })
        .open()
        .unwrap()
        .0;
    let who = home
        .govern(|tx| tx.set_principal(b"author", true))
        .unwrap()
        .0;
    use Ability::{Commit, Enter, Read, Write};
    for (rights, target) in [
        (&[Read, Write, Enter, Commit][..], GrantTarget::Branch(MAIN)),
        (&[Read, Write][..], GrantTarget::Scope(ScopeKey::DEFAULT)),
    ] {
        let name = worth_query_host::grant_named(format!("{target:?}").as_bytes());
        home.govern(|tx| tx.grant(&Grant::allow(name, who, Rights::of(rights), target)))
            .unwrap();
    }
    let s: Session<Steps> = home.session(who).unwrap();
    let last = s
        .act(Run::fresh(SeedSteps { steps }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let (report, n) = allocations_during(|| {
        s.act(Run::fresh(ResizeStep {
            step: last,
            size: 5,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .1
        .derived()
    });
    (report, n.count)
}

#[test]
fn an_edit_settles_over_the_outputs_it_reads_and_none_of_the_history_behind_them() {
    let (short, near) = edit_last_of(10);
    let (long, far) = edit_last_of(400);
    for report in [short, long] {
        assert_eq!((report.evaluated, report.loaded_targets), (1, 2));
    }
    // The trees the edit walks are a level or two deeper.
    assert!(far <= near + near / 4, "{near} then {far} allocations");
}
