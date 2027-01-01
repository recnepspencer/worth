//! One assembly from ranked stock to a watched bill of materials.
use super::faces::FaceKey;
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_query_host::{Answer, Followed, Live, PairQuery, Reads, Whole};
use worth_query_open::{HomeBuilder, ProducerReads, RowSet, Unproduced};
use worth_query_ops::OpsHome;

#[worth_query_decl::entity(name = "bore.assembly")]
pub struct Assembly {
    pub number: u64,
}

#[worth_query_decl::entity(name = "bore.part")]
pub struct Part {
    #[worth(weak_ref = "parts can outlive their assembly")]
    pub assembly: EntityRef<Assembly>,
    pub bounds: SpatialBox<3>,
    pub stock: i64,
    pub bolt: bool,
}

#[derive(WorthEntity)]
#[worth(name="bore.feature", disclosed_with=Part)]
pub struct Feature {
    pub part: EntityRef<Part>,
    pub position: u64,
    #[worth(weak_ref = "a suppressed feature leaves the later ones standing")]
    pub previous: Option<EntityRef<Feature>>,
    pub depth: i64,
    pub mode: Mode,
}

#[derive(Clone, Copy, WorthBinaryValue)]
#[worth(name = "bore.mode")]
#[repr(u8)]
pub enum Mode {
    Stock = 1,
    Split = 2,
    Halves = 3,
    Merge = 4,
    Joined = 5,
}

#[derive(WorthEntity)]
#[worth(name="bore.face",disclosed_with=Part,via=part,emitted,key(FaceKey))]
pub struct Face {
    pub part: EntityRef<Part>,
    pub number: u64,
    #[worth(public_projection)]
    pub depth: i64,
}

#[worth_query_decl::listing(name="bore.scene",from=Face,public,order_by(number))]
pub struct Scene;

#[worth_query_host::settle(name="bore.build",rank=Feature::POSITION,owner=Feature::PART,
    uses_earlier(Build),reads(Feature::{POSITION,PREVIOUS,DEPTH,MODE}),emits(Face))]
pub fn build(
    r: &mut ProducerReads<'_, Build>,
    step: EntityRef<Feature>,
    rows: &mut RowSet<Build>,
) -> Result<i64, Unproduced> {
    let prior = match r.read_field(step, Feature::PREVIOUS)? {
        Some(prev) => r.earlier().output::<Build>(prev)?.unwrap_or_default(),
        None => 0,
    };
    let depth = prior + r.read_field(step, Feature::DEPTH)?;
    let n = r.read_field(step, Feature::POSITION)? * 10;
    let mut face = |number| rows.put(FaceKey(number), NewFace { number, depth });
    match r.read_field(step, Feature::MODE)? {
        Mode::Stock => {
            face(n)?;
        }
        Mode::Split => {
            face(n + 1)?.split_from(FaceKey(n))?;
            face(n + 2)?.split_from(FaceKey(n))?;
        }
        Mode::Halves => {
            face(n + 1)?;
            face(n + 2)?;
        }
        Mode::Merge => {
            let donors = [FaceKey(n + 1), FaceKey(n + 2)];
            face(n + 3)?.merged_from(&donors[..])?;
        }
        Mode::Joined => {
            face(n + 3)?;
        }
    }
    Ok(depth)
}

#[derive(WorthEntity)]
#[worth(name="bore.mate", disclosed_with=Assembly, via=assembly)]
pub struct Mate {
    pub assembly: EntityRef<Assembly>,
    #[worth(fk(name="bore.mates",cross_context,on_delete=block,target_ability=Read))]
    pub part: EntityRef<Part>,
    #[worth(follows,within=part)]
    pub anchor: FollowRef<Face>,
}

#[worth_query_decl::entity(name="bore.hole",disclosed_with=Part)]
pub struct Hole {
    pub part: EntityRef<Part>,
    #[worth(follows)]
    pub anchor: FollowRef<Face>,
    pub diameter: i64,
}

#[worth_query_host::read(program = Design, name = "bore.anchor")]
pub fn selected_face(r: &Reads, hole: EntityRef<Hole>) -> Answer<Followed<EntityRef<Face>>> {
    r.at(hole).anchor_followed()
}

#[derive(WorthEntity)]
#[worth(name="bore.cut",disclosed_with=Part,via=part,emitted,key(FaceKey))]
pub struct Cut {
    pub part: EntityRef<Part>,
    pub removed: i64,
    pub minutes: i64,
}

#[worth_query_host::settle(name="bore.drill",reads(Hole::{ANCHOR,DIAMETER},Face::DEPTH),emits(Cut))]
pub fn drill(
    r: &mut ProducerReads<'_, Drill>,
    hole: EntityRef<Hole>,
    rows: &mut RowSet<Drill>,
) -> Result<i64, Unproduced> {
    let Followed::Live(face) = r.followed(hole, Hole::ANCHOR)? else {
        return Ok(0);
    };
    let depth = r.read_field(face, Face::DEPTH)?;
    let diameter = r.read_field(hole, Hole::DIAMETER)?;
    rows.put(
        FaceKey(hole.id().slot()),
        NewCut {
            removed: depth * diameter * diameter,
            minutes: depth * 2,
        },
    )?;
    Ok(depth)
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "bore.reason")]
pub enum Reason {
    #[worth(say = "tool reach exceeded")]
    TooDeep,
    #[worth(say = "choose a drilling face")]
    MissingFace,
}

#[worth_query_host::settle(name="bore.removed",totals(Cut::REMOVED by owner),summary=ExactSum<i64>)]
pub struct Removed;
#[worth_query_host::settle(name="bore.minutes",totals(Cut::MINUTES by owner),summary=ExactSum<i64>)]
pub struct Minutes;

#[derive(WorthEntity)]
#[worth(name="bore.line",disclosed_with=Part,via=part,emitted,key(FaceKey))]
pub struct Line {
    pub part: EntityRef<Part>,
    #[worth(weak_ref = "a billed part can outlive its assembly")]
    pub assembly: EntityRef<Assembly>,
    pub mass: i64,
}

#[worth_query_host::settle(name="bore.bom",totals(Line::MASS by assembly),summary=ExactSum<i64>)]
pub struct Bom;

#[worth_query_host::settle(name="bore.weigh",reads(Part::{STOCK,ASSEMBLY}),reductions(Removed),emits(Line))]
pub fn weigh(
    r: &mut ProducerReads<'_, Weigh>,
    part: EntityRef<Part>,
    rows: &mut RowSet<Weigh>,
) -> Result<i64, Unproduced> {
    let assembly = r.read_field(part, Part::ASSEMBLY)?;
    let mass = r.read_field(part, Part::STOCK)?
        - r.read_reduction::<Removed>(part)?.total().unwrap().1 as i64;
    rows.put(FaceKey(0), NewLine { assembly, mass })?;
    Ok(mass)
}

#[derive(WorthEntity)]
#[worth(name="bore.solid",disclosed_with=Part,via=part,emitted,key(FaceKey))]
pub struct Solid {
    pub part: EntityRef<Part>,
    pub bounds: SpatialBox<3>,
    pub bolt: bool,
    pub drilled: bool,
}
#[derive(WorthIndex)]
#[worth(name="bore.boxes",on=Solid,spatial(bounds))]
pub struct Boxes;

#[worth_query_host::settle(name="bore.place",reads(Part::{BOUNDS,BOLT}),reductions(Removed),emits(Solid))]
pub fn place(
    r: &mut ProducerReads<'_, Place>,
    part: EntityRef<Part>,
    rows: &mut RowSet<Place>,
) -> Result<bool, Unproduced> {
    let drilled = r.read_reduction::<Removed>(part)?.total().unwrap().1 > 0;
    rows.put(
        FaceKey(0),
        NewSolid {
            bounds: r.read_field(part, Part::BOUNDS)?,
            bolt: r.read_field(part, Part::BOLT)?,
            drilled,
        },
    )?;
    Ok(drilled)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "bore.fit_state")]
#[repr(u8)]
pub enum FitState {
    Clash = 1,
    Clear = 2,
}

#[derive(WorthSettledRow)]
#[worth(name = "bore.fit", key(left, right), witnessed_by(left, right))]
pub struct Fit {
    pub left: EntityRef<Solid>,
    pub right: EntityRef<Solid>,
    pub state: FitState,
}

#[worth_query_decl::part(
    entities(Assembly, Part, Feature, Face, Mate, Hole, Cut, Line, Solid, Fit),
    indexes(Boxes),
    queries(Scene),
    questions(SelectedFace),
    reductions(Removed, Minutes, Bom),
    producers(Build, Drill, Place, Weigh),
    actions(Stock, Stack, Constrain, AddHole, Rebuild, Repair, MovePart, Inventory)
)]
impl Machining {
    #[settle(name = "bore.mated", reads(Mate::ANCHOR))]
    pub fn mated(
        r: &mut ProducerReads<'_, Mated>,
        mate: EntityRef<Mate>,
    ) -> Result<bool, Unproduced> {
        Ok(matches!(r.followed(mate, Mate::ANCHOR)?, Followed::Live(_)))
    }

    #[settle(name="bore.clearance",pairs(left=Boxes,right=Boxes,row=Fit,pad=0.25),reads(Solid::{BOLT,DRILLED}))]
    pub fn clearance(
        r: &mut ProducerReads<'_, Clearance>,
        left: EntityRef<Solid>,
        right: EntityRef<Solid>,
    ) -> Result<Option<FitOpen>, Unproduced> {
        let different = r.read_field(left, Solid::BOLT)? != r.read_field(right, Solid::BOLT)?;
        let drilled = r.read_field(left, Solid::DRILLED)? || r.read_field(right, Solid::DRILLED)?;
        Ok(Some(FitOpen {
            state: if different && drilled {
                FitState::Clear
            } else {
                FitState::Clash
            },
        }))
    }

    #[settle(name = "bore.dfm", reads(Hole::DIAMETER), uses(Drill))]
    pub fn dfm(
        r: &mut ProducerReads<'_, Dfm>,
        hole: EntityRef<Hole>,
    ) -> Result<Verdict<i64, Reason>, Unproduced<Reason>> {
        let depth = r.output::<Drill>(hole)?.unwrap_or_default();
        Ok(if depth == 0 {
            Verdict::Undecided(Reason::MissingFace)
        } else if depth > 5 * r.read_field(hole, Hole::DIAMETER)? {
            Verdict::Refuted(Reason::TooDeep)
        } else {
            Verdict::Proved(depth)
        })
    }
}

#[worth_query_host::action(name = "bore.stock", writes(Assembly, Part))]
pub fn stock(
    d: &mut Draft<'_, Design, Stock>,
    distant: u32,
) -> Result<
    (
        EntityRef<Assembly>,
        EntityRef<Part>,
        EntityRef<Part>,
        EntityRef<Part>,
    ),
    Error,
> {
    let assembly = d.in_scope(SUPPLIER_A).insert(Assembly { number: 1 })?;
    let mut part = |scope, x, stock, bolt| {
        d.in_scope(scope).insert(Part {
            assembly,
            stock,
            bolt,
            bounds: cube(x, 0., 0., 2.),
        })
    };
    let plate = part(SUPPLIER_B, 0., 100, false)?;
    let bolt = part(SUPPLIER_C, 1., 5, true)?;
    let far = part(SUPPLIER_D, 200., 50, false)?;
    part(SUPPLIER_D, 201., 5, true)?;
    for i in 2..distant {
        part(SUPPLIER_D, 200. + 10. * f64::from(i), 50, false)?;
    }
    Ok((assembly, plate, bolt, far))
}

#[worth_query_host::action(name = "bore.stack", writes(Feature))]
pub fn stack(
    d: &mut Draft<'_, Design, Stack>,
    part: EntityRef<Part>,
) -> Result<EntityRef<Feature>, Error> {
    let first = d.insert(Feature {
        part,
        position: 1,
        depth: 3,
        previous: None,
        mode: Mode::Stock,
    })?;
    d.insert(Feature {
        part,
        position: 2,
        depth: 2,
        previous: Some(first),
        mode: Mode::Stock,
    })
}

#[worth_query_host::action(name = "bore.constrain", writes(Mate))]
pub fn constrain(
    d: &mut Draft<'_, Design, Constrain>,
    assembly: EntityRef<Assembly>,
    part: EntityRef<Part>,
    anchor: FollowRef<Face>,
) -> Result<EntityRef<Mate>, Error> {
    d.insert(Mate {
        assembly,
        part,
        anchor,
    })
}
#[worth_query_host::action(name = "bore.add", writes(Hole))]
pub fn add_hole(
    d: &mut Draft<'_, Design, AddHole>,
    part: EntityRef<Part>,
    anchor: FollowRef<Face>,
) -> Result<EntityRef<Hole>, Error> {
    d.insert(Hole {
        part,
        anchor,
        diameter: 2,
    })
}
#[worth_query_host::action(name = "bore.rebuild", writes(Feature::MODE, Feature::DEPTH))]
pub fn rebuild(
    d: &mut Draft<'_, Design, Rebuild>,
    step: EntityRef<Feature>,
    mode: Mode,
    depth: i64,
) -> Result<(), Error> {
    d.set(step, Feature::MODE, mode)?;
    d.set(step, Feature::DEPTH, depth)
}
#[worth_query_host::action(name = "bore.repair", writes(Mate::ANCHOR, Hole::ANCHOR))]
pub fn repair(
    d: &mut Draft<'_, Design, Repair>,
    hole: EntityRef<Hole>,
    mate: EntityRef<Mate>,
    face: EntityRef<Face>,
) -> Result<(), Error> {
    d.repair(hole, Hole::ANCHOR, face)?;
    d.repair(mate, Mate::ANCHOR, face)
}
#[worth_query_host::action(name = "bore.move", writes(Part::BOUNDS))]
pub fn move_part(
    d: &mut Draft<'_, Design, MovePart>,
    part: EntityRef<Part>,
    bounds: SpatialBox<3>,
) -> Result<(), Error> {
    d.set(part, Part::BOUNDS, bounds)
}

#[worth_query_host::action(name = "bore.inventory", writes(Assembly))]
pub fn inventory(d: &mut Draft<'_, Design, Inventory>) -> Result<(), Error> {
    let number = d.query(Scene)?.rows().len() as u64;
    d.in_scope(SUPPLIER_A).insert(Assembly { number })?;
    Ok(())
}

worth_program! {
    pub struct Design;
    name:"bore.program",
    parts:[Machining],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Design> {
    let config = HomeConfig::new(
        HomeId::from_bytes([52; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(10_000))),
        CursorKey::new([53; 32]),
    )
    .birth_key(super::super::paired_key());
    HomeBuilder::<Design>::new(RamMedia::new(disk), config)
        .bind_footprint(Feature::PART, 1, |part| {
            worth_query_open::Footprint::Keys(vec![part.id().slot()])
        })
        .open()
        .unwrap()
        .0
}

fn runs<W: WorthProducer>(stats: &worth_query_ops::Diagnostics, subject: Option<EntityId>) -> u64 {
    stats
        .settlement_stats::<W>(subject)
        .unwrap()
        .settlement
        .executions
}

#[test]
fn add_a_hole_in_an_assembly() {
    let disk = RamDisk::new();
    let (id, hole, merged, assembly) = {
        let home = open(&disk);
        let (id, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
        let (_, vendor) = grant_user(&home, "vendor", &[Ability::Read], &[SUPPLIER_A]);
        let (assembly, plate, bolt, far) = user.act(Stock { distant: 2 }).unwrap();
        let step = user.act(Stack { part: plate }).unwrap();
        let remote = user.act(Stack { part: far }).unwrap();
        let faces = || {
            user.pin()
                .unwrap()
                .query(Scene)
                .unwrap()
                .rows()
                .iter()
                .filter(|r| r.decode().unwrap().part == plate)
                .map(|r| r.id().unwrap())
                .collect::<Vec<_>>()
        };
        let original = faces()[1];
        let anchor = user.pin().unwrap().follow(original).unwrap();
        let mate = user
            .act(Constrain {
                assembly,
                part: plate,
                anchor,
            })
            .unwrap();
        assert!(vendor.pin().unwrap().lineage(anchor).unwrap().is_none());
        let mated = || user.pin().unwrap().output::<Mated>(mate).unwrap();
        assert_eq!(mated(), Some(true));
        let wakes = Arc::new(AtomicUsize::new(0));
        let wake = wakes.clone();
        let mut viewport = user
            .watch_sample(
                move |r, _| {
                    let probe = cube(-1., -1., -1., 6.);
                    let solids = r.probe::<Boxes>(probe)?.len();
                    let page = r.pairs::<Clearance>(PairQuery::Window {
                        probe,
                        clearance: 0.,
                    })?;
                    let pairs = page
                        .complete()
                        .map_err(|_| Error::unsupported("viewport", "incomplete"))?;
                    let clashes = pairs
                        .iter()
                        .map(|(_, fit)| fit.value(Fit::STATE).map(present))
                        .collect::<Result<Vec<_>, _>>()?;
                    let mass = match r.reduction::<Bom>(assembly)? {
                        Whole::Known(sum) => sum.total(),
                        Whole::Undisclosed => None,
                    };
                    Ok((solids, clashes, mass))
                },
                move || {
                    wake.fetch_add(1, Ordering::SeqCst);
                },
            )
            .unwrap();
        let frame = |clashes, mass| Live::Value((2, clashes, Some((4, mass))));
        assert_eq!(
            viewport.frames().unwrap().accept().unwrap(),
            frame(vec![FitState::Clash], 160)
        );
        let name_wakes = Arc::new(AtomicUsize::new(0));
        let signal = name_wakes.clone();
        let mut selection = user
            .watch_sample(
                move |r, _| {
                    Ok((
                        r.followed(mate, Mate::ANCHOR)?,
                        r.lineage(anchor)?.map(|l| l.successors.len()),
                    ))
                },
                move || {
                    signal.fetch_add(1, Ordering::SeqCst);
                },
            )
            .unwrap();
        assert_eq!(
            selection.poll().unwrap(),
            Live::Value((Followed::Live(original), Some(0)))
        );
        wakes.store(0, Ordering::SeqCst);
        name_wakes.store(0, Ordering::SeqCst);
        let move_to = |part, x| {
            user.act(MovePart {
                part,
                bounds: cube(x, 0., 0., 2.),
            })
            .unwrap()
        };
        move_to(far, 200.5);
        assert_eq!(wakes.load(Ordering::SeqCst), 0);
        assert_eq!(name_wakes.load(Ordering::SeqCst), 0);
        assert!(matches!(viewport.poll().unwrap(), Live::Pending(_)));
        move_to(bolt, 50.);
        assert_eq!(
            viewport.poll().unwrap(),
            Live::Value((1, vec![], Some((4, 160))))
        );
        move_to(bolt, 1.);
        assert_eq!(viewport.poll().unwrap(), frame(vec![FitState::Clash], 160));

        let stats = OpsHome::new(&home).diagnostics();
        let work = || {
            [
                runs::<Build>(&stats, None),
                runs::<Place>(&stats, None),
                runs::<Place>(&stats, Some(bolt.id())),
                runs::<Weigh>(&stats, None),
                runs::<Weigh>(&stats, Some(bolt.id())),
                runs::<Place>(&stats, Some(plate.id())),
                runs::<Weigh>(&stats, Some(plate.id())),
                runs::<Drill>(&stats, None),
                runs::<Dfm>(&stats, None),
                stats.pair_stats::<Clearance>().pair_evaluations,
            ]
        };
        let before = work();
        let hole = user
            .act(AddHole {
                part: plate,
                anchor,
            })
            .unwrap();
        let after = work();
        let delta: [u64; 10] = std::array::from_fn(|i| after[i] - before[i]);
        assert_eq!(delta, [0, 1, 0, 1, 0, 1, 1, 1, 1, 1]);
        assert_eq!(stats.pair_stats::<Clearance>().replayed_sibling_reads, 0);
        assert_eq!(
            viewport.frames().unwrap().accept().unwrap(),
            frame(vec![FitState::Clear], 140)
        );
        assert_eq!(
            user.pin().unwrap().read(SelectedFace { hole }).unwrap(),
            Followed::Live(original)
        );
        assert_eq!(
            user.pin().unwrap().check::<Dfm>(hole).unwrap(),
            CheckVerdict::Pass
        );
        assert_eq!(
            user.pin().unwrap().output::<Weigh>(plate).unwrap(),
            Some(80)
        );
        let Whole::Known(time) = user.pin().unwrap().reduction::<Minutes>(plate).unwrap() else {
            panic!("machining hidden")
        };
        assert_eq!(time.total(), Some((1, 10)));
        let update = |step, mode, depth| user.act(Rebuild { step, mode, depth }).unwrap();
        assert!(matches!(selection.poll().unwrap(), Live::Pending(_)));
        update(remote, Mode::Split, 2);
        assert!(matches!(selection.poll().unwrap(), Live::Pending(_)));
        update(step, Mode::Split, 2);
        assert!(vendor.pin().unwrap().lineage(anchor).unwrap().is_none());
        assert_eq!(
            vendor.pin().unwrap().followed(mate, Mate::ANCHOR).unwrap(),
            Followed::Withheld
        );
        drop(vendor);
        let children = faces();
        let mut candidates = children[1..].to_vec();
        candidates.sort();
        assert_eq!(candidates.len(), 2);
        assert_eq!(mated(), Some(false));
        let broken = Followed::Broken { candidates };
        assert_eq!(
            selection.poll().unwrap(),
            Live::Value((broken.clone(), Some(2)))
        );
        let resolved = || user.pin().unwrap().followed(hole, Hole::ANCHOR).unwrap();
        assert_eq!(resolved(), broken);
        assert_eq!(
            user.pin().unwrap().check::<Dfm>(hole).unwrap(),
            CheckVerdict::Undecided
        );
        assert_eq!(viewport.poll().unwrap(), frame(vec![FitState::Clash], 160));
        let repair = |face| user.act(Repair { mate, hole, face });
        assert!(repair(children[0]).is_err());
        assert_eq!(resolved(), broken);
        let side = user.pin().unwrap().follow(children[1]).unwrap();
        update(step, Mode::Halves, 3);
        assert_eq!(user.pin().unwrap().follow(children[1]).unwrap(), side);
        assert_eq!(
            user.pin().unwrap().lineage(side).unwrap().unwrap().parents,
            vec![anchor]
        );
        repair(children[1]).unwrap();
        assert_eq!(mated(), Some(true));
        assert_eq!(resolved(), Followed::Live(children[1]));
        assert_eq!(viewport.poll().unwrap(), frame(vec![FitState::Clear], 136));
        update(step, Mode::Merge, 3);
        let merged = faces()[1];
        let joined = user.pin().unwrap().follow(merged).unwrap();
        assert_eq!(
            user.pin()
                .unwrap()
                .lineage(joined)
                .unwrap()
                .unwrap()
                .parents
                .len(),
            2
        );
        assert_eq!(resolved(), Followed::Live(merged));
        assert_eq!(
            user.pin().unwrap().followed(mate, Mate::ANCHOR).unwrap(),
            Followed::Live(merged)
        );
        user.history().undo(&user.branch_head().unwrap()).unwrap();
        assert_eq!(resolved(), Followed::Live(children[1]));
        user.history().redo(&user.branch_head().unwrap()).unwrap();
        assert_eq!(resolved(), Followed::Live(merged));
        update(step, Mode::Joined, 4);
        assert_eq!(user.pin().unwrap().follow(merged).unwrap(), joined);
        assert_eq!(viewport.poll().unwrap(), frame(vec![FitState::Clear], 132));
        drop((selection, viewport, stats));
        OpsHome::new(&home).checkpoint().unwrap();
        drop(user);
        home.close().unwrap();
        drop(home);
        (id, hole, merged, assembly)
    };
    let cold = open(&disk);
    let pin = cold.session(id).unwrap().pin().unwrap();
    assert_eq!(
        pin.followed(hole, Hole::ANCHOR).unwrap(),
        Followed::Live(merged)
    );
    let Whole::Known(bom) = pin.reduction::<Bom>(assembly).unwrap() else {
        panic!("BOM hidden")
    };
    assert_eq!(bom.total(), Some((4, 132)));
    let stats = OpsHome::new(&cold).diagnostics();
    assert_eq!(runs::<Build>(&stats, None), 0);
    assert_eq!(runs::<Drill>(&stats, None), 0);
    assert_eq!(runs::<Weigh>(&stats, None), 0);
    assert_eq!(runs::<Place>(&stats, None), 0);
    assert_eq!(runs::<Dfm>(&stats, None), 0);
    assert_eq!(runs::<Mated>(&stats, None), 0);
    assert_eq!(stats.pair_stats::<Clearance>().pair_evaluations, 0);
}

#[test]
fn hole_commit_work_is_independent_of_distant_parts() {
    let measure = |distant| {
        let home = open(&RamDisk::new());
        let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
        let (_, plate, _, _) = user.act(Stock { distant }).unwrap();
        user.act(Stack { part: plate }).unwrap();
        let pin = user.pin().unwrap();
        let original = pin.query(Scene).unwrap().rows()[1].id().unwrap();
        let anchor = pin.follow(original).unwrap();
        let feed = OpsHome::new(&home)
            .diagnostics()
            .subscribe_transactions()
            .unwrap();
        let (_, receipt) = user
            .observe_publication(|session| {
                session.act(AddHole {
                    part: plate,
                    anchor,
                })
            })
            .unwrap();
        let event = feed.poll().unwrap().unwrap().pop().unwrap();
        assert_eq!(event.commit, receipt.unwrap().commit());
        let work = event.work.unwrap();
        assert_eq!(work.authored_writes, 1, "{work:?}");
        assert_eq!(work.global_scans, 0, "{work:?}");
        for name in [
            "bore.drill",
            "bore.weigh",
            "bore.place",
            "bore.dfm",
            "bore.clearance",
        ] {
            assert_eq!(work.producers_run.get(name), Some(&1), "{work:?}");
        }
        assert_eq!(work.executions(), 5, "{work:?}");
        assert_eq!(work.derived_rows_changed, 6, "{work:?}");
        assert!(work.rows_read > 0, "{work:?}");
        // The drilled flag changed. The overlapping boxes did not move.
        assert_eq!(work.spatial_probes, 0, "{work:?}");
        assert_eq!(work.pair_checks, 1);
        work
    };
    assert_eq!(measure(2), measure(50));
}

#[test]
fn inventory_reports_a_full_scene_scan() {
    let home = open(&RamDisk::new());
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let (_, plate, _, _) = user.act(Stock { distant: 2 }).unwrap();
    user.act(Stack { part: plate }).unwrap();
    let feed = OpsHome::new(&home)
        .diagnostics()
        .subscribe_transactions()
        .unwrap();
    user.act(Inventory {}).unwrap();
    let work = feed.poll().unwrap().unwrap().pop().unwrap().work.unwrap();
    assert_eq!(work.global_scans, 1, "{work:?}");
    assert!(work.rows_read >= 2, "{work:?}");
}
