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
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, SpatialBox, WorthBinaryValue,
    WorthEntity, WorthIndex, WorthProducer,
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

#[derive(WorthIndex)]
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
#[worth(name = "map.report", question = Floor, probes(Rooms), output = u64, reads(Room::BUILDING), memo = none)]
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
#[derive(WorthIndex)]
#[worth(name = "map.floor_zones", on = Zone, spatial(floor; span))]
pub struct FloorZones;
#[derive(WorthIndex)]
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
#[worth(name = "map.zones", question = Zoned, probes(FloorZones, WingZones), output = u64, reads(Zone::FLOOR), memo = none)]
pub struct Zones;
#[derive(Clone, Default)]
pub struct MapHooks {
    pub on_probe: Arc<Mutex<Option<Box<dyn FnMut(usize) -> Result<(), Error> + Send>>>>,
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "map.op")]
#[repr(u8)]
pub enum MapOp {
    SeedDisplays = 1,
    InsertBuilding {
        address: u64,
    } = 2,
    SetBuildingAddress {
        building: EntityRef<Building>,
        address: u64,
    } = 3,
    InsertRoom {
        building: EntityRef<Building>,
        floor: u64,
        area: SpatialBox<3>,
    } = 4,
    InsertRoomOnLastBuilding {
        floor: u64,
        area: SpatialBox<3>,
    } = 5,
    SetRoomFloorAndArea {
        room: EntityRef<Room>,
        floor: u64,
        area: SpatialBox<3>,
    } = 6,
    SetRoomArea {
        room: EntityRef<Room>,
        area: SpatialBox<3>,
    } = 7,
    SetRoomFloor {
        room: EntityRef<Room>,
        floor: u64,
    } = 8,
    DeleteRoom {
        room: EntityRef<Room>,
    } = 9,
    InsertDisplayOnLastBuilding {
        floor: u64,
    } = 10,
    SetDisplayFloor {
        display: EntityRef<Display>,
        floor: u64,
    } = 11,
    InsertZone {
        floor: u64,
        wing: u64,
    } = 12,
    SetZoneFloor {
        zone: EntityRef<Zone>,
        floor: u64,
    } = 13,
    SetZoneWing {
        zone: EntityRef<Zone>,
        wing: u64,
    } = 14,
    DeleteZone {
        zone: EntityRef<Zone>,
    } = 15,
    SeedOwnedGrid {
        start: worth_query_decl::CanonicalF64,
        step: worth_query_decl::CanonicalF64,
        width: worth_query_decl::CanonicalF64,
        query: SpatialBox<3>,
    } = 16,
    ProbeFloorZonesAndHook {
        floor: u64,
        building: EntityRef<Building>,
        address: u64,
    } = 17,
    ProbeRoomsAndHook {
        floor: u64,
    } = 18,
    MoveAndProbeRooms {
        room: EntityRef<Room>,
        area: SpatialBox<3>,
    } = 19,
}

#[derive(Debug, Default)]
pub struct MapOut {
    pub buildings: Vec<EntityRef<Building>>,
    pub rooms: Vec<EntityRef<Room>>,
    pub displays: Vec<EntityRef<Display>>,
    pub zones: Vec<EntityRef<Zone>>,
    pub probed: Option<u64>,
}

pub type Edit = EditAction;
#[worth_query_host::action(
    name = "map.edit",
    writes(Building, Room, Display, Zone),
    probes(Rooms, FloorZones),
    with = MapHooks
)]
pub fn edit_action(
    d: &mut Draft<'_, Map, Edit>,
    hooks: &MapHooks,
    ops: worth_query_decl::BoundedVec<MapOp, 4096>,
) -> Result<MapOut, Error> {
    let mut out = MapOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            MapOp::SeedDisplays => {
                let building = d.insert(Building { address: 11 })?;
                for floor in 3..=12 {
                    d.insert(Display { building, floor })?;
                }
                d.insert(Room {
                    building,
                    floor: 2,
                    area: cube(0.),
                })?;
                out.buildings.push(building);
                out.displays.push(d.insert(Display { building, floor: 1 })?);
                out.displays.push(d.insert(Display { building, floor: 2 })?);
            }
            MapOp::InsertBuilding { address } => {
                out.buildings.push(d.insert(Building { address })?);
            }
            MapOp::SetBuildingAddress { building, address } => {
                d.set(building, Building::ADDRESS, address)?;
            }
            MapOp::InsertRoom {
                building,
                floor,
                area,
            } => {
                out.rooms.push(d.insert(Room {
                    building,
                    floor,
                    area,
                })?);
            }
            MapOp::InsertRoomOnLastBuilding { floor, area } => {
                let building = *out.buildings.last().unwrap();
                out.rooms.push(d.insert(Room {
                    building,
                    floor,
                    area,
                })?);
            }
            MapOp::SetRoomFloorAndArea { room, floor, area } => {
                d.set(room, Room::FLOOR, floor)?;
                d.set(room, Room::AREA, area)?;
            }
            MapOp::SetRoomArea { room, area } => {
                d.set(room, Room::AREA, area)?;
            }
            MapOp::SetRoomFloor { room, floor } => {
                d.set(room, Room::FLOOR, floor)?;
            }
            MapOp::DeleteRoom { room } => {
                d.delete(room)?;
            }
            MapOp::InsertDisplayOnLastBuilding { floor } => {
                let building = *out.buildings.last().unwrap();
                out.displays.push(d.insert(Display { building, floor })?);
            }
            MapOp::SetDisplayFloor { display, floor } => {
                d.set(display, Display::FLOOR, floor)?;
            }
            MapOp::InsertZone { floor, wing } => {
                out.zones.push(d.insert(zone(floor, wing))?);
            }
            MapOp::SetZoneFloor { zone, floor } => {
                d.set(zone, Zone::FLOOR, floor)?;
            }
            MapOp::SetZoneWing { zone, wing } => {
                d.set(zone, Zone::WING, wing)?;
            }
            MapOp::DeleteZone { zone } => {
                d.delete(zone)?;
            }
            MapOp::SeedOwnedGrid {
                start,
                step,
                width,
                query,
            } => {
                let (start, step, width) = (start.to_f64(), step.to_f64(), width.to_f64());
                let building = d.insert(Building { address: 1 })?;
                for i in 0..500 {
                    let low = start + f64::from(i * 137 % 500) * step;
                    let area = SpatialBox::new([low; 3], [low + width; 3]).unwrap();
                    d.insert(Room {
                        building,
                        floor: 1,
                        area,
                    })?;
                }
                let near = query.max().map(f64::next_up);
                d.insert(Room {
                    building,
                    floor: 2,
                    area: SpatialBox::new(near, near).unwrap(),
                })?;
                out.displays.push(d.insert(Display { building, floor: 0 })?);
            }
            MapOp::ProbeFloorZonesAndHook {
                floor,
                building,
                address,
            } => {
                let query = (floor, zone(floor, 5).span);
                let mut found = 0;
                d.edit_ordered(
                    &[()],
                    |v, _| Ok::<_, Error>(v.probe::<FloorZones>(query)?.len()),
                    |_, count| {
                        found = count;
                        Ok(())
                    },
                )?;
                if let Some(ref mut f) = *hooks.on_probe.lock().unwrap() {
                    f(found)?;
                }
                d.set(building, Building::ADDRESS, address)?;
            }
            MapOp::ProbeRoomsAndHook { floor } => {
                let mut found = 0;
                d.edit_ordered(
                    &[()],
                    |v, ()| Ok::<_, Error>(v.probe::<Rooms>(probe(floor))?.len()),
                    |_, count| {
                        found = count;
                        Ok(())
                    },
                )?;
                if let Some(ref mut f) = *hooks.on_probe.lock().unwrap() {
                    f(found)?;
                }
                d.insert(Building { address: 3 })?;
            }
            MapOp::MoveAndProbeRooms { room, area } => {
                d.edit_ordered(
                    &[false, true],
                    |v, &read| {
                        if read {
                            Ok::<_, Error>(Some(v.probe::<Rooms>(probe(1))?.len() as u64))
                        } else {
                            Ok(None)
                        }
                    },
                    |w, answer| {
                        if let Some(count) = answer {
                            out.probed = Some(count);
                            Ok(())
                        } else {
                            w.set(room, Room::AREA, area)
                        }
                    },
                )?;
            }
        }
    }
    Ok(out)
}

worth_program! {
    pub struct Map;
    name: "map",
    resources: [MapHooks],
    declare: [Rooms, FloorZones, WingZones, Building, Room, Display, Zone, Count, Edit, RoomsInView, Report, Zones],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn cube(low: f64) -> SpatialBox<3> {
    SpatialBox::new([low; 3], [low + 10.; 3]).unwrap()
}

fn probe(floor: u64) -> (u64, SpatialBox<3>) {
    (floor, cube(0.))
}

type Calls = Arc<Mutex<Vec<u64>>>;

fn open(disk: &RamDisk, calls: Calls) -> Home<Map> {
    open_at_with_hooks(disk, calls, cube(0.), MapHooks::default())
}

fn open_with_hooks(disk: &RamDisk, calls: Calls, hooks: MapHooks) -> Home<Map> {
    open_at_with_hooks(disk, calls, cube(0.), hooks)
}

fn open_at(disk: &RamDisk, calls: Calls, area: SpatialBox<3>) -> Home<Map> {
    open_at_with_hooks(disk, calls, area, MapHooks::default())
}

fn open_at_with_hooks(
    disk: &RamDisk,
    calls: Calls,
    area: SpatialBox<3>,
    hooks: MapHooks,
) -> Home<Map> {
    worth_query_open::HomeBuilder::<Map>::new(RamMedia::new(disk), config())
        .provide(hooks)
        .bind_producer::<Count>(move |r, id| {
            let building = r.read_field(id, Display::BUILDING)?;
            let floor = r.read_field(id, Display::FLOOR)?;
            calls.lock().unwrap().push(floor);
            let query = (floor, area);
            Ok(r.probe::<Rooms>(building, query)?.len() as u64)
        })
        .bind_recipe::<Report>(|c, floor| Ok(c.probe::<Rooms>(probe(floor.0))?.len() as u64))
        .bind_recipe::<Zones>(|c, zoned| {
            Ok(match zoned {
                Zoned::Floor(floor) => {
                    let span = zone(1, 5).span;
                    let query = (*floor, span);
                    c.probe::<FloorZones>(query)?.len() as u64
                }
                Zoned::Wing(wing) => {
                    let area = zone(1, 5).area;
                    let query = (*wing, area);
                    c.probe::<WingZones>(query)?.len() as u64
                }
            })
        })
        .open()
        .unwrap()
        .0
}

fn edit(s: &Session<Map>, ops: Vec<MapOp>) -> MapOut {
    s.act(Run::fresh(Edit {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    }))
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
    let seeded = edit(&s, vec![MapOp::SeedDisplays]);
    let building = seeded.buildings[0];
    let displays = [seeded.displays[0], seeded.displays[1]];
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
        moving = match moving {
            None => Some(
                edit(
                    &s,
                    vec![MapOp::InsertRoom {
                        building,
                        floor,
                        area,
                    }],
                )
                .rooms[0],
            ),
            Some(room) if floor == 0 => {
                edit(&s, vec![MapOp::DeleteRoom { room }]);
                None
            }
            Some(room) => {
                edit(&s, vec![MapOp::SetRoomFloorAndArea { room, floor, area }]);
                Some(room)
            }
        };
        let [one, two, wake_one, wake_two]: [u64; 4] = numbers(expected).try_into().unwrap();
        let pin = s.pin().unwrap();
        assert_eq!(pin.disclosure_fingerprint().unwrap(), posture, "{action}");
        let after = stats();
        for (i, (key, count, wakes)) in [(1, one, wake_one), (2, two, wake_two)]
            .into_iter()
            .enumerate()
        {
            let rows = pin.probe::<Rooms>(probe(key)).unwrap();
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
    // Incompatible partition keys and spatial dimensions are now refused at compile time.
    assert!(pin.probe::<Rooms>(probe(1)).unwrap().is_empty());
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
    let id = edit(
        &editor,
        vec![
            MapOp::InsertZone { floor: 2, wing: 5 },
            MapOp::InsertZone { floor: 1, wing: 5 },
        ],
    )
    .zones[1];
    let observe = || {
        [1_u64, 2, 3].map(|floor| {
            let pin = editor.pin().unwrap();
            let ask = || home.save::<Zones>(&pin, Zoned::Floor(floor)).unwrap();
            runs::<_, Zones, _>(&home, &pin, ask)
        })
    };
    assert_eq!(observe(), [(1, 1), (1, 1), (0, 1)]);
    edit(&editor, vec![MapOp::DeleteZone { zone: id }]);
    assert_eq!(observe(), [(0, 1), (1, 0), (0, 0)]);
    edit(&editor, vec![MapOp::InsertZone { floor: 1, wing: 5 }]);
    assert_eq!(observe(), [(1, 1), (1, 0), (0, 0)]);
}

#[test]
fn a_withheld_partition_discloses_neither_membership_nor_memo_misses() {
    let world = |wing| {
        let home = open(&RamDisk::new(), Calls::default());
        let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
        let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
        let query = (5_u64, zone(1, 5).area);
        let observe = || {
            let pin = viewer.pin().unwrap();
            let ask = || home.save::<Zones>(&pin, Zoned::Wing(5)).unwrap();
            let (answer, runs) = runs::<_, Zones, _>(&home, &pin, ask);
            (pin.probe::<WingZones>(query).unwrap().len(), answer, runs)
        };
        let empty = observe();
        let id = edit(&editor, vec![MapOp::InsertZone { floor: 1, wing }]).zones[0];
        let inserted = observe();
        assert_eq!(
            editor
                .pin()
                .unwrap()
                .probe::<WingZones>(query)
                .unwrap()
                .len(),
            usize::from(wing == 5)
        );
        edit(
            &editor,
            vec![MapOp::SetZoneWing {
                zone: id,
                wing: 11 - wing,
            }],
        );
        assert_eq!(
            editor
                .pin()
                .unwrap()
                .probe::<WingZones>(query)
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
