use worth_query_ops::{OpsReadExt, OpsSessionExt};
mod causal;
mod changes;
mod labels;
mod live_windows;
mod tiles;
mod versions;
use worth_query_decl::lowering::*;
use worth_query_decl::*;

#[derive(WorthEntity)]
#[worth(name = "assembly.container")]
pub struct Container {
    pub size: i64,
}

#[derive(WorthEntity)]
#[worth(name = "assembly.root")]
pub struct Root {
    #[worth(weak_ref = "expansion root")]
    pub container: EntityRef<Container>,
}

#[derive(WorthEntity)]
#[worth(name = "assembly.step")]
pub struct Step {
    #[worth(weak_ref = "membership")]
    pub container: EntityRef<Container>,
    #[worth(public_projection)]
    pub offset: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "assembly.inner", from = Step, to = Container, max_out = 1, cross_context)]
pub struct Inner {}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="assembly.supply",from=Step,to=Step,max_out=1,cross_context)]
pub struct Supply {}

#[derive(WorthEntity)]
#[worth(name="assembly.override", disclosed_with=Root)]
pub struct Override {
    pub root: EntityRef<Root>,
    #[worth(weak_ref = "overridden member")]
    pub member: EntityRef<Step>,
    #[worth(weak_ref = "replacement assembly")]
    pub substitute: Option<EntityRef<Container>>,
}

#[derive(WorthIndex)]
#[worth(name="assembly.overrides", on=Override, ordered(member))]
pub struct Overrides;

#[derive(WorthIndex)]
#[worth(name = "assembly.members", on = Step, ordered(container))]
pub struct Members;

#[derive(WorthSettledRow)]
#[worth(name = "assembly.placed_path", key(root), witnessed_by(path))]
pub struct PlacedPath {
    pub root: EntityRef<Root>,
    pub pose: i64,
    pub area: SpatialBox<3>,
}

#[derive(WorthIndex)]
#[worth(name = "assembly.placed_areas", on = PlacedPath, spatial(root; area))]
pub struct ProjectedAreas;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "assembly.unplaced")]
pub enum Unplaced {
    #[worth(say = "missing pose")]
    MissingPose,
}

#[derive(WorthPathProducer)]
#[worth(
    name = "assembly.place", refusal = Unplaced, root = Root, start = Root::CONTAINER,
    inward = Inner, steps = Members, row = PlacedPath, max_depth = 64, probes(Overrides),reads(Step::OFFSET,Override::SUBSTITUTE),linked(Supply,Step::OFFSET)
)]
pub struct PlacePaths;

use crate::suite::fixture::{config, principal, EDITOR};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_host::Home;
use worth_query_open::{Below, HomeBuilder, HomeConfig, RamDisk, RamMedia, Reached};
use worth_query_ops::UndecidedReason;

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "assembly.op")]
#[repr(u8)]
pub enum AssemblyOp {
    SeedChainOffsets {
        offsets: Vec<i64>,
    } = 1,
    SeedSimpleRoot {
        size: i64,
    } = 2,
    SeedLoop {
        length: u64,
    } = 3,
    SeedRootWithSteps {
        size: i64,
        offsets: Vec<i64>,
    } = 4,
    SetStepOffset {
        step: EntityRef<Step>,
        offset: i64,
    } = 5,
    SetStepOffsetInScope {
        scope_raw: u64,
        step: EntityRef<Step>,
        offset: i64,
    } = 6,
    SetStepCost {
        step: EntityRef<Step>,
        cost: i64,
    } = 7,
    SeedCausalThreeLevel {
        scope_raw: u64,
    } = 8,
    SeedSharedMember = 9,
    InsertScopedInnerStep {
        scope_raw: u64,
        container: EntityRef<Container>,
        offset: i64,
        target: EntityRef<Container>,
    } = 10,
    SeedThreeStepChain {
        outer: i64,
        middle: i64,
    } = 11,
    SeedOverrideRoots {
        private_raw: u64,
        public_raw: u64,
    } = 12,
    InsertOverride {
        root: EntityRef<Root>,
        member: EntityRef<Step>,
        substitute: Option<EntityRef<Container>>,
    } = 13,
    SetOverrideSubstitute {
        change: EntityRef<Override>,
        substitute: Option<EntityRef<Container>>,
    } = 14,
    SeedSuppliedRoot {
        private_raw: u64,
    } = 15,
    SeedLeanCoverage {
        hit: u64,
        blocked: u64,
        refused: u64,
    } = 16,
    SeedVisibleAndHiddenSteps {
        private_raw: u64,
    } = 17,
    InsertContainer {
        size: i64,
    } = 18,
    DeleteStep {
        step: EntityRef<Step>,
    } = 19,
    SeedTwoPartitions = 20,
    SeedSixtyFourChain = 21,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.assembly_out",version=1,life=owner)]
pub struct AssemblyOut {
    pub containers: worth_query_decl::BoundedVec<EntityRef<Container>, 4096>,
    pub roots: worth_query_decl::BoundedVec<EntityRef<Root>, 4096>,
    pub steps: worth_query_decl::BoundedVec<EntityRef<Step>, 4096>,
    pub overrides: worth_query_decl::BoundedVec<EntityRef<Override>, 4096>,
}

#[derive(WorthAction)]
#[worth(
    name = "assembly.edit",
    writes(Container, Root, Step, Inner, Supply, Override)
)]
pub struct Edit {
    pub ops: worth_query_decl::BoundedVec<AssemblyOp, 4096>,
}

impl<P: ProgramScope> worth_query_host::InstalledAction<P> for Edit
where
    P: Declares<Entity, Container>
        + Declares<Entity, Root>
        + Declares<Entity, Step>
        + Declares<Entity, Override>
        + Declares<Relation, Inner>
        + Declares<Relation, Supply>,
{
    type Made = AssemblyOut;
    type Refusal = worth_query_host::Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, P, Self>,
        input: Self,
        _: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = AssemblyOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                AssemblyOp::SeedChainOffsets { offsets } => {
                    let mut container = d.insert(Container { size: 0 })?;
                    let root = d.insert(Root { container })?;
                    for offset in offsets {
                        let step = d.insert(Step {
                            container,
                            offset,
                            cost: 0,
                        })?;
                        container = d.insert(Container { size: 1 })?;
                        d.relate::<Inner>(step, container)?;
                    }
                    out.roots.try_push(root)?;
                }
                AssemblyOp::SeedSimpleRoot { size } => {
                    let container = d.insert(Container { size })?;
                    out.roots.try_push(d.insert(Root { container })?)?;
                }
                AssemblyOp::SeedLoop { length } => {
                    let start = d.insert(Container { size: 1 })?;
                    let root = d.insert(Root { container: start })?;
                    let mut container = start;
                    for depth in 1..=length {
                        let step = d.insert(Step {
                            container,
                            offset: 1,
                            cost: 0,
                        })?;
                        container = if depth == length {
                            start
                        } else {
                            d.insert(Container { size: 1 })?
                        };
                        d.relate::<Inner>(step, container)?;
                    }
                    out.roots.try_push(root)?;
                }
                AssemblyOp::SeedRootWithSteps { size, offsets } => {
                    let container = d.insert(Container { size })?;
                    out.roots.try_push(d.insert(Root { container })?)?;
                    for offset in offsets {
                        out.steps.try_push(d.insert(Step {
                            container,
                            offset,
                            cost: 0,
                        })?)?;
                    }
                }
                AssemblyOp::SetStepOffset { step, offset } => d.set(step, Step::OFFSET, offset)?,
                AssemblyOp::SetStepOffsetInScope {
                    scope_raw,
                    step,
                    offset,
                } => d.in_scope(ScopeKey::__from_raw_storage(scope_raw)).set(
                    step,
                    Step::OFFSET,
                    offset,
                )?,
                AssemblyOp::SetStepCost { step, cost } => d.set(step, Step::COST, cost)?,
                AssemblyOp::SeedCausalThreeLevel { scope_raw } => {
                    let hidden = ScopeKey::__from_raw_storage(scope_raw);
                    let summary = d.insert(Container { size: 0 })?;
                    let mut container = d.insert(Container { size: 1 })?;
                    let root = d.insert(Root { container })?;
                    for offset in [10, 20, 30] {
                        let step = d.in_scope(hidden).insert(Step {
                            container,
                            offset,
                            cost: 1,
                        })?;
                        container = d.insert(Container { size: 1 })?;
                        d.relate::<Inner>(step, container)?;
                        out.steps.try_push(step)?;
                    }
                    out.containers.try_push(summary)?;
                    out.roots.try_push(root)?;
                }
                AssemblyOp::SeedSharedMember => {
                    let start = d.insert(Container { size: 1 })?;
                    let root = d.insert(Root { container: start })?;
                    let shared = d.insert(Container { size: 2 })?;
                    let first = d.insert(Step {
                        container: start,
                        offset: 10,
                        cost: 0,
                    })?;
                    d.relate::<Inner>(first, shared)?;
                    let member = d.insert(Step {
                        container: shared,
                        offset: 1,
                        cost: 0,
                    })?;
                    out.roots.try_push(root)?;
                    out.containers.try_extend([start, shared])?;
                    out.steps.try_push(member)?;
                }
                AssemblyOp::InsertScopedInnerStep {
                    scope_raw,
                    container,
                    offset,
                    target,
                } => {
                    let second =
                        d.in_scope(ScopeKey::__from_raw_storage(scope_raw))
                            .insert(Step {
                                container,
                                offset,
                                cost: 0,
                            })?;
                    d.relate::<Inner>(second, target)?;
                    out.steps.try_push(second)?;
                }
                AssemblyOp::SeedThreeStepChain { outer, middle } => {
                    let container = d.insert(Container { size: 1 })?;
                    let root = d.insert(Root { container })?;
                    let first = d.insert(Step {
                        container,
                        offset: outer,
                        cost: 0,
                    })?;
                    let inner = d.insert(Container { size: 2 })?;
                    d.relate::<Inner>(first, inner)?;
                    let second = d.insert(Step {
                        container: inner,
                        offset: middle,
                        cost: 0,
                    })?;
                    let last = d.insert(Container { size: 3 })?;
                    d.relate::<Inner>(second, last)?;
                    d.insert(Step {
                        container: last,
                        offset: 4,
                        cost: 0,
                    })?;
                    out.roots.try_push(root)?;
                    out.steps.try_extend([first, second])?;
                }
                AssemblyOp::SeedOverrideRoots {
                    private_raw,
                    public_raw,
                } => {
                    let private = ScopeKey::__from_raw_storage(private_raw);
                    let public = ScopeKey::__from_raw_storage(public_raw);
                    let container = d.insert(Container { size: 1 })?;
                    let left = d.insert(Root { container })?;
                    let right = d.insert(Root { container })?;
                    let first = d.insert(Step {
                        container,
                        offset: 2,
                        cost: 0,
                    })?;
                    let shared = d.insert(Container { size: 2 })?;
                    d.relate::<Inner>(first, shared)?;
                    d.insert(Step {
                        container: shared,
                        offset: 5,
                        cost: 0,
                    })?;
                    let replacement = d.in_scope(private).insert(Container { size: 3 })?;
                    d.in_scope(public).insert(Step {
                        container: replacement,
                        offset: 8,
                        cost: 0,
                    })?;
                    out.roots.try_extend([left, right])?;
                    out.containers.try_push(replacement)?;
                    out.steps.try_push(first)?;
                }
                AssemblyOp::InsertOverride {
                    root,
                    member,
                    substitute,
                } => {
                    out.overrides.try_push(d.insert(Override {
                        root,
                        member,
                        substitute,
                    })?)?;
                }
                AssemblyOp::SetOverrideSubstitute { change, substitute } => {
                    d.set(change, Override::SUBSTITUTE, substitute)?;
                }
                AssemblyOp::SeedSuppliedRoot { private_raw } => {
                    let private = ScopeKey::__from_raw_storage(private_raw);
                    let container = d.insert(Container { size: 1 })?;
                    let root = d.insert(Root { container })?;
                    let first = d.insert(Step {
                        container,
                        offset: 2,
                        cost: 0,
                    })?;
                    let source = d.in_scope(private).insert(Container { size: 3 })?;
                    let supplier = d.in_scope(private).insert(Step {
                        container: source,
                        offset: 5,
                        cost: 0,
                    })?;
                    d.relate::<Supply>(first, supplier)?;
                    out.roots.try_push(root)?;
                    out.steps.try_push(supplier)?;
                }
                AssemblyOp::SeedLeanCoverage {
                    hit,
                    blocked,
                    refused,
                } => {
                    let container = d.insert(Container { size: 1 })?;
                    let root = d.insert(Root { container })?;
                    if hit == 1 {
                        d.insert(Step {
                            container,
                            offset: 42,
                            cost: 0,
                        })?;
                    }
                    let first = d.insert(Step {
                        container,
                        offset: if refused == 1 || blocked == 1 { -1 } else { 3 },
                        cost: 0,
                    })?;
                    if blocked == 1 {
                        let child = d.insert(Container { size: 2 })?;
                        d.relate::<Inner>(first, child)?;
                        d.insert(Step {
                            container: child,
                            offset: 1,
                            cost: 0,
                        })?;
                    }
                    out.roots.try_push(root)?;
                }
                AssemblyOp::SeedVisibleAndHiddenSteps { private_raw } => {
                    let private = ScopeKey::__from_raw_storage(private_raw);
                    let container = d.insert(Container { size: 2 })?;
                    out.roots.try_push(d.insert(Root { container })?)?;
                    out.steps.try_push(d.insert(Step {
                        container,
                        offset: 1,
                        cost: 0,
                    })?)?;
                    out.steps.try_push(d.in_scope(private).insert(Step {
                        container,
                        offset: 3,
                        cost: 0,
                    })?)?;
                }
                AssemblyOp::InsertContainer { size } => {
                    out.containers.try_push(d.insert(Container { size })?)?;
                }
                AssemblyOp::DeleteStep { step } => d.delete(step)?,
                AssemblyOp::SeedTwoPartitions => {
                    let a = d.insert(Container { size: 1 })?;
                    let b = d.insert(Container { size: 1 })?;
                    d.insert(Root { container: b })?;
                    out.roots.try_push(d.insert(Root { container: a })?)?;
                    out.steps.try_push(d.insert(Step {
                        container: a,
                        offset: 1,
                        cost: 0,
                    })?)?;
                    out.steps.try_push(d.insert(Step {
                        container: b,
                        offset: 2,
                        cost: 0,
                    })?)?;
                }
                AssemblyOp::SeedSixtyFourChain => {
                    let mut container = d.insert(Container { size: 1 })?;
                    let root = d.insert(Root { container })?;
                    let warehouse = d.insert(Container { size: 1 })?;
                    let supplier = d.insert(Step {
                        container: warehouse,
                        offset: 2,
                        cost: 0,
                    })?;
                    for _ in 1..64 {
                        let member = d.insert(Step {
                            container,
                            offset: 1,
                            cost: 0,
                        })?;
                        let next = d.insert(Container { size: 1 })?;
                        d.relate::<Inner>(member, next)?;
                        container = next;
                    }
                    let local = d.insert(Step {
                        container,
                        offset: 1,
                        cost: 0,
                    })?;
                    d.relate::<Supply>(local, supplier)?;
                    out.roots.try_push(root)?;
                    out.steps.try_extend([supplier, local])?;
                }
            }
        }
        Ok(out)
    }
}

worth_program! {
    pub struct Assembly;
    name: "assembly.program",


    declare: [Members, Overrides,ProjectedAreas, Container, Root, Step, Override, PlacedPath, Edit, PlacePaths, tiles::Missing, tiles::HiddenLines, causal::Placed, Inner, Supply],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub(in crate::suite) fn area(position: i64) -> SpatialBox<3> {
    SpatialBox::new([position as f64; 3], [position as f64; 3]).unwrap()
}

fn open(disk: &RamDisk, count: Arc<AtomicUsize>) -> Home<Assembly> {
    open_with(disk, config(), count)
}

/// The assembly home under `config`, counting the paths it places.
pub(in crate::suite) fn open_with(
    disk: &RamDisk,
    config: HomeConfig,
    count: Arc<AtomicUsize>,
) -> Home<Assembly> {
    let home = placing(disk, config, count);
    let home = causal::counting(tiles::drawing(home, Arc::default()));
    home.open().unwrap().0
}

/// The same before its recipes are installed.
fn placing(disk: &RamDisk, config: HomeConfig, count: Arc<AtomicUsize>) -> HomeBuilder<Assembly> {
    with_paths(
        worth_query_open::HomeBuilder::<Assembly>::new(RamMedia::new(disk), config),
        count,
    )
}

fn with_paths(builder: HomeBuilder<Assembly>, count: Arc<AtomicUsize>) -> HomeBuilder<Assembly> {
    builder.bind_path_producer::<PlacePaths>(move |reads, at| {
        count.fetch_add(1, Ordering::Relaxed);
        let offset = reads.read_field(at.step, Step::OFFSET)?;
        if offset < 0 {
            return Err(Unplaced::MissingPose.into());
        }
        let size = reads
            .linked_field::<Supply, _, _>(at.step, Step::OFFSET)?
            .unwrap_or(0);
        let pose = at.parent.map_or(0, |v| v.pose) + offset.min(100) + size;
        let below = if offset == 0 {
            Below::Stop
        } else if let Some(&change) = reads
            .probe::<Overrides>(at.root, worth_query_host::OrderedProbe::Exact(at.step))?
            .first()
        {
            let Some(substitute) = reads.read_field(change, Override::SUBSTITUTE)? else {
                return Ok(None);
            };
            Below::Substituted(substitute)
        } else {
            Below::Declared
        };
        Ok(Some(Reached {
            row: PlacedPathOpen {
                pose,
                area: area(pose),
            },
            below,
        }))
    })
}

#[test]
fn gaps_survive_an_empty_probe_and_cold_reopen() {
    let disk = RamDisk::new();
    let count = Arc::new(AtomicUsize::new(0));
    let home = open(&disk, count.clone());
    let who = principal(&home, "builder", EDITOR);
    let session = home.session(who).unwrap();
    let root = session
        .act(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![AssemblyOp::SeedChainOffsets {
                offsets: vec![2, -1, 3, 4, 5],
            }])
            .unwrap(),
        })
        .unwrap()
        .roots[0];
    assert_eq!(count.load(Ordering::Relaxed), 2);
    let check = |home: &Home<Assembly>| {
        let pin = home.session(who).unwrap().pin().unwrap();
        let page = |at| pin.settled::<ProjectedAreas>((root, area(at))).unwrap();
        let (hits, gaps) = page(42).into_parts();
        assert!(hits.is_empty());
        assert_eq!(gaps.len(), 4);
        assert_eq!(
            gaps[0].refusal::<PlacePaths>().unwrap(),
            Some(Unplaced::MissingPose)
        );
        assert!(gaps[1..]
            .iter()
            .all(|g| g.reason == UndecidedReason::Ancestor));
        let (hits, found) = page(2).into_parts();
        assert_eq!(gaps, found);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].1.decode().unwrap().pose, 2);
        assert_eq!(hits[0].0.id().table(), PlacedPath::SETTLED.layout().table());
        assert!(page(42).complete().is_err());
    };
    check(&home);
    drop(session);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    count.store(0, Ordering::Relaxed);
    let home = open(&disk, count.clone());
    check(&home);
    assert_eq!(count.load(Ordering::Relaxed), 0);
}

worth_program! {
    pub struct Pathless;
    name: "assembly.program",

    declare: [Members,Overrides, Container, Root, Step, Override, Edit, Inner, Supply],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn adding_a_required_path_to_an_existing_home_preserves_every_file() {
    use crate::suite::directory_open::{image, in_directory};

    use worth_query_open::DirectoryMode;
    in_directory("path-declarations", |path| {
        let (home, _) = worth_query_open::HomeBuilder::<Pathless>::directory(
            path,
            DirectoryMode::CreateOnly,
            config(),
        )
        .open()
        .unwrap();
        let who = principal(&home, "editor", EDITOR);
        home.session(who)
            .unwrap()
            .act(Edit {
                ops: worth_query_decl::BoundedVec::new(vec![AssemblyOp::SeedSimpleRoot {
                    size: 2,
                }])
                .unwrap(),
            })
            .unwrap();
        home.close().unwrap();
        drop(home);
        let before = image(path);
        let home = worth_query_open::HomeBuilder::<Assembly>::directory(
            path,
            DirectoryMode::ExistingOnly,
            config(),
        )
        .bind_path_producer::<PlacePaths>(|_, _| panic!("incompatible declaration executed"));
        let opened = causal::counting(tiles::drawing(home, Arc::default())).open();
        assert!(
            matches!(opened, Err(ref __e) if __e.code() == "REL_SCHEMA" && __e.to_string().contains("incompatible index or derived declarations"))
        );
        assert_eq!(before, image(path));
    });
}

#[test]
fn cycle_and_depth_limit_are_local_gaps() {
    let home = open(&RamDisk::new(), Arc::default());
    let who = principal(&home, "editor", EDITOR);
    let session = home.session(who).unwrap();
    for (length, reason) in [(2, UndecidedReason::Cycle), (65, UndecidedReason::TooDeep)] {
        let root = session
            .act(Edit {
                ops: worth_query_decl::BoundedVec::new(vec![AssemblyOp::SeedLoop { length }])
                    .unwrap(),
            })
            .unwrap()
            .roots[0];
        let probe = (root, area(1));
        let (hits, gaps) = session
            .pin()
            .unwrap()
            .settled::<ProjectedAreas>(probe)
            .unwrap()
            .into_parts();
        assert_eq!(hits.len(), 1);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].reason, reason);
    }
}

#[test]
fn live_empty_window_wakes_when_only_coverage_changes() {
    use worth_query_host::{Frame, Pace};
    let home = open(&RamDisk::new(), Arc::default());
    let who = principal(&home, "editor", EDITOR);
    let session = home.session(who).unwrap();
    let seeded = session
        .act(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![AssemblyOp::SeedRootWithSteps {
                size: 1,
                offsets: vec![1],
            }])
            .unwrap(),
        })
        .unwrap();
    let (root, step) = (seeded.roots[0], seeded.steps[0]);
    let probe = (root, area(42));
    let mut live = session
        .live_settled::<ProjectedAreas>(probe, Pace::immediate())
        .unwrap();
    let Frame::Reset(page) = live.poll().unwrap() else {
        panic!("missing first page")
    };
    assert!(page.complete().unwrap().is_empty());
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    live.notifications()
        .on_dirty(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
    session
        .act(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![AssemblyOp::SetStepOffset {
                step,
                offset: -1,
            }])
            .unwrap(),
        })
        .unwrap();
    assert!(wakes.load(Ordering::Relaxed) > 0);
    let Frame::Delta(delta) = live.poll().unwrap() else {
        panic!("missing coverage change")
    };
    assert!(delta.changed.is_empty() && delta.removed.is_empty());
    assert_eq!(delta.gaps.len(), 1);
    assert!(matches!(live.poll().unwrap(), Frame::Quiet));
}
