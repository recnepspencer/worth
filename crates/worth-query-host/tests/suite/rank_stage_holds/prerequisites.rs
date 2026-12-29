//! A producer held behind an earlier emitter's names may be what a later
//! producer reads, even a scalar that emits nothing. A plank's plane, a
//! stage after its measure, reads that measure, so it waits for it however
//! many planks' planes, its own stage, run ahead of it. A plank may be
//! guided by a shaving, which is its footprint.
use super::*;
use crate::suite::fixture::{principal, OWNER};
use worth_query_host::{Acted, Run};

#[derive(WorthSchema)]
#[worth(entity = "planing.bench")]
pub struct Bench {
    pub revision: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "planing.plank", disclosed_with = Bench)]
pub struct Plank {
    pub bench: EntityRef<Bench>,
    pub position: u64,
    pub width: u64,
    #[worth(weak_ref = "previously emitted shaving may be retired")]
    pub guide: Option<EntityRef<Shaving>>,
}

#[derive(WorthSchema)]
#[worth(entity = "planing.shaving", disclosed_with = Bench)]
pub struct Shaving {
    pub bench: EntityRef<Bench>,
    pub length: u64,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "planing.shavings", entity = Shaving, role = Role)]
pub struct Shavings;

/// Ranked and scalar: it emits nothing.
#[derive(WorthProducer)]
#[worth(producer = "planing.measure", evaluation = fresh, output = u64, reads(Plank),
        required, rank = Plank::POSITION, owner = Plank::BENCH)]
pub struct Measure;

#[derive(WorthProducer)]
#[worth(producer = "planing.plane", evaluation = fresh, output = u64,
        reads(Plank, Shaving), required, emits(Shaving), rank = Plank::POSITION,
        owner = Plank::BENCH, after(Measure))]
pub struct Plane;

#[derive(WorthAction)]
#[worth(action = "planing.lay", writes(Bench, Plank))]
pub struct Lay {}

worth_program! {
    pub struct Planing;
    name: "planing.core",
    entities: [Bench, Plank, Shaving],
    actions: [Lay],
    producers: [Measure, Plane],
    naming: [Shavings],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(policy: ExecutionRequestPolicy, guided: bool) -> Home<Planing> {
    let builder =
        Home::<Planing>::builder(RamMedia::new(&RamDisk::new()), config().workers(policy));
    let builder = match guided {
        true => builder.footprint(Plank::GUIDE, |guide: Option<EntityRef<Shaving>>| {
            Footprint::Keys(Vec::new()).referencing(guide.map(|shaving| shaving.id()))
        }),
        false => builder.footprint(Plank::POSITION, |at| Footprint::Keys(vec![at])),
    };
    builder
        .produce::<Measure, Plank>(|r, id| Ok(r.field(id, Plank::WIDTH)? * 10))
        .produce_rows::<Plane, Plank>(|r, id, rows| {
            let measure = r.produced::<Measure, _>(id)?;
            let measure = measure.ok_or_else(|| Unproduced::refused("unmeasured plank"))?;
            let (bench, position) = (r.field(id, Plank::BENCH)?, r.field(id, Plank::POSITION)?);
            let curl = format!("curl{position}");
            let slot = rows.put(
                curl.as_bytes(),
                Shaving {
                    bench,
                    length: measure,
                },
            )?;
            rows.name(slot, NamePlan::birth::<Shavings>(curl.as_bytes()))?;
            Ok(measure)
        })
        .open()
        .unwrap()
        .0
}

/// Lays a bench whose planks have `widths`, in one commit, and answers each
/// plank's plane output.
fn plane(policy: ExecutionRequestPolicy, guided: bool, widths: &[u64]) -> Vec<u64> {
    let home = open(policy, guided);
    let who = principal(&home, "planer", OWNER);
    let s = home.session(who).unwrap();
    let (planks, _) = s
        .act::<Lay, _>(Run::Fresh, who, None, |d| {
            let bench = d.insert(Bench { revision: 0 })?;
            let mut planks = Vec::new();
            for (position, &width) in (0..).zip(widths) {
                let guide = None;
                planks.push(d.insert(Plank {
                    bench,
                    position,
                    width,
                    guide,
                })?);
            }
            Ok(planks)
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let planed = planks
        .iter()
        .map(|&plank| pin.produced::<Plane, _>(plank).unwrap().unwrap());
    planed.collect()
}

#[test]
fn a_later_planks_plane_waits_for_its_own_measure_held_behind_an_earlier_plane_serially() {
    assert_eq!(
        plane(ExecutionRequestPolicy::Serial, false, &[1, 2]),
        [10, 20]
    );
}

#[test]
fn a_later_planks_plane_waits_for_its_own_measure_held_behind_an_earlier_plane_in_waves() {
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    assert_eq!(plane(policy, false, &[1, 2, 3]), [10, 20, 30]);
}

#[test]
fn a_later_planks_plane_waits_for_its_own_measure_held_behind_an_earlier_plane_in_the_dag() {
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    assert_eq!(plane(policy, true, &[1, 2, 3]), [10, 20, 30]);
}
