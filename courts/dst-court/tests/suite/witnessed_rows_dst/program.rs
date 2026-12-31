//! Members placed along every path of an assembly, and the pairs of placed
//! members that stand close, priced for who may read costs.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_decl::*;
use worth_query_host::Home;
use worth_query_open::{Below, HomeConfig, RamDisk, RamMedia, Reached};

#[derive(WorthEntity)]
#[worth(name = "works.container")]
pub struct Container {
    pub label: u64,
}

#[derive(WorthEntity)]
#[worth(name = "works.root")]
pub struct Root {
    #[worth(weak_ref = "expansion root")]
    pub container: EntityRef<Container>,
}

#[derive(WorthEntity)]
#[worth(name = "works.member")]
pub struct Member {
    #[worth(weak_ref = "membership")]
    pub container: EntityRef<Container>,
    pub label: u64,
    pub offset: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(WorthEntity)]
#[worth(name = "works.recipe")]
pub struct Recipe {
    #[worth(public_projection)]
    pub weight: i64,
    pub steps: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "works.inner", from = Member, to = Container, max_out = 1, cross_context)]
pub struct Inner {}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "works.supplied", from = Member, to = Recipe, max_out = 1, cross_context)]
pub struct Supplied {}

#[derive(WorthManagedIndex)]
#[worth(name = "works.members", on = Member, ordered(container))]
pub struct Members;

#[derive(WorthSettledRow)]
#[worth(name = "works.placed", key(root), witnessed_by(path))]
pub struct Placed {
    pub root: EntityRef<Root>,
    pub member: EntityRef<Member>,
    /// The labels from the root down to the member, folded.
    pub trail: u64,
    pub pose: i64,
    pub area: SpatialBox<3>,
}

#[derive(WorthMultikeyIndex)]
#[worth(name = "works.areas", on = Placed, spatial(root; area))]
pub struct Areas;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "works.unplaced")]
pub enum Unplaced {
    #[worth(say = "no pose")]
    NoPose,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "works.apart")]
pub enum Apart {
    #[worth(say = "no fit")]
    NoFit,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "works.unpriced")]
pub enum Unpriced {
    #[worth(say = "no price")]
    NoPrice,
}

#[derive(WorthPathProducer)]
#[worth(
    name = "works.place", refusal = Unplaced, root = Root, start = Root::CONTAINER, inward = Inner,
    steps = Members, row = Placed, max_depth = 16,
    reads(Member::OFFSET, Member::LABEL), linked(Supplied, Recipe::WEIGHT)
)]
pub struct Place;

#[derive(WorthSettledRow)]
#[worth(name = "works.close", key(left, right), witnessed_by(left, right))]
pub struct Close {
    pub left: SettledRef<Placed>,
    pub right: SettledRef<Placed>,
    pub weight: i64,
    #[worth(sensitive)]
    pub price: Detailed<i64, Unpriced>,
}

#[derive(worth_query_decl::WorthReads)]
#[worth(reads(Member::COST, Placed::MEMBER))]
pub struct FindCloseDetail;

#[derive(WorthPairProducer)]
#[worth(
    name = "works.find_close", refusal = Apart, left = Areas, right = Areas, row = Close, pad = 1.0,
    reads(Placed::POSE, Placed::MEMBER), detail = FindCloseDetail,
    linked(Supplied, Recipe::WEIGHT)
)]
pub struct FindClose;

#[derive(WorthAction)]
#[worth(
    name = "works.edit",
    writes(Container, Root, Member, Recipe, Inner, Supplied)
)]
pub struct Edit {}

worth_program! {
    pub struct Works;
    name: "works.program", entities: [Container, Root, Member, Recipe],
    relations: [Inner, Supplied], indexes: [Members, Areas], settled: [Placed, Close],
    path_producers: [Place], pair_producers: [FindClose], actions: [Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Two members whose poses add up to a multiple of this fit nowhere.
const UNFIT: i64 = 7;

pub fn point(pose: i64) -> SpatialBox<3> {
    SpatialBox::new([pose as f64; 3], [pose as f64; 3]).expect("a point")
}

pub fn open(disk: &RamDisk, config: HomeConfig, runs: &Arc<AtomicUsize>) -> Home<Works> {
    let [placed, paired, priced] = [runs.clone(), runs.clone(), runs.clone()];
    worth_query_open::HomeBuilder::<Works>::new(RamMedia::new(disk), config)
        .bind_path_producer::<Place>(move |reads, at| {
            placed.fetch_add(1, Ordering::Relaxed);
            let offset = reads.read_field(at.step, Member::OFFSET)?;
            if offset < 0 {
                return Err(Unplaced::NoPose.into());
            }
            let weight = reads.linked_field::<Supplied, _, _>(at.step, Recipe::WEIGHT)?;
            let (above, trail) = at.parent.map_or((0, 1), |p| (p.pose, p.trail));
            let label = reads.read_field(at.step, Member::LABEL)?;
            let pose = above + offset + weight.unwrap_or(0);
            let row = PlacedOpen {
                member: at.step,
                trail: trail.wrapping_mul(1_009).wrapping_add(label),
                pose,
                area: point(pose),
            };
            let below = Below::Declared;
            Ok(Some(Reached { row, below }))
        })
        .bind_pair_producer::<FindClose>(
            move |reads, left, right| {
                paired.fetch_add(1, Ordering::Relaxed);
                let (mut poses, mut weight) = (0, 0);
                for end in [left, right] {
                    poses += reads.read_field(end, Placed::POSE)?;
                    let member = reads.read_field(end, Placed::MEMBER)?;
                    let own = reads.linked_field::<Supplied, _, _>(member, Recipe::WEIGHT)?;
                    weight += own.unwrap_or(0);
                }
                match poses % UNFIT {
                    0 => Err(Apart::NoFit.into()),
                    // Some neighbours are not worth a row.
                    1 => Ok(None),
                    _ => Ok(Some(CloseOpen { weight })),
                }
            },
            Box::new(move |reads, left, right, _| {
                priced.fetch_add(1, Ordering::Relaxed);
                let mut price = 0;
                for end in [left, right] {
                    let member = reads.read_field(end, Placed::MEMBER)?;
                    let cost = reads.read_field(member, Member::COST)?;
                    if cost < 0 {
                        return Err(Unpriced::NoPrice.into());
                    }
                    price += cost;
                }
                Ok(price)
            }),
        )
        .open()
        .expect("the works open")
        .0
}
