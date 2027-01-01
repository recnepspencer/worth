//! A plate drilled in batches and edited hole by hole. Every hole is a
//! ranked feature that publishes a cavity, which trims itself into strips,
//! and each strip reads the outputs of the strips around it, so one commit
//! settles many emission stages and later ones reach what earlier ones
//! only read. The part tallies all of it.
use std::sync::Arc;

use worth_query_decl::lowering::*;
use worth_query_decl::*;
use worth_query_host::{
    DerivedReport, Draft, Error, Grant, GrantTarget, Home, HomeId, Session, SnapshotRead, MAIN,
};
use worth_query_open::{
    CursorKey, ExecutionRequestPolicy, HomeConfig, ManualClock, RamDisk, RamMedia,
};

#[derive(WorthEntity)]
#[worth(name = "plate.part")]
pub struct Part {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name = "plate.feature", disclosed_with = Part)]
pub struct Feature {
    pub part: EntityRef<Part>,
    pub position: u64,
    pub area: SpatialBox<2>,
}

#[derive(WorthEntity)]
#[worth(name = "plate.cavity", disclosed_with = Part, via=part, local_key=Ordinal)]
pub struct Cavity {
    pub part: EntityRef<Part>,
    pub area: SpatialBox<2>,
    pub label: u64,
}

#[derive(WorthEntity)]
#[worth(name = "plate.strip", disclosed_with = Part, via=part, local_key=Ordinal)]
pub struct Strip {
    pub part: EntityRef<Part>,
    pub area: SpatialBox<2>,
    pub label: u64,
}

#[derive(WorthIndex)]
#[worth(name = "plate.cavities", on = Cavity, spatial(area))]
pub struct Cavities;
#[derive(WorthIndex)]
#[worth(name = "plate.strips", on = Strip, spatial(area))]
pub struct Strips;

#[derive(WorthProducer)]
#[worth(name = "plate.place", subject = Feature, output = SpatialBox<2>, rank = Feature::POSITION, owner = Feature::PART, reads(Feature::{AREA, PART}), reads_earlier(Cavity::LABEL), probes_earlier(Cavities))]
pub struct Place;
#[derive(WorthProducer)]
#[worth(name = "plate.machine", subject = Feature, output = u64, emits(Cavity), rank = Feature::POSITION, owner = Feature::PART, footprint = Place, reads(Feature::PART, Cavity::LABEL), probes_earlier(Cavities), uses(Place))]
pub struct Machine;
#[derive(WorthProducer)]
#[worth(name = "plate.trim", subject = Cavity, output = u64, emits(Strip), reads(Cavity::{AREA, LABEL}))]
pub struct Trim;
#[derive(WorthProducer)]
#[worth(name = "plate.grade", subject = Strip, output = u64, reads(Strip::LABEL))]
pub struct Grade;
#[derive(WorthProducer)]
#[worth(name = "plate.finish", subject = Strip, output = u64, reads(Strip::{AREA, LABEL, PART}), probes(Strips), uses(Grade))]
pub struct Finish;

#[derive(WorthProducer)]
#[worth(name = "plate.tally", subject = Part, output = u64, reads(Cavity::{AREA, LABEL}), probes(Cavities), uses(Trim))]
pub struct Tally;
#[derive(WorthProducer)]
#[worth(name = "plate.ledger", subject = Part, output = u64, reads(Strip::{AREA, LABEL, PART}), probes(Strips), uses(Finish))]
pub struct Ledger;

#[derive(Clone, Copy, WorthBinaryValue)]
#[worth(name = "plate.hole_spec")]
pub struct HoleSpec {
    pub at: u64,
    pub area: SpatialBox<2>,
}

#[worth_query_host::action(name = "plate.stock", writes(Part, Feature))]
pub fn stock_plate(d: &mut Draft<'_, Plate, StockPlate>) -> Result<EntityRef<Part>, Error> {
    let part = d.insert(Part { number: 1 })?;
    let area = SpatialBox::new([-10., -10.], [810., 410.]).expect("plate box");
    d.insert(Feature {
        part,
        position: 0,
        area,
    })?;
    Ok(part)
}

#[worth_query_host::action(name = "plate.drill", writes(Feature))]
pub fn drill_holes(
    d: &mut Draft<'_, Plate, DrillHoles>,
    part: EntityRef<Part>,
    holes: BoundedVec<HoleSpec, 64>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Feature>, 65536>, Error> {
    let rows = (|| -> Result<Vec<EntityRef<Feature>>, Error> {
        holes
            .as_slice()
            .iter()
            .map(|h| {
                d.insert(Feature {
                    part,
                    position: h.at + 1,
                    area: h.area,
                })
            })
            .collect()
    })()?;
    Ok(worth_query_decl::BoundedVec::new(rows)?)
}

#[worth_query_host::action(name = "plate.relocate", writes(Feature::AREA))]
pub fn relocate_hole(
    d: &mut Draft<'_, Plate, RelocateHole>,
    hole: EntityRef<Feature>,
    to: SpatialBox<2>,
) -> Result<(), Error> {
    d.set(hole, Feature::AREA, to)
}

#[worth_query_host::action(name = "plate.swap_positions", writes(Feature::POSITION))]
pub fn swap_positions(
    d: &mut Draft<'_, Plate, SwapPositions>,
    a: EntityRef<Feature>,
    b: EntityRef<Feature>,
) -> Result<(), Error> {
    d.set(a, Feature::POSITION, 2)?;
    d.set(b, Feature::POSITION, 1)
}

worth_program! {
    pub struct Plate;
    name: "plate.program",

    declare: [
        Cavities, Strips, Part, Feature, Cavity, Strip,
        Place, Machine, Trim, Grade, Finish, Tally, Ledger,
        StockPlate, DrillHoles, RelocateHole, SwapPositions,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const COLUMNS: u64 = 10;
const STRIPS: u64 = 4;
/// Past the gap between holes, so a strip reads those of its neighbours.
const REACH: f64 = 7.;

fn plate() -> SpatialBox<2> {
    SpatialBox::new([-10., -10.], [90., 90.]).unwrap()
}

fn square(x: f64, y: f64, side: f64) -> SpatialBox<2> {
    SpatialBox::new([x, y], [x + side, y + side]).unwrap()
}

fn hole(at: u64) -> SpatialBox<2> {
    square((at % COLUMNS) as f64 * 8., (at / COLUMNS) as f64 * 8., 2.)
}

fn open(workers: usize) -> Home<Plate> {
    let config = HomeConfig::new(
        HomeId::from_bytes([0xA7; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(10_000))),
        CursorKey::new([0xD1; 32]),
    )
    .workers(ExecutionRequestPolicy::Automatic(
        workers.try_into().unwrap(),
    ));
    worth_query_open::HomeBuilder::<Plate>::new(RamMedia::new(&RamDisk::new()), config)
        .bind_footprint(Feature::POSITION, 1, |rank| match rank {
            0 => Footprint::All,
            _ => Footprint::Keys(Vec::new()),
        })
        .bind_stage_footprint::<Machine>(1, |b| {
            Footprint::SpatialBox3D {
                scope: None,
                min: [b.min()[0], b.min()[1], 0.],
                max: [b.max()[0], b.max()[1], 1.],
            }
            .into()
        })
        .bind_producer::<Place>(|r, id| {
            let own = r.read_field(id, Feature::AREA)?;
            if r.rank()? != Some(0) {
                let part = r.read_field(id, Feature::PART)?;
                let probe = own;
                for hit in r.earlier().probe::<Cavities>(part, probe)? {
                    r.earlier().read_field(hit, Cavity::LABEL)?;
                }
            }
            Ok(own)
        })
        .bind_row_producer::<Machine>(|r, id, rows| {
            let part = r.read_field(id, Feature::PART)?;
            let area = r.output::<Place>(id)?.unwrap();
            let mut label = r.rank()?.unwrap();
            for hit in r.earlier().probe::<Cavities>(part, area)? {
                label += r.read_field(hit, Cavity::LABEL)?;
            }
            rows.put(Ordinal(0), NewCavity { area, label })?;
            Ok(label)
        })
        .bind_row_producer::<Trim>(|r, id, rows| {
            let area = r.read_field(id, Cavity::AREA)?;
            let label = r.read_field(id, Cavity::LABEL)?;
            if label != 0 {
                for at in 0..STRIPS {
                    let y = area.min()[1] + at as f64 * 0.5;
                    let area =
                        SpatialBox::new([area.min()[0], y], [area.max()[0], y + 0.5]).unwrap();
                    rows.put(
                        Ordinal(i64::try_from(at).unwrap()),
                        NewStrip { area, label },
                    )?;
                }
            }
            Ok(label)
        })
        .bind_producer::<Grade>(|r, id| Ok(r.read_field(id, Strip::LABEL)? + 1))
        .bind_producer::<Finish>(|r, id| {
            let part = r.read_field(id, Strip::PART)?;
            let area = r.read_field(id, Strip::AREA)?;
            let [x, y] = area.min();
            let [u, v] = area.max();
            let near = SpatialBox::new([x - REACH, y - REACH], [u + REACH, v + REACH]).unwrap();
            let hits = r.probe::<Strips>(part, near)?;
            let mut sum = hits.len() as u64 + r.read_field(id, Strip::LABEL)?;
            for hit in hits {
                sum += r.output::<Grade>(hit)?.unwrap_or(0);
            }
            Ok(sum)
        })
        .bind_producer::<Tally>(|r, id| {
            let mut sum = 0;
            for hit in r.probe::<Cavities>(id, plate())? {
                sum += r.output::<Trim>(hit)?.unwrap_or(0);
            }
            Ok(sum)
        })
        .bind_producer::<Ledger>(|r, id| {
            let mut sum = 0;
            for hit in r.probe::<Strips>(id, plate())? {
                sum += r.output::<Finish>(hit)?.unwrap_or(0);
            }
            Ok(sum)
        })
        .open()
        .unwrap()
        .0
}

fn designer(home: &Home<Plate>) -> Session<Plate> {
    let who = home
        .govern(|tx| tx.set_principal(b"designer", true))
        .unwrap()
        .0;
    let on = |rights: &[Ability], name: &[u8], target| {
        let grant = Grant::allow(
            worth_query_host::grant_named(name),
            who,
            Rights::of(rights),
            target,
        );
        home.govern(|tx| tx.grant(&grant)).unwrap();
    };
    use Ability::{Commit, Enter, Read, Write};
    on(
        &[Read, Write, Enter, Commit],
        b"main",
        GrantTarget::Branch(MAIN),
    );
    on(
        &[Read, Write],
        b"scope",
        GrantTarget::Scope(ScopeKey::DEFAULT),
    );
    home.session(who).unwrap()
}

type Hole = EntityRef<Feature>;

fn drill(s: &Session<Plate>, part: EntityRef<Part>, holes: &[(u64, SpatialBox<2>)]) -> Vec<Hole> {
    let specs: Vec<_> = holes
        .iter()
        .map(|&(at, area)| HoleSpec { at, area })
        .collect();
    s.act(DrillHoles {
        part,
        holes: BoundedVec::new(specs).unwrap(),
    })
    .unwrap()
    .into_iter()
    .collect()
}

fn stock(s: &Session<Plate>) -> EntityRef<Part> {
    s.act(StockPlate {}).unwrap()
}

fn relocate(s: &Session<Plate>, hole: Hole, to: SpatialBox<2>) -> DerivedReport {
    s.observe_publication(|session| session.act(RelocateHole { hole, to }))
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap()
        .1
        .derived()
}

/// What the part and each hole settled on.
fn outcome(s: &Session<Plate>, part: EntityRef<Part>, holes: &[Hole]) -> (Vec<u64>, Vec<u64>) {
    let pin = s.pin().unwrap();
    let totals = [
        pin.output::<Tally>(part).unwrap(),
        pin.output::<Ledger>(part).unwrap(),
    ];
    let cut = |hole: &Hole| pin.output::<Machine>(*hole).unwrap().unwrap();
    (
        totals.map(Option::unwrap).to_vec(),
        holes.iter().map(cut).collect(),
    )
}

/// Holes moved onto a neighbour, off the grid and back, each while the rest
/// of the plate stands.
fn moves() -> [(usize, SpatialBox<2>); 4] {
    [
        (11, square(9.5, 9., 2.)),
        (27, square(60., 60., 2.)),
        (12, square(9., 9.5, 2.)),
        (11, hole(11)),
    ]
}

#[test]
fn a_plate_edited_in_place_settles_as_one_drilled_where_it_ended() {
    let mut areas: Vec<_> = (0..40).map(|at| (at, hole(at))).collect();
    let edited = |workers| {
        let home = open(workers);
        let s = designer(&home);
        let part = stock(&s);
        let holes: Vec<_> = (areas.chunks(8))
            .flat_map(|batch| drill(&s, part, batch))
            .collect();
        for (at, to) in moves() {
            relocate(&s, holes[at], to);
        }
        outcome(&s, part, &holes)
    };
    let (serial, parallel) = (edited(1), edited(4));
    for (at, to) in moves() {
        areas[at].1 = to;
    }
    let home = open(1);
    let s = designer(&home);
    let part = stock(&s);
    let holes = drill(&s, part, &areas);
    assert_eq!(serial, outcome(&s, part, &holes));
    assert_eq!(parallel, serial);
}

#[test]
fn an_unchanged_total_is_cut_off_though_later_stages_reach_more_of_the_plate() {
    let home = open(1);
    let s = designer(&home);
    let part = stock(&s);
    let areas: Vec<_> = (0..20).map(|at| (at, hole(at))).collect();
    let holes = drill(&s, part, &areas);
    let diagnostics = worth_query_ops::OpsHome::new(&home).diagnostics();
    let tally = || {
        diagnostics
            .settlement_stats::<Tally>(Some(part.id()))
            .unwrap()
    };
    let before = tally();
    let total = || s.pin().unwrap().output::<Tally>(part).unwrap().unwrap();
    assert_eq!(total(), 210); // The twenty labels are 1 through 20.

    // Moving the cavity changes the strips but preserves Trim's label.
    // Tally verifies its reads without executing, even as Finish and Ledger run.
    let ledger = || {
        diagnostics
            .settlement_stats::<Ledger>(Some(part.id()))
            .unwrap()
            .settlement
            .executions
    };
    let prior = ledger();
    let report = relocate(&s, holes[1], square(8.5, 0.5, 2.));
    assert!(report.settlement_waves > 2, "{report:?}");
    assert_eq!(report.verified, 1, "{report:?}");
    assert_eq!(report.cut_off, 0, "{report:?}");
    assert_eq!(tally().settlement.executions, before.settlement.executions);
    assert_eq!(ledger(), prior + 1);
    assert_eq!(total(), 210);

    // Swapping two labels changes both scalar inputs but preserves their sum.
    // This time Tally must execute and cut off its equal answer exactly once.
    s.act(SwapPositions {
        a: holes[0],
        b: holes[1],
    })
    .unwrap();
    let after = tally();
    assert_eq!(
        after.settlement.executions,
        before.settlement.executions + 1
    );
    assert_eq!(
        after.settlement.early_cutoffs,
        before.settlement.early_cutoffs + 1
    );
    assert_eq!(total(), 210);
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="fixture.ordinal",version=1,life=owner)]
pub struct Ordinal(pub i64);
