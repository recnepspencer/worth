use super::*;
use std::collections::BTreeSet;
use worth_query_host::Error;
use worth_query_ops::OpsReadExt;

#[derive(WorthEntity)]
#[worth(name = "assembly.configured")]
pub struct Configured {
    #[worth(weak_ref = "expansion root")]
    pub container: EntityRef<Container>,
    #[worth(merge = "additive_set")]
    pub offsets: BTreeSet<i64>,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "assembly.configure_op")]
#[repr(u8)]
pub enum ConfigureOp {
    Seed = 1,
    SetOffsets {
        root: EntityRef<Configured>,
        offsets: Vec<i64>,
    } = 2,
}

#[derive(WorthAction)]
#[worth(name = "assembly.configure", writes(Container, Configured, Step))]
pub struct Configure {
    pub op: ConfigureOp,
}

impl<P: ProgramScope> worth_query_host::InstalledAction<P> for Configure
where
    P: Declares<Entity, Container> + Declares<Entity, Configured> + Declares<Entity, Step>,
{
    type Output = Option<EntityRef<Configured>>;
    type Refusal = Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, P, Self>,
        input: Self,
        _: &P::Resources,
    ) -> Result<Self::Output, Self::Refusal> {
        match input.op {
            ConfigureOp::Seed => {
                let container = d.insert(Container { size: 1 })?;
                d.insert(Step {
                    container,
                    offset: 0,
                    cost: 0,
                })?;
                Ok(Some(d.insert(Configured {
                    container,
                    offsets: BTreeSet::new(),
                })?))
            }
            ConfigureOp::SetOffsets { root, offsets } => {
                d.set(root, Configured::OFFSETS, offsets.into_iter().collect())?;
                Ok(None)
            }
        }
    }
}

// Keep the stored names and all inputs identical across the three programs.
macro_rules! installation {
    ($module:ident, $producer:literal, $row:literal) => {
        mod $module {
            use super::*;
            #[derive(WorthSettledRow)]
            #[worth(name = "assembly.position", version = $row, key(root), witnessed_by(path))]
            pub struct Position {
                pub root: EntityRef<Configured>,
                pub area: SpatialBox<3>,
            }
            #[derive(WorthIndex)]
            #[worth(name = "assembly.positions", on = Position, spatial(root; area))]
            pub struct Positions;

            #[derive(WorthPathProducer)]
            #[worth(name = "assembly.positioning", version = $producer, root = Configured,
                                start = Configured::CONTAINER, inward = Inner, steps = Members,
                                row = Position, max_depth = 64, reads(Configured::OFFSETS))]
            pub struct Positioning;

            worth_program! {
                pub struct Program;
                name: "assembly.configured_program",



    declare: [Members, Positions, Container, Configured, Step, Position, Configure, Positioning, Inner],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
            }
            pub fn install(disk: &RamDisk, runs: Arc<AtomicUsize>) -> Result<Home<Program>, Error> {
                worth_query_open::HomeBuilder::<Program>::new(RamMedia::new(disk), config())
                    .bind_path_producer::<Positioning>(move |reads, at| {
                        runs.fetch_add(1, Ordering::Relaxed);
                        let offsets = reads.read_field(at.root, Configured::OFFSETS)?;
                        Ok(Some(Reached {
                            row: PositionOpen {
                                area: area(offsets.iter().sum()),
                            },
                            below: Below::Stop,
                        }))
                    })
                    .open()
                    .map(|(home, _)| home)
            }
        }
    };
}
installation!(original, 1, 1);
installation!(changed_producer, 2, 1);
installation!(changed_row, 1, 2);

fn seed(disk: &RamDisk) -> (Home<original::Program>, EntityRef<Configured>) {
    let home = original::install(disk, Arc::default()).unwrap();
    let who = principal(&home, "editor", EDITOR);
    let root = home
        .session(who)
        .unwrap()
        .act(Run::fresh(Configure {
            op: ConfigureOp::Seed,
        }))
        .unwrap()
        .executed()
        .unwrap()
        .0
        .unwrap();
    (home, root)
}

fn position(
    home: &Home<original::Program>,
    root: EntityRef<Configured>,
    expected: i64,
) -> EntityId {
    let s = home.session(principal(home, "editor", EDITOR)).unwrap();
    let hits = s
        .pin()
        .unwrap()
        .settled::<original::Positions>((root, area(expected)))
        .unwrap()
        .complete()
        .unwrap();
    let [hit] = hits.as_slice() else {
        panic!("expected one settled position")
    };
    hit.0.id()
}

#[test]
fn path_fields_rebuild_empty_and_multi_member_additive_sets() {
    let (home, root) = seed(&RamDisk::new());
    let id = position(&home, root, 0);
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    for (members, expected) in [
        (vec![2, 5], 7),
        (vec![2, 5, 9], 16),
        (vec![2, 9], 11),
        (vec![], 0),
    ] {
        s.act(Run::fresh(Configure {
            op: ConfigureOp::SetOffsets {
                root,
                offsets: members,
            },
        }))
        .unwrap()
        .executed()
        .unwrap();
        assert_eq!(position(&home, root, expected), id);
    }
}

#[test]
fn unchanged_versions_reopen_the_same_position_without_execution() {
    let disk = RamDisk::new();
    let (home, root) = seed(&disk);
    let id = position(&home, root, 0);
    home.close().unwrap();
    drop(home);
    let runs = Arc::new(AtomicUsize::new(0));
    let reopened = original::install(&disk, runs.clone()).unwrap();
    assert_eq!(position(&reopened, root, 0), id);
    assert_eq!(runs.load(Ordering::Relaxed), 0);
}

fn refuses_changed_version<P: worth_query_decl::lowering::ProgramScope>(
    install: impl Fn(&RamDisk, Arc<AtomicUsize>) -> Result<Home<P>, Error>,
) {
    let disk = RamDisk::new();
    let (home, _) = seed(&disk);
    home.close().unwrap();
    drop(home);
    let runs = Arc::new(AtomicUsize::new(0));
    assert!(
        matches!(install(&disk, runs.clone()).map_err(worth_query_runtime::error_into_inner), Err(worth_query_runtime::ErrorInner::Relational(inner))
        if matches!(*inner, worth_relational::Error::Schema("incompatible index or derived declarations")))
    );
    assert_eq!(runs.load(Ordering::Relaxed), 0);
}

#[test]
fn changed_path_producer_version_refuses_reopen() {
    refuses_changed_version(changed_producer::install);
}

#[test]
fn changed_settled_row_version_refuses_reopen() {
    refuses_changed_version(changed_row::install);
}
