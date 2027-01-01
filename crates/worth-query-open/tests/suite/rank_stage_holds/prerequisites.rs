//! A producer held behind an earlier emitter's names may be what a later
//! producer reads, even a scalar that emits nothing. A plank's plane, a
//! stage after its measure, reads that measure, so it waits for it however
//! many planks' planes, its own stage, run ahead of it. A plank may be
//! guided by a shaving, which is its footprint.
use super::*;
use crate::suite::fixture::{principal, OWNER};
use worth_query_host::SnapshotRead;

#[derive(WorthEntity)]
#[worth(name = "planing.bench")]
pub struct Bench {
    pub revision: u64,
}

#[derive(WorthEntity)]
#[worth(name = "planing.plank", disclosed_with = Bench)]
pub struct Plank {
    pub bench: EntityRef<Bench>,
    pub position: u64,
    pub width: u64,
    #[worth(weak_ref = "previously emitted shaving may be retired")]
    pub guide: Option<EntityRef<Shaving>>,
}

#[derive(WorthEntity)]
#[worth(name = "planing.shaving", disclosed_with = Bench, via=bench, local_key=PlanKey)]
pub struct Shaving {
    pub bench: EntityRef<Bench>,
    pub length: u64,
}

#[derive(WorthNamingScheme)]
#[worth(name = "planing.shavings", entity = Shaving, role = Role)]
pub struct Shavings;

/// Ranked and scalar: it emits nothing.
#[derive(WorthProducer)]
#[worth(name = "planing.measure", subject = Plank, output = u64, rank = Plank::POSITION, owner = Plank::BENCH, reads(Plank::WIDTH))]
pub struct Measure;

#[derive(WorthProducer)]
#[worth(name = "planing.plane", subject = Plank, output = u64, emits(Shaving), rank = Plank::POSITION, owner = Plank::BENCH, uses(Measure), reads(Plank::POSITION, Shaving::BENCH))]
pub struct Plane;

#[worth_query_host::action(name = "planing.lay", writes(Bench, Plank))]
pub fn lay(
    d: &mut worth_query_host::Draft<'_, Planing, Lay>,
    widths: worth_query_decl::BoundedVec<u64, 4096>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Plank>, 65536>, worth_query_host::Error> {
    let bench = d.insert(Bench { revision: 0 })?;
    let mut planks = Vec::new();
    for (position, width) in (0u64..).zip(widths.as_slice().iter().copied()) {
        planks.push(d.insert(Plank {
            bench,
            position,
            width,
            guide: None,
        })?);
    }
    Ok(worth_query_decl::BoundedVec::new(planks)?)
}

worth_program! {
    pub struct Planing;
    name: "planing.core",


    declare: [Bench, Plank, Shaving, Measure, Plane, Lay, Shavings],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(policy: ExecutionRequestPolicy, guided: bool) -> Home<Planing> {
    let builder = worth_query_open::HomeBuilder::<Planing>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(policy),
    );
    let builder = match guided {
        true => builder.bind_footprint(Plank::GUIDE, 1, |guide: Option<EntityRef<Shaving>>| {
            Footprint::Keys(Vec::new()).referencing(guide.map(|shaving| shaving.id()))
        }),
        false => builder.bind_footprint(Plank::POSITION, 1, |at| Footprint::Keys(vec![at])),
    };
    builder
        .bind_producer::<Measure>(|r, id| Ok(r.read_field(id, Plank::WIDTH)? * 10))
        .bind_row_producer::<Plane>(|r, id, rows| {
            let measure = r.output::<Measure>(id)?.expect("a measured plank");
            let position = r.read_field(id, Plank::POSITION)?;
            let curl = PlanKey::number(position);
            let slot = rows.put(curl, NewShaving { length: measure })?;
            rows.name(slot, NamePlan::birth::<Shavings>(&curl))?;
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
    let planks = s
        .act(Lay {
            widths: worth_query_decl::BoundedVec::new(widths.to_vec()).unwrap(),
        })
        .unwrap();
    let pin = s.pin().unwrap();
    let planed = planks
        .iter()
        .map(|&plank| pin.output::<Plane>(plank).unwrap().unwrap());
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
