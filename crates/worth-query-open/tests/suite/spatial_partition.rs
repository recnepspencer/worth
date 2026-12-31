//! Two floors share one disclosure owner and exactly the same coordinates.
use worth_query_ops::PinnedSnapshotOpsExt;
mod live_windows;
mod pruning;
use crate::suite::one_job::{runs, SaveOnce};
use live_windows::RoomsInView;
mod region_wakes;
use super::fixture::{config, principal, EDITOR, VIEWER};
use super::lean_vectors::{definition, items, numbers};
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, IndexProbe, RebacPolicy, SpatialBox,
    WorthAction, WorthBinaryValue, WorthEntity, WorthMultikeyIndex, WorthProducer,
};
use worth_query_host::{Acted, Draft, Error, Home, Run, Session, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "map.building")]
pub struct Building {
    address: u64,
}

#[derive(WorthEntity)]
#[worth(name = "map.room", disclosed_with = Building)]
pub struct Room {
    building: EntityRef<Building>,
    floor: u64,
    area: SpatialBox<3>,
}

#[derive(WorthEntity)]
#[worth(name = "map.display", disclosed_with = Building)]
pub struct Display {
    building: EntityRef<Building>,
    floor: u64,
}

#[derive(WorthMultikeyIndex)]
#[worth(name = "map.rooms", on = Room, spatial(floor; area))]
pub struct Rooms;
#[derive(WorthProducer)]
#[worth(name = "map.count", subject = Display, output = u64, reads(Display::{BUILDING, FLOOR}, Room::BUILDING), probes(Rooms))]
pub struct Count;
/// The rooms of one floor that meet the origin.
#[derive(WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "map.floor")]
pub struct Floor(u64);

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "map.report", question = Floor, probes(Rooms), output = u64, reads(Room::BUILDING))]
pub struct Report;
#[derive(WorthEntity)]
#[worth(name = "map.zone")]
pub struct Zone {
    floor: u64,
    #[worth(sensitive)]
    wing: u64,
    span: SpatialBox<1>,
    area: SpatialBox<2>,
}
#[derive(WorthMultikeyIndex)]
#[worth(name = "map.floor_zones", on = Zone, spatial(floor; span))]
pub struct FloorZones;
#[derive(WorthMultikeyIndex)]
#[worth(name = "map.wing_zones", on = Zone, spatial(wing; area))]
pub struct WingZones;
/// Where to count the zones that meet the origin.
#[derive(WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "map.zoned")]
#[repr(u8)]
pub enum Zoned {
    Floor(u64) = 1,
    Wing(u64) = 2,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "map.zones", question = Zoned, probes(FloorZones, WingZones), output = u64, reads(Zone::FLOOR))]
pub struct Zones;
#[derive(WorthAction)]
#[worth(name = "map.edit", writes(Building, Room, Display, Zone))]
pub struct Edit {}
worth_program! {
    pub struct Map;
    name: "map",
    entities: [Building, Room, Display, Zone],
    indexes: [Rooms, FloorZones, WingZones],
    queries: [RoomsInView],
    producers: [Count], recipes: [Report, Zones],
    actions: [Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn cube(low: f64) -> SpatialBox<3> {
    SpatialBox::new([low; 3], [low + 10.; 3]).unwrap()
}

fn probe(floor: u64) -> IndexProbe {
    IndexProbe::overlapping_in(floor, cube(0.)).unwrap()
}

type Calls = Arc<Mutex<Vec<u64>>>;

fn open(disk: &RamDisk, calls: Calls) -> Home<Map> {
    open_at(disk, calls, cube(0.))
}

fn open_at(disk: &RamDisk, calls: Calls, area: SpatialBox<3>) -> Home<Map> {
    worth_query_open::HomeBuilder::<Map>::new(RamMedia::new(disk), config())
        .bind_producer::<Count>(move |r, id| {
            let building = r.read_field(id, Display::BUILDING)?;
            let floor = r.read_field(id, Display::FLOOR)?;
            calls.lock().unwrap().push(floor);
            let query = IndexProbe::overlapping_in(floor, area).unwrap();
            Ok(r.probe::<Rooms>(building, &query)?.len() as u64)
        })
        .bind_recipe::<Report>(|c, floor| Ok(c.probe::<Rooms>(&probe(floor.0))?.len() as u64))
        .bind_recipe::<Zones>(|c, zoned| {
            Ok(match zoned {
                Zoned::Floor(floor) => {
                    let span = zone(1, 5).span;
                    let query = IndexProbe::overlapping_in(*floor, span).unwrap();
                    c.probe::<FloorZones>(&query)?.len() as u64
                }
                Zoned::Wing(wing) => {
                    let area = zone(1, 5).area;
                    let query = IndexProbe::overlapping_in(*wing, area).unwrap();
                    c.probe::<WingZones>(&query)?.len() as u64
                }
            })
        })
        .open()
        .unwrap()
        .0
}

fn edit<T>(
    s: &Session<Map>,
    mut f: impl FnMut(&mut Draft<'_, Map, Edit>) -> Result<T, Error>,
) -> T {
    s.act(Run::fresh(s.principal(), Edit {}), |draft, _| f(draft))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn memo(home: &Home<Map>, s: &Session<Map>, floor: u64) -> (u64, u64) {
    let pin = s.pin().unwrap();
    let ask = || home.save::<Report>(&pin, Floor(floor)).unwrap();
    runs::<_, Report, _>(home, &pin, ask)
}

#[test]
fn identical_coordinates_wake_only_the_changed_floor_even_after_reopen() {
    const MODEL: &str = include_str!("../../../../proofs/lean/relational/SpatialPartition.lean");
    let disk = RamDisk::new();
    let calls = Calls::default();
    let home = open(&disk, calls.clone());
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let (building, displays) = edit(&s, |d| {
        let building = d.insert(Building { address: 11 })?;
        // Force the read rows onto disk, including cold misses.
        for floor in 3..=12 {
            d.insert(Display { building, floor })?;
        }
        d.insert(Room {
            building,
            floor: 2,
            area: cube(0.),
        })?;
        Ok((
            building,
            [
                d.insert(Display { building, floor: 1 })?,
                d.insert(Display { building, floor: 2 })?,
            ],
        ))
    });
    assert_eq!(memo(&home, &s, 1), (0, 1));
    assert_eq!(memo(&home, &s, 2), (1, 1));
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(s);
    home.close().unwrap();
    drop(home);
    calls.lock().unwrap().clear();
    let home = open(&disk, calls.clone());
    let s = home.session(who).unwrap();
    assert_eq!(memo(&home, &s, 1), (0, 0));
    assert_eq!(memo(&home, &s, 2), (1, 0));
    assert!(calls.lock().unwrap().is_empty());
    let diagnostics = worth_query_ops::OpsHome::new(&home).diagnostics();
    let stats = || {
        displays.map(|id| {
            diagnostics
                .settlement_stats::<Count>(Some(id.id()))
                .unwrap()
        })
    };
    let edits = items(definition(MODEL, "edits"));
    let answers = items(definition(MODEL, "answers"));
    assert_eq!(edits.len(), answers.len());
    let posture = s.pin().unwrap().disclosure_fingerprint().unwrap();
    let mut moving = None;
    // Each floor already holds its initial answer without the moving room.
    let mut seen = std::collections::BTreeSet::new();
    for (action, expected) in edits.into_iter().zip(answers) {
        let [floor, start]: [u64; 2] = numbers(action).try_into().unwrap();
        let area = cube(start as f64 / 10.);
        let before = stats();
        moving = edit(&s, |d| match moving {
            None => d
                .insert(Room {
                    building,
                    floor,
                    area,
                })
                .map(Some),
            Some(id) if floor == 0 => d.delete(id).map(|()| None),
            Some(id) => {
                d.set(id, Room::FLOOR, floor)?;
                d.set(id, Room::AREA, area)?;
                Ok(Some(id))
            }
        });
        let [one, two, wake_one, wake_two]: [u64; 4] = numbers(expected).try_into().unwrap();
        let pin = s.pin().unwrap();
        assert_eq!(pin.disclosure_fingerprint().unwrap(), posture, "{action}");
        let after = stats();
        for (i, (key, count, wakes)) in [(1, one, wake_one), (2, two, wake_two)]
            .into_iter()
            .enumerate()
        {
            let rows = pin.probe::<Rooms>(&probe(key)).unwrap();
            assert_eq!(rows.len() as u64, count, "{action} floor {key}");
            assert!(rows
                .iter()
                .all(|r| r.value(Room::FLOOR).unwrap().present() == Some(key)));
            assert_eq!(pin.output::<Count>(displays[i]).unwrap(), Some(count));
            let change = after[i].since(before[i]).unwrap();
            assert_eq!(change.settlement.executions, wakes, "{action} floor {key}");
            if wakes == 0 {
                assert_eq!(change.settlement.footprint_skips, 0, "{action} floor {key}");
            }
            // Deletion restores floor one's cached miss and leaves floor
            // two's hit intact. Only a new matching projection needs a memo run.
            let runs = u64::from(floor == key && start <= 100 && seen.insert((key, start)));
            assert_eq!(memo(&home, &s, key), (count, runs), "{action} floor {key}");
        }
        let mut ran = std::mem::take(&mut *calls.lock().unwrap());
        ran.sort_unstable();
        let expected: Vec<_> = [1, 2]
            .into_iter()
            .zip([wake_one, wake_two])
            .filter_map(|(k, w)| (w == 1).then_some(k))
            .collect();
        assert_eq!(ran, expected);
    }
}

#[test]
fn incompatible_keys_and_dimensions_fail_on_empty_grids() {
    let home = open(&RamDisk::new(), Calls::default());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let pin = s.pin().unwrap();
    for wrong in [
        IndexProbe::overlapping(cube(0.)).unwrap(),
        IndexProbe::overlapping_in(1_i64, cube(0.)).unwrap(),
        IndexProbe::overlapping_in(1_u64, SpatialBox::new([0.], [10.]).unwrap()).unwrap(),
    ] {
        assert!(pin.probe::<Rooms>(&wrong).is_err());
    }
    assert!(pin.probe::<Rooms>(&probe(1)).unwrap().is_empty());
}

fn zone(floor: u64, wing: u64) -> Zone {
    Zone {
        floor,
        wing,
        span: SpatialBox::new([0.], [10.]).unwrap(),
        area: SpatialBox::new([0.; 2], [10.; 2]).unwrap(),
    }
}

#[test]
fn deleting_the_last_posting_preserves_both_hits_and_misses_on_other_floors() {
    let home = open(&RamDisk::new(), Calls::default());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let id = edit(&editor, |d| {
        d.insert(zone(2, 5))?;
        d.insert(zone(1, 5))
    });
    let observe = || {
        [1_u64, 2, 3].map(|floor| {
            let pin = editor.pin().unwrap();
            let ask = || home.save::<Zones>(&pin, Zoned::Floor(floor)).unwrap();
            runs::<_, Zones, _>(&home, &pin, ask)
        })
    };
    assert_eq!(observe(), [(1, 1), (1, 1), (0, 1)]);
    edit(&editor, |d| d.delete(id));
    assert_eq!(observe(), [(0, 1), (1, 0), (0, 0)]);
    edit(&editor, |d| d.insert(zone(1, 5)));
    assert_eq!(observe(), [(1, 1), (1, 0), (0, 0)]);
}

#[test]
fn a_withheld_partition_discloses_neither_membership_nor_memo_misses() {
    let world = |wing| {
        let home = open(&RamDisk::new(), Calls::default());
        let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
        let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
        let query = IndexProbe::overlapping_in(5_u64, zone(1, 5).area).unwrap();
        let observe = || {
            let pin = viewer.pin().unwrap();
            let ask = || home.save::<Zones>(&pin, Zoned::Wing(5)).unwrap();
            let (answer, runs) = runs::<_, Zones, _>(&home, &pin, ask);
            (pin.probe::<WingZones>(&query).unwrap().len(), answer, runs)
        };
        let empty = observe();
        let id = edit(&editor, |d| d.insert(zone(1, wing)));
        let inserted = observe();
        assert_eq!(
            editor
                .pin()
                .unwrap()
                .probe::<WingZones>(&query)
                .unwrap()
                .len(),
            usize::from(wing == 5)
        );
        edit(&editor, |d| d.set(id, Zone::WING, 11 - wing));
        assert_eq!(
            editor
                .pin()
                .unwrap()
                .probe::<WingZones>(&query)
                .unwrap()
                .len(),
            usize::from(wing != 5)
        );
        [empty, inserted, observe()]
    };
    assert_eq!(world(5), [(0, 0, 1), (0, 0, 0), (0, 0, 0)]);
    assert_eq!(world(6), world(5));
}

mod ordered_probes;
mod overlap;
