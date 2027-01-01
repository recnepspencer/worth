//! A skid built by four companies: an integrator, two station builders and a
//! bolt supplier. Both stations hold the same drive. Clashes and drawings
//! settle from everyone's parts and are read by whoever may open them.
mod journeys;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    atomic::{AtomicU64, AtomicUsize, Ordering},
    Arc,
};

use worth_query_decl::lowering::*;
use worth_query_decl::*;
use worth_query_host::{
    ChargedBytes, Draft, Error, Grant, GrantTarget, Home, ReadHead, Session, MAIN,
};
use worth_query_open::{Below, HomeConfig, RamDisk, RamMedia, Reached};

use crate::suite::fixture::config;

/// An assembly or a single part. Its maker releases its box and whether it
/// is solid; how it is made stays with the maker.
#[derive(WorthEntity)]
#[worth(name = "plant.definition")]
pub struct Definition {
    #[worth(public_projection)]
    pub extent: SpatialBox<3>,
    #[worth(public_projection)]
    pub solid: bool,
    pub recipe: i64,
}

#[derive(WorthEntity)]
#[worth(name = "plant.product")]
pub struct Product {
    #[worth(weak_ref = "what the product is built from")]
    pub definition: EntityRef<Definition>,
}

#[derive(WorthEntity)]
#[worth(name = "plant.member")]
pub struct Member {
    #[worth(weak_ref = "the assembly it sits in")]
    pub within: EntityRef<Definition>,
    pub x: i64,
    pub y: i64,
    pub z: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plant.shape", from = Member, to = Definition, max_out = 1, cross_context)]
pub struct Shape {}

#[derive(WorthIndex)]
#[worth(name = "plant.members", on = Member, ordered(within))]
pub struct Members;

#[derive(WorthSettledRow)]
#[worth(name = "plant.placed", key(product), witnessed_by(path))]
pub struct PlacedPath {
    pub product: EntityRef<Product>,
    pub x: i64,
    pub y: i64,
    pub z: i64,
    pub solid: bool,
    pub area: SpatialBox<3>,
}

#[derive(WorthIndex)]
#[worth(name = "plant.placed_areas", on = PlacedPath, spatial(product; area))]
pub struct PlacedAreas;

#[derive(WorthIndex)]
#[worth(name = "plant.placed_in", on = PlacedPath, ordered(product))]
pub struct PlacedIn;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "plant.unplaced")]
pub enum Unplaced {
    #[worth(say = "no shape")]
    NoShape,
}

#[derive(WorthPathProducer)]
#[worth(
    name = "plant.place", refusal = Unplaced, root = Product, start = Product::DEFINITION, inward = Shape,
    steps = Members, row = PlacedPath, max_depth = 8,
    reads(Member::X, Member::Y, Member::Z),
    linked(Shape, Definition::EXTENT), linked(Shape, Definition::SOLID)
)]
pub struct Place;

/// Two solid parts closer than a quarter of a unit.
#[derive(WorthSettledRow)]
#[worth(name = "plant.near_pair", key(left, right), witnessed_by(left, right))]
pub struct NearPair {
    pub left: SettledRef<PlacedPath>,
    pub right: SettledRef<PlacedPath>,
    pub area: SpatialBox<3>,
}

#[derive(WorthIndex)]
#[worth(name = "plant.near_areas", on = NearPair, spatial(left; area))]
pub struct NearAreas;

#[derive(WorthPairProducer)]
#[worth(
    name = "plant.find_near", left = PlacedAreas, right = PlacedAreas, row = NearPair,
    pad = 0.25, reads(PlacedPath::SOLID, PlacedPath::AREA)
)]
pub struct FindNear;

/// A drawing of a whole product from above.
#[derive(WorthEntity)]
#[worth(name = "plant.view")]
pub struct View {
    #[worth(weak_ref = "the product it draws")]
    pub product: EntityRef<Product>,
}

#[derive(WorthIndex)]
#[worth(name = "plant.views", on = View, ordered(product))]
pub struct Views;

#[derive(WorthSettledRow)]
#[worth(
    name = "plant.projected_area",
    key(view, path),
    witnessed_by(view, path)
)]
pub struct ProjectedArea {
    pub view: EntityRef<View>,
    pub path: SettledRef<PlacedPath>,
    pub area: SpatialBox<2>,
}

#[derive(WorthIndex)]
#[worth(name = "plant.tiles", on = ProjectedArea, spatial(view; area))]
pub struct Tiles;

#[derive(WorthPairProducer)]
#[worth(
    name = "plant.project", left = Views, right = PlacedIn, row = ProjectedArea,
    reads(PlacedPath::SOLID, PlacedPath::AREA)
)]
pub struct Project;

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "plant.op")]
#[repr(u8)]
pub enum PlantOp {
    BuildSkid {
        s0x: i64,
        s0y: i64,
        s0z: i64,
        s1x: i64,
        s1y: i64,
        s1z: i64,
        mx: i64,
        my: i64,
        mz: i64,
        bx: i64,
        by: i64,
        bz: i64,
    } = 1,
    Stand {
        member: EntityRef<Member>,
        x: i64,
        y: i64,
        z: i64,
    } = 2,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.plant_out",version=1,life=owner)]
pub struct PlantOut {
    pub product: Option<EntityRef<Product>>,
    pub view: Option<EntityRef<View>>,
    pub stations: worth_query_decl::BoundedVec<EntityRef<Member>, 4096>,
    pub motor: Option<EntityRef<Member>>,
    pub bolt: Option<EntityRef<Member>>,
}

#[worth_query_host::action(name = "plant.edit", writes(Definition, Product, Member, Shape, View))]
pub fn edit(
    d: &mut Draft<'_, Plant, Edit>,
    ops: worth_query_decl::BoundedVec<PlantOp, 4096>,
) -> Result<PlantOut, Error> {
    let mut out = PlantOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            PlantOp::BuildSkid {
                s0x,
                s0y,
                s0z,
                s1x,
                s1y,
                s1z,
                mx,
                my,
                mz,
                bx,
                by,
                bz,
            } => {
                let mut define = |owner, size: Point, solid| {
                    d.in_scope(company(owner)).insert(Definition {
                        extent: cuboid([0; 3], size.map(|side| side as f64)),
                        solid,
                        recipe: 7,
                    })
                };
                let skid = define(INTEGRATOR, [30, 3, 1], false)?;
                let built = [
                    define(STATIONS[0], [4, 2, 1], false)?,
                    define(STATIONS[1], [4, 2, 1], false)?,
                ];
                let drive = define(INTEGRATOR, [2, 1, 1], false)?;
                let (frame, part) = (define(LIBRARY, FRAME, true)?, define(LIBRARY, PART, true)?);
                let mut put = |owner, within, shape, [x, y, z]: Point| {
                    let member = Member { within, x, y, z };
                    let member = d.in_scope(company(owner)).insert(member)?;
                    d.relate::<Shape>(member, shape)?;
                    Ok::<_, Error>(member)
                };
                for (station, within) in STATIONS.into_iter().zip(built) {
                    put(station, within, frame, [0; 3])?;
                    put(station, within, drive, DRIVE)?;
                }
                let motor = put(INTEGRATOR, drive, part, [mx, my, mz])?;
                let bolt = put(BOLTS, drive, part, [bx, by, bz])?;
                let stations = [
                    put(INTEGRATOR, skid, built[0], [s0x, s0y, s0z])?,
                    put(INTEGRATOR, skid, built[1], [s1x, s1y, s1z])?,
                ];
                let d = d.in_scope(company(INTEGRATOR));
                let product = d.insert(Product { definition: skid })?;
                let view = d.insert(View { product })?;
                out.product = Some(product);
                out.view = Some(view);
                out.stations.try_extend(stations)?;
                out.motor = Some(motor);
                out.bolt = Some(bolt);
            }
            PlantOp::Stand { member, x, y, z } => {
                d.set(member, Member::X, x)?;
                d.set(member, Member::Y, y)?;
                d.set(member, Member::Z, z)?;
            }
        }
    }
    Ok(out)
}

worth_program! {
    pub struct Plant;
    name: "plant.program",



    declare: [FindNear, Project, Members, PlacedAreas, PlacedIn, NearAreas, Views, Tiles, Definition, Product, Member, View, PlacedPath, NearPair, ProjectedArea, Edit, Place, Shape],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn cuboid(at: [i64; 3], size: [f64; 3]) -> SpatialBox<3> {
    let min = at.map(|at| at as f64);
    let max = [min[0] + size[0], min[1] + size[1], min[2] + size[2]];
    SpatialBox::new(min, max).unwrap()
}

/// Opens the plant, counting every callback in `runs`.
fn open(disk: &RamDisk, runs: &Arc<AtomicUsize>) -> Home<Plant> {
    open_charging(disk, config(), runs, &Charges::default())
}

/// What each kind of callback charges before it answers. None of them looks
/// at the refusal.
#[derive(Clone, Default)]
struct Charges {
    captured: Arc<std::sync::OnceLock<std::sync::Weak<worth_query_host::ReadHead<Plant>>>>,
    path: Arc<AtomicU64>,
    pair: Arc<AtomicU64>,
}

fn open_charging(
    disk: &RamDisk,
    config: HomeConfig,
    runs: &Arc<AtomicUsize>,
    charges: &Charges,
) -> Home<Plant> {
    let counted = || {
        let runs = runs.clone();
        move || runs.fetch_add(1, Ordering::Relaxed)
    };
    let (placed, met, drawn) = (counted(), counted(), counted());
    let Charges {
        path,
        pair,
        captured,
    } = charges.clone();
    worth_query_open::HomeBuilder::<Plant>::new(RamMedia::new(disk), config)
        .bind_path_producer::<Place>(move |reads, at| {
            placed();
            if let Some(pin) = captured.get().and_then(std::sync::Weak::upgrade) {
                let _ = pin.view(at.step);
            }
            let _ = reads.with_work(|_, work| {
                Ok(work.charge(path.load(Ordering::Relaxed), ChargedBytes::ZERO)?)
            });
            let (x, y, z) = at
                .parent
                .map_or((0, 0, 0), |above| (above.x, above.y, above.z));
            let x = x + reads.read_field(at.step, Member::X)?;
            let y = y + reads.read_field(at.step, Member::Y)?;
            let z = z + reads.read_field(at.step, Member::Z)?;
            let extent = reads.linked_field::<Shape, _, _>(at.step, Definition::EXTENT)?;
            let solid = reads.linked_field::<Shape, _, _>(at.step, Definition::SOLID)?;
            let extent = extent.ok_or(Unplaced::NoShape)?;
            let area = cuboid([x, y, z], extent.max());
            let solid = solid.unwrap_or(false);
            let row = PlacedPathOpen {
                x,
                y,
                z,
                solid,
                area,
            };
            Ok(Some(Reached {
                row,
                below: Below::Declared,
            }))
        })
        .bind_pair_producer::<FindNear>(
            move |reads, left, right| {
                met();
                let _ = reads.with_work(|_, work| {
                    Ok(work.charge(pair.load(Ordering::Relaxed), ChargedBytes::ZERO)?)
                });
                // An assembly's own box always meets its parts.
                if !reads.read_field(left, PlacedPath::SOLID)?
                    || !reads.read_field(right, PlacedPath::SOLID)?
                {
                    return Ok(None);
                }
                let (left, right) = (
                    reads.read_field(left, PlacedPath::AREA)?,
                    reads.read_field(right, PlacedPath::AREA)?,
                );
                let min = [0, 1, 2].map(|axis| left.min()[axis].min(right.min()[axis]));
                let max = [0, 1, 2].map(|axis| left.max()[axis].max(right.max()[axis]));
                let area = SpatialBox::new(min, max).unwrap();
                Ok(Some(NearPairOpen { area }))
            },
            (),
        )
        .bind_pair_producer::<Project>(
            move |reads, _, path| {
                drawn();
                if !reads.read_field(path, PlacedPath::SOLID)? {
                    return Ok(None);
                }
                let area = reads.read_field(path, PlacedPath::AREA)?;
                let flat = |corner: [f64; 3]| [corner[0], corner[1]];
                let area = SpatialBox::new(flat(area.min()), flat(area.max())).unwrap();
                Ok(Some(ProjectedAreaOpen { area }))
            },
            (),
        )
        .open()
        .unwrap()
        .0
}

/// The companies, by the scope their rows live in, and a library of part
/// definitions that only its keeper may open.
const INTEGRATOR: usize = 0;
const STATIONS: [usize; 2] = [1, 2];
const BOLTS: usize = 3;
const LIBRARY: usize = 4;
const fn company(at: usize) -> ScopeKey {
    ScopeKey::__from_raw_storage(41 + at as u64)
}

type Point = [i64; 3];

/// Where everything stands, as the test itself keeps it.
#[derive(Clone, Copy)]
struct Layout {
    stations: [Point; 2],
    motor: Point,
    bolt: Point,
}

/// Where a station holds its drive.
const DRIVE: Point = [1, 1, 0];
const FRAME: Point = [4, 1, 1];
const PART: Point = [1, 1, 1];

struct Solid {
    at: Point,
    size: Point,
    owners: BTreeSet<usize>,
}

impl Layout {
    fn solids(&self) -> Vec<Solid> {
        let add = |a: Point, b: Point| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
        let mut solids = Vec::new();
        for (station, at) in STATIONS.into_iter().zip(self.stations) {
            let drive = add(at, DRIVE);
            let mut solid = |at, size, owners: &[usize]| {
                let owners = owners.iter().copied().chain([INTEGRATOR, station]);
                let owners = owners.collect();
                solids.push(Solid { at, size, owners });
            };
            solid(at, FRAME, &[]);
            solid(add(drive, self.motor), PART, &[]);
            solid(add(drive, self.bolt), PART, &[BOLTS]);
        }
        solids
    }

    /// What someone who may open the rows of `companies` is to be told.
    fn told(&self, companies: &[usize]) -> Told {
        let mut solids = self.solids();
        solids.retain(|solid| solid.owners.iter().all(|owner| companies.contains(owner)));
        let mut told = Told::default();
        for (at, one) in solids.iter().enumerate() {
            told.solids.insert(one.at);
            told.drawn
                .insert([one.at[0], one.at[1], one.size[0], one.size[1]]);
            for other in &solids[at + 1..] {
                // On whole numbers a gap below a quarter is no gap.
                let meet = (0..3).all(|axis| {
                    one.at[axis] <= other.at[axis] + other.size[axis]
                        && other.at[axis] <= one.at[axis] + one.size[axis]
                });
                if meet {
                    told.near
                        .insert((one.at.min(other.at), one.at.max(other.at)));
                }
            }
        }
        told
    }
}

#[derive(Debug, Default, PartialEq)]
struct Told {
    solids: BTreeSet<Point>,
    near: BTreeSet<(Point, Point)>,
    drawn: BTreeSet<[i64; 4]>,
}
