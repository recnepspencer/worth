use worth_query_decl::Value;
use worth_query_ops::{OpsReadExt, OpsSessionExt};
mod causal;
mod changes;
mod labels;
mod live_windows;
mod tiles;
mod versions;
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

#[derive(WorthManagedIndex)]
#[worth(name="assembly.overrides", on=Override, ordered(member))]
pub struct Overrides;

#[derive(WorthManagedIndex)]
#[worth(name = "assembly.members", on = Step, ordered(container))]
pub struct Members;

#[derive(WorthSettledRow)]
#[worth(name = "assembly.placed_path", key(root), witnessed_by(path))]
pub struct PlacedPath {
    pub root: EntityRef<Root>,
    pub pose: i64,
    pub area: SpatialBox<3>,
}

#[derive(WorthMultikeyIndex)]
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
use worth_query_host::{Home, Run};
use worth_query_open::{Below, HomeBuilder, HomeConfig, RamDisk, RamMedia, Reached};
use worth_query_ops::UndecidedReason;

#[derive(WorthAction)]
#[worth(
    name = "assembly.edit",
    writes(Container, Root, Step, Inner, Supply, Override)
)]
pub struct Edit {}

worth_program! {
    pub struct Assembly;
    name: "assembly.program", entities: [Container, Root, Step, Override], relations: [Inner, Supply],
    indexes: [Members, Overrides,ProjectedAreas], settled: [PlacedPath], path_producers: [PlacePaths], recipes: [tiles::Missing, tiles::HiddenLines, causal::Placed],
    actions:[Edit],authorization: BranchAuthorization::all_from(RebacPolicy::new()),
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
            .probe::<Overrides>(at.root, &IndexProbe::Exact(Value::Entity(at.step.id())))?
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
    let (root, _) = session
        .act(Run::fresh(who, Edit {}), |draft, _| {
            let mut container = draft.insert(Container { size: 0 })?;
            let root = draft.insert(Root { container })?;
            for offset in [2, -1, 3, 4, 5] {
                let step = draft.insert(Step {
                    container,
                    offset,
                    cost: 0,
                })?;
                container = draft.insert(Container { size: 1 })?;
                draft.relate::<Inner>(step, container)?;
            }
            Ok(root)
        })
        .unwrap()
        .executed()
        .unwrap();
    assert_eq!(count.load(Ordering::Relaxed), 2);
    let check = |home: &Home<Assembly>| {
        let pin = home.session(who).unwrap().pin().unwrap();
        let page = |at| {
            pin.settled::<ProjectedAreas>(&IndexProbe::overlapping_in(root, area(at)).unwrap())
                .unwrap()
        };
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
    name: "assembly.program", entities: [Container, Root, Step, Override], relations: [Inner, Supply],
    indexes: [Members,Overrides], actions:[Edit],authorization: BranchAuthorization::all_from(RebacPolicy::new()),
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
            .act(Run::fresh(who, Edit {}), |draft, _| {
                let container = draft.insert(Container { size: 2 })?;
                draft.insert(Root { container })
            })
            .unwrap()
            .executed()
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
        let (root, _) = session
            .act(Run::fresh(who, Edit {}), |draft, _| {
                let start = draft.insert(Container { size: 1 })?;
                let root = draft.insert(Root { container: start })?;
                let mut container = start;
                for depth in 1..=length {
                    let step = draft.insert(Step {
                        container,
                        offset: 1,
                        cost: 0,
                    })?;
                    container = if depth == length {
                        start
                    } else {
                        draft.insert(Container { size: 1 })?
                    };
                    draft.relate::<Inner>(step, container)?;
                }
                Ok(root)
            })
            .unwrap()
            .executed()
            .unwrap();
        let probe = IndexProbe::overlapping_in(root, area(1)).unwrap();
        let (hits, gaps) = session
            .pin()
            .unwrap()
            .settled::<ProjectedAreas>(&probe)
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
    let ((root, step), _) = session
        .act(Run::fresh(who, Edit {}), |draft, _| {
            let container = draft.insert(Container { size: 1 })?;
            Ok((
                draft.insert(Root { container })?,
                draft.insert(Step {
                    container,
                    offset: 1,
                    cost: 0,
                })?,
            ))
        })
        .unwrap()
        .executed()
        .unwrap();
    let probe = IndexProbe::overlapping_in(root, area(42)).unwrap();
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
        .act(Run::fresh(who, Edit {}), |draft, _| {
            draft.set(step, Step::OFFSET, -1)
        })
        .unwrap()
        .executed()
        .unwrap();
    assert!(wakes.load(Ordering::Relaxed) > 0);
    let Frame::Delta(delta) = live.poll().unwrap() else {
        panic!("missing coverage change")
    };
    assert!(delta.changed.is_empty() && delta.removed.is_empty());
    assert_eq!(delta.gaps.len(), 1);
    assert!(matches!(live.poll().unwrap(), Frame::Quiet));
}
