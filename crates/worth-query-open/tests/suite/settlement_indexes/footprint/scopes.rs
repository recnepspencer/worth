//! Producers on separate floors occupy the same coordinates without
//! ordering each other. A wide perimeter coalesces without its interior.
use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsCommittedExt;

#[derive(WorthEntity)]
#[worth(name="layout.tile",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Tile {
    pub track: EntityRef<Track>,
    pub floor: u64,
    pub area: SpatialBox<3>,
    pub level: i64,
}

#[derive(WorthIndex)]
#[worth(name="layout.floors",on=Tile,spatial(floor; area))]
pub struct Floors;

#[derive(WorthProducer)]
#[worth(name="layout.place", subject = Booking, output=i64, emits(Tile), rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{END, START, TRACK}, Tile::LEVEL), probes_earlier(Floors))]
pub struct Place;

worth_program! {
    pub struct Layout;
    name:"layout",



    declare: [Floors, Track,Booking,Tile, Place, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

type Region = ([f64; 3], [f64; 3]);
const FLOORS: [u64; 2] = [1, 2];

/// 64 thin slots on each of two rims, at x in [-10, -9] and [9, 10].
fn rims() -> Vec<Region> {
    (0..128)
        .map(|i| {
            let side = if i % 2 == 0 { -10. } else { 9. };
            let y = f64::from(i / 2) * 0.5 - 16.;
            ([side, y, -1.], [side + 1., y + 0.25, 1.])
        })
        .collect()
}

/// The booking's start code selects its floor (none spans both) and boxes.
fn zone(code: i64) -> (Option<u64>, Vec<Region>) {
    let room = vec![([0.; 3], [10.; 3])];
    match code {
        1 => (Some(1), room),
        2 => (Some(2), room),
        3 => (None, room),
        4 => (Some(1), rims()),
        5 => (Some(1), vec![([0.; 3], [1.; 3])]),
        6 => (Some(1), vec![([9.5, 0., 0.], [9.6, 0.1, 0.1])]),
        _ => panic!("unknown zone"),
    }
}

fn layout(disk: &RamDisk, calls: Calls, gate: Option<Arc<Gate>>) -> Home<Layout> {
    let policy = ExecutionRequestPolicy::Automatic(4.try_into().unwrap());
    worth_query_open::HomeBuilder::<Layout>::new(RamMedia::new(disk), config().workers(policy))
        .bind_footprint(Booking::START, 1, |code| {
            let (scope, boxes) = zone(code);
            Footprint::SpatialBoxes3D { scope, boxes }
        })
        .bind_row_producer::<Place>(move |r, id, rows| {
            let rank = r.rank()?.unwrap();
            calls.lock().unwrap().push(rank);
            let code = r.read_field(id, Booking::START)?;
            if let Some(gate) = &gate {
                // Both floors must be in flight at once.
                gate.rendezvous(2);
            }
            let track = r.read_field(id, Booking::TRACK)?;
            let mut level = r.read_field(id, Booking::END)?;
            let (scope, regions) = zone(code);
            let areas: Vec<_> = regions
                .into_iter()
                .map(|(lo, hi)| SpatialBox::new(lo, hi).unwrap())
                .collect();
            for floor in scope.map_or(FLOORS.to_vec(), |f| vec![f]) {
                for &area in &areas {
                    let probe = (floor, area);
                    for hit in r.earlier().probe::<Floors>(track, probe)? {
                        level += r.read_field(hit, Tile::LEVEL)?;
                    }
                }
            }
            let tile = NewTile {
                floor: scope.unwrap_or(0),
                area: areas[0],
                level,
            };
            rows.put(Ordinal(0), tile)?;
            Ok(level)
        })
        .open()
        .unwrap()
        .0
}

type Waves = (usize, usize, usize);

/// Inserts one booking per start code at ranks 1, 2, ... and settles.
fn settle(codes: &[i64], gate: Option<Arc<Gate>>) -> Result<(Waves, Vec<u64>), Error> {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let home = layout(&disk, calls.clone(), gate);
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let mut ops = vec![TimetableOp::InsertTrack {
        scope: None,
        calendar: 1,
        support: 1,
    }];
    for (rank, &code) in (1..).zip(codes) {
        ops.push(TimetableOp::InsertBookingOnLastTrack {
            position: rank,
            start: code,
            end: 1,
            area: area(0.),
            marker: false,
        });
    }
    let (_, receipt) = s.act(Run::fresh(Edit::ops(ops)))?.executed()?;
    let calls = calls.lock().unwrap().clone();
    let report = receipt.derived();
    let waves = (
        report.dag_waves,
        report.dag_nodes_executed,
        report.max_in_flight,
    );
    Ok((waves, calls))
}

#[test]
fn distinct_floors_at_identical_coordinates_share_one_parallel_wave() -> Result<(), Error> {
    let (apart, mut calls) = settle(&[1, 2], Some(Arc::default()))?;
    calls.sort_unstable();
    assert_eq!(calls, [1, 2]);
    assert_eq!(apart, (1, 2, 2));
    // The same floor, or an unscoped neighbour, still orders the pair.
    for codes in [[1, 1], [3, 2], [2, 3]] {
        let ((waves, ..), calls) = settle(&codes, None)?;
        assert_eq!((waves, calls), (2, vec![1, 2]), "{codes:?}");
    }
    Ok(())
}

#[test]
fn an_edit_on_one_floor_never_reruns_the_other_after_reopen() -> Result<(), Error> {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let home = layout(&disk, calls.clone(), None);
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let (seeded, _) = s
        .act(Run::fresh(Edit::ops(vec![
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 1,
                support: 1,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 1,
                start: 1,
                end: 1,
                area: area(0.),
                marker: false,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 2,
                start: 2,
                end: 1,
                area: area(0.),
                marker: false,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 3,
                start: 1,
                end: 1,
                area: area(0.),
                marker: false,
            },
        ])))?
        .executed()?;
    let first = seeded.bookings[0];
    worth_query_ops::OpsHome::new(&home).checkpoint()?;
    drop(s);
    drop(home);
    calls.lock().unwrap().clear();
    let home = layout(&disk, calls.clone(), None);
    let s = home.session(who)?;
    let (_, edit) = s
        .act(Run::fresh(Edit::one(TimetableOp::SetBookingEnd {
            booking: first,
            end: 5,
        })))?
        .executed()?;
    // Rank 3 shares floor 1 and the room; rank 2 on floor 2 stays clean.
    assert_eq!(*calls.lock().unwrap(), [1, 3]);
    assert_eq!(edit.derived().dag_waves, 2);
    Ok(())
}

#[test]
fn a_wide_perimeter_coalesces_and_never_wakes_for_its_interior() -> Result<(), Error> {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let home = layout(&disk, calls.clone(), None);
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let (seeded, _) = s
        .act(Run::fresh(Edit::ops(vec![
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 1,
                support: 1,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 1,
                start: 5,
                end: 1,
                area: area(0.),
                marker: false,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 2,
                start: 6,
                end: 1,
                area: area(0.),
                marker: false,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 3,
                start: 4,
                end: 1,
                area: area(0.),
                marker: false,
            },
        ])))?
        .executed()?;
    let (centre, rim, perimeter) = (seeded.bookings[0], seeded.bookings[1], seeded.bookings[2]);
    // The perimeter reads the rim slot but not the centre.
    assert_eq!(s.pin()?.output::<Place>(perimeter)?, Some(2));
    worth_query_ops::OpsHome::new(&home).checkpoint()?;
    drop(s);
    drop(home);
    calls.lock().unwrap().clear();
    let home = layout(&disk, calls.clone(), None);
    let s = home.session(who)?;
    let stats = worth_query_ops::OpsHome::new(&home).diagnostics();
    let executions = || stats.settlement_stats::<Place>(Some(perimeter.id()));
    let before = executions()?;
    s.act(Run::fresh(Edit::one(TimetableOp::SetBookingEnd {
        booking: centre,
        end: 9,
    })))?
    .executed()?;
    assert_eq!(*calls.lock().unwrap(), [1]);
    assert_eq!(
        executions()?.since(before).unwrap().settlement.executions,
        0
    );
    s.act(Run::fresh(Edit::one(TimetableOp::SetBookingEnd {
        booking: rim,
        end: 9,
    })))?
    .executed()?;
    assert_eq!(*calls.lock().unwrap(), [1, 2, 3]);
    assert_eq!(
        executions()?.since(before).unwrap().settlement.executions,
        1
    );
    assert_eq!(s.pin()?.output::<Place>(perimeter)?, Some(10));
    Ok(())
}
