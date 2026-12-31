//! The skid as it is built, reviewed, changed on a branch and reopened.
use worth_query_ops::{OpsReadExt, OpsSessionExt};
mod swallowed_stops;

use worth_query_host::{BranchId, Frame, Pace};

use super::*;

const EVERYONE: [usize; 4] = [INTEGRATOR, STATIONS[0], STATIONS[1], BOLTS];
const APART: Layout = Layout {
    stations: [[0, 0, 0], [20, 0, 0]],
    motor: [0, 0, 0],
    bolt: [1, 0, 0],
};

struct Skid {
    home: Home<Plant>,
    integrator: Session<Plant>,
    runs: Arc<AtomicUsize>,
    product: EntityRef<Product>,
    view: EntityRef<View>,
    stations: [EntityRef<Member>; 2],
    motor: EntityRef<Member>,
    bolt: EntityRef<Member>,
}

fn allow(home: &Home<Plant>, who: EntityId, abilities: &[Ability], target: GrantTarget) {
    let id = worth_query_host::grant_named(format!("{who:?} {target:?}").as_bytes());
    let grant = Grant::allow(id, who, Rights::of(abilities), target);
    home.govern(|tx| tx.grant(&grant)).unwrap();
}

fn enter(home: &Home<Plant>, name: &str, rows: &[Ability], companies: &[usize]) -> EntityId {
    let who = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0;
    let mut branch = vec![Ability::Enter];
    if rows.contains(&Ability::Write) {
        branch.extend([
            Ability::Write,
            Ability::Commit,
            Ability::Fork,
            Ability::Merge,
        ]);
    }
    branch.push(Ability::Read);
    allow(home, who, &branch, GrantTarget::Branch(MAIN));
    for &at in companies {
        allow(home, who, rows, GrantTarget::Scope(company(at)));
    }
    who
}

fn edit(session: &Session<Plant>, ops: Vec<PlantOp>) -> PlantOut {
    let acted = session.act(Run::fresh(Edit {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    }));
    acted.and_then(Acted::executed).unwrap().0
}

fn stand(session: &Session<Plant>, member: EntityRef<Member>, [x, y, z]: Point) {
    edit(session, vec![PlantOp::Stand { member, x, y, z }]);
}

impl Skid {
    /// A branch on which the second station stands next to the first.
    fn closer_stations(&self, layout: &Layout) -> (BranchId, Layout) {
        let session = &self.integrator;
        let fork = session.branches().create("closer stations").unwrap();
        let every = [
            Ability::Enter,
            Ability::Read,
            Ability::Write,
            Ability::Commit,
            Ability::Merge,
        ];
        allow(
            &self.home,
            session.principal(),
            &every,
            GrantTarget::Branch(fork),
        );
        session.branches().switch(fork).unwrap();
        let moved = Layout {
            stations: [[0, 0, 0], [3, 0, 0]],
            ..*layout
        };
        stand(session, self.stations[1], moved.stations[1]);
        session.branches().switch(MAIN).unwrap();
        (fork, moved)
    }

    fn build(disk: &RamDisk, layout: &Layout) -> Self {
        let runs = Arc::new(AtomicUsize::new(0));
        let home = open(disk, &runs);
        let all = [Ability::Read, Ability::Write];
        let who = enter(&home, "integrator", &all, &[0, 1, 2, 3, LIBRARY]);
        let integrator = home.session(who).unwrap();
        let built = edit(
            &integrator,
            vec![PlantOp::BuildSkid {
                s0x: layout.stations[0][0],
                s0y: layout.stations[0][1],
                s0z: layout.stations[0][2],
                s1x: layout.stations[1][0],
                s1y: layout.stations[1][1],
                s1z: layout.stations[1][2],
                mx: layout.motor[0],
                my: layout.motor[1],
                mz: layout.motor[2],
                bx: layout.bolt[0],
                by: layout.bolt[1],
                bz: layout.bolt[2],
            }],
        );
        let (product, view, stations, motor, bolt) = (
            built.product.unwrap(),
            built.view.unwrap(),
            [built.stations[0], built.stations[1]],
            built.motor.unwrap(),
            built.bolt.unwrap(),
        );
        Self {
            home,
            integrator,
            runs,
            product,
            view,
            stations,
            motor,
            bolt,
        }
    }

    fn reader(&self, name: &str, companies: &[usize]) -> Session<Plant> {
        let who = enter(&self.home, name, &[Ability::Read], companies);
        self.home.session(who).unwrap()
    }

    /// Every solid path this reader sees, and where it stands.
    fn placed(&self, pin: &PinnedSnapshot<Plant>) -> BTreeMap<SettledRef<PlacedPath>, Point> {
        let all = SpatialBox::new([-99.0; 3], [99.0; 3]).unwrap();
        let probe = (self.product, all);
        let page = pin.settled::<PlacedAreas>(probe).unwrap();
        let rows = page.complete().unwrap().into_iter();
        let rows = rows.map(|row| (row.0, row.1.decode().unwrap()));
        let solid = rows.filter(|(_, row)| row.solid);
        solid.map(|(id, row)| (id, [row.x, row.y, row.z])).collect()
    }

    fn told(&self, session: &Session<Plant>) -> Told {
        let pin = session.pin().unwrap();
        let placed = self.placed(&pin);
        let mut near = BTreeSet::new();
        for &end in placed.keys() {
            for row in pin
                .pairs::<FindNear>(worth_query_ops::PairQuery::Left(end))
                .unwrap()
                .complete()
                .unwrap()
            {
                let row = row.1.decode().unwrap();
                let (left, right) = (placed[&row.left], placed[&row.right]);
                near.insert((left.min(right), left.max(right)));
            }
        }
        let sheet = SpatialBox::new([-99.0; 2], [99.0; 2]).unwrap();
        let drawn = self.tile(&pin, sheet);
        let solids = placed.into_values().collect();
        Told {
            solids,
            near,
            drawn,
        }
    }

    /// What the drawing holds inside `tile`: corner, then width and height.
    fn tile(&self, pin: &PinnedSnapshot<Plant>, tile: SpatialBox<2>) -> BTreeSet<[i64; 4]> {
        let probe = (self.view, tile);
        let rows = pin.settled::<Tiles>(probe).unwrap().complete().unwrap();
        let areas = rows.iter().map(|row| {
            let area = row.1.decode().unwrap().area;
            let ([x, y], [right, top]) = (area.min(), area.max());
            [x, y, right - x, top - y].map(|side| side as i64)
        });
        areas.collect()
    }
}

#[test]
fn each_company_is_told_of_exactly_the_parts_pairs_and_drawing_it_may_open() {
    let mut layout = Layout {
        stations: [[0, 0, 0], [3, 0, 0]],
        ..APART
    };
    let skid = Skid::build(&RamDisk::new(), &layout);
    let companies: [&[usize]; 5] = [
        &EVERYONE,
        &[INTEGRATOR, STATIONS[0], STATIONS[1]],
        &[INTEGRATOR, STATIONS[0], BOLTS],
        &[INTEGRATOR, STATIONS[1]],
        &[STATIONS[0], STATIONS[1], BOLTS],
    ];
    let readers = companies.map(|seen| (skid.reader(&format!("{seen:?}"), seen), seen));
    let check = |layout: &Layout| {
        for (reader, seen) in &readers {
            assert_eq!(skid.told(reader), layout.told(seen), "a reader of {seen:?}");
        }
    };
    check(&layout);
    assert!(layout.told(&EVERYONE).near.len() > layout.told(companies[1]).near.len());
    // The bolt supplier moves its one bolt, which stands in both stations.
    let supplier = enter(
        &skid.home,
        "bolts",
        &[Ability::Read, Ability::Write],
        &[BOLTS],
    );
    let supplier = skid.home.session(supplier).unwrap();
    layout.bolt = [0, 3, 0];
    stand(&supplier, skid.bolt, layout.bolt);
    check(&layout);
    layout.motor = [2, 0, 0];
    stand(&skid.integrator, skid.motor, layout.motor);
    check(&layout);
    let pin = skid.integrator.pin().unwrap();
    let tile = SpatialBox::new([0.5, 3.5], [1.5, 4.5]).unwrap();
    assert_eq!(skid.tile(&pin, tile), BTreeSet::from([[1, 4, 1, 1]]));
}

#[test]
fn a_live_clash_page_loses_what_a_revoked_supplier_made() {
    let layout = Layout {
        bolt: [0, 0, 0],
        motor: [2, 0, 0],
        ..APART
    };
    let skid = Skid::build(&RamDisk::new(), &layout);
    let reader = skid.reader("reviewer", &EVERYONE);
    let placed = skid.placed(&reader.pin().unwrap());
    let frame = |at: Point| *placed.iter().find(|(_, here)| **here == at).unwrap().0;
    // Whichever end a pair calls left, the pages of both ends hold it.
    let mut pages: Vec<_> = [layout.stations[0], [1, 1, 0], [3, 1, 0]]
        .into_iter()
        .map(|at| {
            let all = SpatialBox::new([-99.0; 3], [99.0; 3]).unwrap();
            let probe = (frame(at), all);
            let live = reader.live_settled::<NearAreas>(probe, Pace::immediate());
            (live.unwrap(), BTreeSet::new())
        })
        .collect();
    let mut held = || {
        let mut all = BTreeSet::new();
        for (live, rows) in &mut pages {
            match live.poll().unwrap() {
                Frame::Reset(page) => {
                    let page = page.complete().unwrap();
                    *rows = page.iter().map(|row| row.0).collect();
                }
                Frame::Delta(delta) => {
                    assert_eq!(delta.gaps, []);
                    rows.retain(|id| !delta.removed.contains(id));
                    rows.extend(delta.changed.iter().map(|row| row.0));
                }
                Frame::Quiet => {}
                Frame::Pending { .. } => panic!("an immediate page waits"),
            }
            all.extend(rows.iter().copied());
        }
        all.len()
    };
    // The frame touches the bolt and the motor, which stand a unit apart.
    assert_eq!(held(), 2);
    stand(&skid.integrator, skid.motor, [1, 0, 0]);
    assert_eq!(held(), 3);
    let target = GrantTarget::Scope(company(BOLTS));
    let id =
        worth_query_host::grant_named(format!("{:?} {target:?}", reader.principal()).as_bytes());
    skid.home.govern(|tx| tx.revoke(target, id)).unwrap();
    assert_eq!(held(), 1);
    // The revoked supplier's bolt goes on moving, and nobody is told.
    stand(&skid.integrator, skid.bolt, [9, 9, 9]);
    assert_eq!(held(), 1);
}

#[test]
fn a_station_moved_on_a_branch_clashes_once_merged_and_after_a_reopen() {
    let disk = RamDisk::new();
    let mut layout = APART;
    let skid = Skid::build(&disk, &layout);
    let session = &skid.integrator;
    let (fork, moved) = skid.closer_stations(&layout);
    session.branches().switch(fork).unwrap();
    assert_eq!(skid.told(session), moved.told(&EVERYONE));
    session.branches().switch(MAIN).unwrap();
    assert_eq!(skid.told(session), layout.told(&EVERYONE));
    layout.motor = [1, 1, 0];
    stand(session, skid.motor, layout.motor);
    let merged = session.branches().merge_branch(fork, None, None);
    merged.unwrap();
    layout.stations = moved.stations;
    assert_eq!(skid.told(session), layout.told(&EVERYONE));

    let Skid {
        home, integrator, ..
    } = skid;
    let who = integrator.principal();
    drop(integrator);
    home.close().unwrap();
    drop(home);
    let runs = Arc::new(AtomicUsize::new(0));
    let home = open(&disk, &runs);
    let integrator = home.session(who).unwrap();
    let skid = Skid {
        home,
        integrator,
        runs,
        ..skid
    };
    let without = skid.reader("without bolts", &[INTEGRATOR, STATIONS[0], STATIONS[1]]);
    assert_eq!(skid.told(&skid.integrator), layout.told(&EVERYONE));
    assert_eq!(
        skid.told(&without),
        layout.told(&[INTEGRATOR, STATIONS[0], STATIONS[1]])
    );
    assert_eq!(skid.runs.load(Ordering::Relaxed), 0);
    layout.stations[1] = [5, 0, 0];
    stand(&skid.integrator, skid.stations[1], layout.stations[1]);
    assert_eq!(skid.told(&skid.integrator), layout.told(&EVERYONE));
    assert_ne!(skid.runs.load(Ordering::Relaxed), 0);
}
