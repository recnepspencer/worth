//! Placed members of one assembly that stand close settle a row, joined on
//! rows that are settled themselves. A member with no pose can be in no
//! pair, so each page tells of it beside its hits.
use worth_query_decl::lowering::WitnessedProducer;
use worth_query_ops::OpsReadExt;
mod preview;
mod selection;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use worth_query_decl::lowering::*;
use worth_query_decl::*;
use worth_query_host::{
    Draft, Error, GrantTarget, Home, PinnedSnapshot, Session, SnapshotRead, MAIN,
};
use worth_query_open::{Below, RamDisk, RamMedia, Reached};
use worth_query_ops::{Gap, SettledPage, UndecidedReason};

use super::paths::{
    Container, Inner, Members, Override, Overrides, PlacePaths, PlacedPath, PlacedPathOpen,
    ProjectedAreas, Root, Step, Supply, Unplaced,
};
use super::{APART, DENIED, OWNERS};
use crate::suite::fixture::{config, entrant, grant, OWNER};

/// Someone waiting on everything placed under one root.
#[derive(WorthEntity)]
#[worth(name = "assembly.review")]
pub struct Review {
    #[worth(weak_ref = "reviewed assembly")]
    pub root: EntityRef<Root>,
}

#[derive(WorthIndex)]
#[worth(name = "assembly.reviews", on = Review, ordered(root))]
pub struct Reviews;

#[derive(WorthIndex)]
#[worth(name = "assembly.placed", on = PlacedPath, ordered(root))]
pub struct Placed;

#[derive(WorthSettledRow)]
#[worth(
    name = "assembly.neighbour",
    key(left, right),
    witnessed_by(left, right)
)]
pub struct Neighbour {
    pub left: SettledRef<PlacedPath>,
    pub right: SettledRef<PlacedPath>,
    pub apart: i64,
}

#[derive(WorthPairProducer)]
#[worth(
    name = "assembly.find_neighbours", left = ProjectedAreas, right = ProjectedAreas,
    row = Neighbour, pad = 1.0, reads(PlacedPath::POSE)
)]
pub struct FindNeighbours;

#[derive(WorthSettledRow)]
#[worth(
    name = "assembly.reviewed",
    key(path, review),
    witnessed_by(path, review)
)]
pub struct Reviewed {
    pub path: SettledRef<PlacedPath>,
    pub review: EntityRef<Review>,
    pub pose: i64,
}

#[derive(WorthPairProducer)]
#[worth(
    name = "assembly.review_paths", left = Placed, right = Reviews, row = Reviewed,
    reads(PlacedPath::POSE)
)]
pub struct ReviewPaths;

#[derive(Clone, Default)]
pub struct AssembleHooks {
    pub runs: Arc<std::sync::atomic::AtomicUsize>,
    pub on_step: Arc<Mutex<Option<Box<dyn FnMut() + Send>>>>,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "assembly.assemble_op")]
#[repr(u8)]
pub enum AssembleOp {
    Seed200 = 1,
    SetStepOffset {
        step: EntityRef<Step>,
        offset: i64,
    } = 2,
    SeedChain {
        first_scope_raw: u64,
    } = 3,
    InsertStep {
        scope_raw: u64,
        container: EntityRef<Container>,
        offset: i64,
        run_hook: bool,
    } = 4,
    InsertReview {
        scope_raw: u64,
        root: EntityRef<Root>,
    } = 5,
    SeedPreviewRoot = 6,
    DeleteStep {
        step: EntityRef<Step>,
    } = 7,
    SeedWindowRoot = 8,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.assemble_out",version=1,life=owner)]
pub struct AssembleOut {
    pub containers: worth_query_decl::BoundedVec<EntityRef<Container>, 4096>,
    pub roots: worth_query_decl::BoundedVec<EntityRef<Root>, 4096>,
    pub reviews: worth_query_decl::BoundedVec<EntityRef<Review>, 4096>,
    pub steps: worth_query_decl::BoundedVec<EntityRef<Step>, 4096>,
}

#[worth_query_host::action(
    name = "assembly.assemble",
    writes(Container, Root, Step, Inner, Review),
    with = AssembleHooks
)]
pub fn assemble(
    d: &mut Draft<'_, Assembled, Assemble>,
    hooks: &AssembleHooks,
    ops: worth_query_decl::BoundedVec<AssembleOp, 4096>,
) -> Result<AssembleOut, Error> {
    let mut out = AssembleOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            AssembleOp::Seed200 => {
                let scopes = [OWNERS[0], OWNERS[1], OWNERS[2], APART];
                let pose = |at: i64| at * 37 % 300;
                let d = d.in_scope(OWNERS[0]);
                let container = d.insert(Container { size: 1 })?;
                let root = d.insert(Root { container })?;
                for at in 0..200_usize {
                    let member = step(container, pose(i64::try_from(at).unwrap()));
                    out.steps
                        .try_push(d.in_scope(scopes[at % 4]).insert(member)?)?;
                }
                out.roots.try_push(root)?;
            }
            AssembleOp::SetStepOffset { step, offset } => d.set(step, Step::OFFSET, offset)?,
            AssembleOp::SeedChain { first_scope_raw } => {
                let scope = ScopeKey::__from_raw_storage(first_scope_raw);
                let d = d.in_scope(OWNERS[0]);
                let mut container = d.insert(Container { size: 1 })?;
                let root = d.insert(Root { container })?;
                let review = d.insert(Review { root })?;
                d.insert(step(container, 500))?;
                for level in 0..4 {
                    let owner = if level == 0 { scope } else { OWNERS[0] };
                    let member = d.in_scope(owner).insert(step(container, 10))?;
                    out.steps.try_push(member)?;
                    container = d.insert(Container { size: 1 })?;
                    d.relate::<Inner>(member, container)?;
                }
                out.roots.try_push(root)?;
                out.reviews.try_push(review)?;
            }
            AssembleOp::InsertStep {
                scope_raw,
                container,
                offset,
                run_hook,
            } => {
                if run_hook {
                    hooks.runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                let placed = d
                    .in_scope(ScopeKey::__from_raw_storage(scope_raw))
                    .insert(step(container, offset))?;
                if run_hook {
                    let mut hook = hooks.on_step.lock().unwrap().take();
                    if let Some(ref mut f) = hook {
                        f();
                    }
                }
                out.steps.try_push(placed)?;
            }
            AssembleOp::InsertReview { scope_raw, root } => {
                let review = d
                    .in_scope(ScopeKey::__from_raw_storage(scope_raw))
                    .insert(Review { root })?;
                out.reviews.try_push(review)?;
            }
            AssembleOp::SeedPreviewRoot => {
                let d = d.in_scope(OWNERS[0]);
                let container = d.insert(Container { size: 1 })?;
                let root = d.insert(Root { container })?;
                d.insert(step(container, 30))?;
                let retired = d.insert(step(container, 31))?;
                out.containers.try_push(container)?;
                out.roots.try_push(root)?;
                out.steps.try_push(retired)?;
            }
            AssembleOp::DeleteStep { step } => d.delete(step)?,
            AssembleOp::SeedWindowRoot => {
                let d = d.in_scope(OWNERS[0]);
                let container = d.insert(Container { size: 1 })?;
                let root = d.insert(Root { container })?;
                for offset in [1, 2, 3] {
                    d.insert(step(container, offset))?;
                }
                out.roots.try_push(root)?;
            }
        }
    }
    Ok(out)
}

worth_program! {
    pub struct Assembled;
    name: "assembly.neighbours",




    declare: [FindNeighbours, ReviewPaths, Members, Overrides, ProjectedAreas, Placed, Reviews, Container, Root, Step, Override, Review, PlacedPath, Neighbour, Reviewed, Assemble, PlacePaths, Inner, Supply],
    resources: [AssembleHooks],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Pair = (EntityId, EntityId);

/// How many paths ran, and which neighbours.
#[derive(Clone, Default)]
struct Runs {
    paths: Arc<Mutex<usize>>,
    pairs: Arc<Mutex<BTreeSet<Pair>>>,
}

impl Runs {
    fn take(&self) -> (usize, BTreeSet<Pair>) {
        let paths = std::mem::take(&mut *self.paths.lock().unwrap());
        (paths, std::mem::take(&mut *self.pairs.lock().unwrap()))
    }
}

struct World {
    home: Home<Assembled>,
    author: Session<Assembled>,
    runs: Runs,
    hooks: AssembleHooks,
}

impl World {
    fn new() -> Self {
        let runs = Runs::default();
        let hooks = AssembleHooks::default();
        let (paths, pairs) = (runs.paths.clone(), runs.pairs.clone());
        let home = worth_query_open::HomeBuilder::<Assembled>::new(
            RamMedia::new(&RamDisk::new()),
            config(),
        )
        .provide(hooks.clone())
        .bind_path_producer::<PlacePaths>(move |reads, at| {
            *paths.lock().unwrap() += 1;
            let offset = reads.read_field(at.step, Step::OFFSET)?;
            if offset < 0 {
                return Err(Unplaced::MissingPose.into());
            }
            let pose = at.parent.map_or(0, |above| above.pose) + offset;
            let area = SpatialBox::new([pose as f64; 3], [pose as f64; 3]).unwrap();
            Ok(Some(Reached {
                row: PlacedPathOpen { pose, area },
                below: Below::Declared,
            }))
        })
        .bind_pair_producer::<FindNeighbours>(
            move |reads, left, right| {
                let ran = pairs.lock().unwrap().insert((left.id(), right.id()));
                assert!(ran, "a pair ran twice in one commit");
                let poses = [left, right].map(|end| reads.read_field(end, PlacedPath::POSE));
                let [left, right] = poses;
                let apart = (left? - right?).abs();
                Ok(Some(NeighbourOpen { apart }))
            },
            (),
        )
        .bind_pair_producer::<ReviewPaths>(
            |reads, path, _| {
                let pose = reads.read_field(path, PlacedPath::POSE)?;
                Ok(Some(ReviewedOpen { pose }))
            },
            (),
        )
        .open()
        .unwrap()
        .0;
        let author = entrant(&home, "author");
        grant(&home, ("on main", author), OWNER, GrantTarget::Branch(MAIN));
        for scope in OWNERS.into_iter().chain([APART, DENIED]) {
            let label = format!("author in {}", scope.get());
            grant(&home, (&label, author), OWNER, GrantTarget::Scope(scope));
        }
        let author = home.session(author).unwrap();
        Self {
            home,
            author,
            runs,
            hooks,
        }
    }

    fn reader(&self, scopes: &[ScopeKey]) -> Session<Assembled> {
        let who = entrant(&self.home, "reader");
        for scope in scopes {
            let label = format!("reader in {}", scope.get());
            let target = GrantTarget::Scope(*scope);
            grant(&self.home, (&label, who), &[Ability::Read], target);
        }
        self.home.session(who).unwrap()
    }

    fn edit(&self, ops: Vec<AssembleOp>) -> AssembleOut {
        let acted = self.author.act(Assemble {
            ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
        });
        acted.unwrap()
    }

    /// The path row standing at `pose`, by identity.
    fn at(&self, root: EntityRef<Root>, pose: i64) -> Vec<SettledRef<PlacedPath>> {
        let point = SpatialBox::new([pose as f64; 3], [pose as f64; 3]).unwrap();
        let probe = (root, point);
        let page = self.author.pin().unwrap().settled::<ProjectedAreas>(probe);
        let (rows, _) = page.unwrap().into_parts();
        rows.iter().map(|row| row.0).collect()
    }
}

fn step(container: EntityRef<Container>, offset: i64) -> Step {
    Step {
        container,
        offset,
        cost: 0,
    }
}

/// How far each neighbour stands from `end`, and what the page misses.
fn neighbours(
    pin: &PinnedSnapshot<Assembled>,
    end: SettledRef<PlacedPath>,
) -> (BTreeSet<(Pair, i64)>, Vec<Gap>) {
    let (rows, gaps) = pin
        .pairs::<FindNeighbours>(worth_query_ops::PairQuery::Left(end))
        .unwrap()
        .into_parts();
    let rows = rows.iter().map(|row| {
        let row = row.1.decode().unwrap();
        ((row.left.id(), row.right.id()), row.apart)
    });
    (rows.collect(), gaps)
}

#[test]
fn moving_one_of_200_members_runs_one_path_and_only_its_pairs() {
    let world = World::new();
    // A stride through the poses, so that each has a few close neighbours.
    let pose = |at: i64| at * 37 % 300;
    let seeded = world.edit(vec![AssembleOp::Seed200]);
    let (root, steps) = (seeded.roots[0], seeded.steps);
    let mut poses: Vec<_> = (0..200).map(pose).collect();
    let expected = |poses: &[i64], moved: usize| {
        let own = world.at(root, poses[moved]);
        let near = |at: &&i64| (*at - poses[moved]).abs() <= 1;
        let ends = poses.iter().filter(near).flat_map(|&at| world.at(root, at));
        let ends: BTreeSet<_> = ends.map(|end| end.id()).collect();
        let pairs = |own: EntityId| {
            let others = ends.iter().filter(move |&&end| end != own);
            others.map(move |&end| (own.min(end), own.max(end)))
        };
        own.into_iter()
            .map(|own| (own, pairs(own.id()).collect::<BTreeSet<_>>()))
            .collect::<Vec<_>>()
    };
    assert_eq!(world.runs.take().0, 200);
    // The next pose has neighbours of its own and is free itself.
    let free = (1..300)
        .find(|at| !poses.contains(at) && poses.contains(&(at - 1)) && poses.contains(&(at + 1)));
    for (moved, to) in [(9, free.unwrap()), (9, 1_000), (60, 1_001)] {
        let lost = expected(&poses, moved)[0].clone();
        world.edit(vec![AssembleOp::SetStepOffset {
            step: steps[moved],
            offset: to,
        }]);
        poses[moved] = to;
        let [(own, pairs)] = &expected(&poses, moved)[..] else {
            panic!("one member stands at {to}")
        };
        assert_eq!(own, &lost.0, "a moved member keeps its row");
        assert_eq!(world.runs.take(), (1, pairs.clone()), "moved to {to}");
        let (rows, gaps) = neighbours(&world.author.pin().unwrap(), *own);
        assert_eq!(gaps, []);
        assert_eq!(
            rows.into_iter().map(|row| row.0).collect::<BTreeSet<_>>(),
            *pairs
        );
    }
}

/// One member that is placed, and a chain of four whose first may refuse.
struct Chain {
    root: EntityRef<Root>,
    review: EntityRef<Review>,
    first: EntityRef<Step>,
}

fn chain(world: &World, scope: ScopeKey) -> Chain {
    let seeded = world.edit(vec![AssembleOp::SeedChain {
        first_scope_raw: scope.get(),
    }]);
    Chain {
        root: seeded.roots[0],
        review: seeded.reviews[0],
        first: seeded.steps[0],
    }
}

fn reasons(gaps: &[Gap]) -> Vec<(&'static str, &UndecidedReason)> {
    gaps.iter().map(|gap| (gap.producer, &gap.reason)).collect()
}

#[test]
fn a_page_with_no_hits_tells_of_every_member_below_a_refused_one() {
    let world = World::new();
    let chain = chain(&world, OWNERS[1]);
    let reader = world.reader(&OWNERS);
    let alone = world.at(chain.root, 500)[0];
    let below = world.at(chain.root, 30)[0];
    let (rows, gaps) = neighbours(&reader.pin().unwrap(), alone);
    assert!(rows.is_empty() && gaps.is_empty());
    world.edit(vec![AssembleOp::SetStepOffset {
        step: chain.first,
        offset: -1,
    }]);
    let pin = reader.pin().unwrap();
    let refused = UndecidedReason::Refused(
        worth_relational::Refusal::encode(&Unplaced::MissingPose).unwrap(),
    );
    let ancestor = (PlacePaths::NAME, &UndecidedReason::Ancestor);
    let mut placed = vec![(PlacePaths::NAME, &refused), ancestor, ancestor, ancestor];
    placed.sort_by_key(|gap| gap.1 != &refused);
    // A member with a pose of its own, and one that lost it.
    for end in [alone, below] {
        let (rows, gaps) = neighbours(&pin, end);
        assert!(rows.is_empty());
        let mut told = reasons(&gaps);
        told.sort_by_key(|gap| gap.1 != &refused);
        assert_eq!(told, placed);
    }
    assert!(pin
        .pairs::<FindNeighbours>(worth_query_ops::PairQuery::Left(alone))
        .unwrap()
        .complete()
        .is_err());
}

#[test]
fn a_key_join_settles_undecided_pairs_of_undecided_members() {
    let world = World::new();
    let chain = chain(&world, OWNERS[1]);
    let reader = world.reader(&OWNERS);
    let page = |session: &Session<Assembled>| -> SettledPage<Reviewed> {
        let pin = session.pin().unwrap();
        pin.pairs::<ReviewPaths>(worth_query_ops::PairQuery::Right(chain.review))
            .unwrap()
    };
    assert_eq!(page(&reader).complete().unwrap().len(), 5);
    world.edit(vec![AssembleOp::SetStepOffset {
        step: chain.first,
        offset: -1,
    }]);
    let (rows, gaps) = page(&reader).into_parts();
    assert_eq!(rows.len(), 1);
    let of = |producer: &str| {
        let gaps = gaps.iter().filter(|gap| gap.producer == producer);
        gaps.map(|gap| gap.reason.clone()).collect::<Vec<_>>()
    };
    assert_eq!(of(ReviewPaths::NAME), vec![UndecidedReason::Input; 4]);
    assert_eq!(of(PlacePaths::NAME).len(), 4);
    world.edit(vec![AssembleOp::SetStepOffset {
        step: chain.first,
        offset: 20,
    }]);
    let poses = page(&reader).complete().unwrap();
    let poses: BTreeSet<_> = poses
        .iter()
        .map(|row| row.1.decode().unwrap().pose)
        .collect();
    assert_eq!(poses, BTreeSet::from([20, 30, 40, 50, 500]));
}

#[test]
fn a_reader_who_cannot_see_the_refused_member_is_told_of_none_below_it() {
    let world = World::new();
    let chain = chain(&world, DENIED);
    let reader = world.reader(&OWNERS);
    let alone = world.at(chain.root, 500)[0];
    let told = |session: &Session<Assembled>| {
        let pin = session.pin().unwrap();
        let reviewed = pin
            .pairs::<ReviewPaths>(worth_query_ops::PairQuery::Right(chain.review))
            .unwrap();
        let (rows, gaps) = reviewed.into_parts();
        (neighbours(&pin, alone), rows.len(), gaps)
    };
    let before = told(&reader);
    world.edit(vec![AssembleOp::SetStepOffset {
        step: chain.first,
        offset: -1,
    }]);
    assert_eq!(told(&reader), before);
    assert_eq!(before.1, 1);
    assert_eq!(told(&world.author).0 .1.len(), 4);
}

#[test]
fn a_review_landing_while_a_member_is_placed_is_paired_with_it() {
    let world = World::new();
    let Chain { root, .. } = chain(&world, OWNERS[1]);
    let container = world.author.pin().unwrap().row(root).unwrap().container;
    // The review is not written by whoever places the member, and it is no
    // left row, so only the member's own join region can tell of it.
    let landed: Arc<Mutex<Option<EntityRef<Review>>>> = Arc::default();
    let landed_slot = landed.clone();
    let other_session = world.home.session(world.author.principal()).unwrap();
    *world.hooks.on_step.lock().unwrap() = Some(Box::new(move || {
        let review = other_session
            .act(Assemble {
                ops: worth_query_decl::BoundedVec::new(vec![AssembleOp::InsertReview {
                    scope_raw: OWNERS[2].get(),
                    root,
                }])
                .unwrap(),
            })
            .unwrap()
            .reviews[0];
        *landed_slot.lock().unwrap() = Some(review);
    }));
    world.edit(vec![AssembleOp::InsertStep {
        scope_raw: OWNERS[0].get(),
        container,
        offset: 600,
        run_hook: true,
    }]);
    let runs = world.hooks.runs.load(std::sync::atomic::Ordering::SeqCst);
    let pin = world.author.pin().unwrap();
    let page = pin
        .pairs::<ReviewPaths>(worth_query_ops::PairQuery::Right(
            landed.lock().unwrap().unwrap(),
        ))
        .unwrap();
    let poses = page.complete().unwrap();
    let poses: BTreeSet<_> = poses
        .iter()
        .map(|row| row.1.decode().unwrap().pose)
        .collect();
    assert_eq!(poses, BTreeSet::from([10, 20, 30, 40, 500, 600]));
    assert_eq!(runs, 1, "only settlement ran again on the newer head");
}
