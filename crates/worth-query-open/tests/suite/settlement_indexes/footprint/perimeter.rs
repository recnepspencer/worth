//! Each booking samples earlier readings in one or more sensor zones.
use super::*;
use worth_query_host::SnapshotRead;

#[derive(WorthEntity)]
#[worth(name="monitor.reading", disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Reading {
    pub track: EntityRef<Track>,
    pub area: SpatialBox<3>,
    pub level: i64,
}

#[derive(WorthIndex)]
#[worth(name="monitor.areas",on=Reading,spatial(area))]
pub struct Zones;

#[derive(WorthProducer)]
#[worth(name="monitor.sample", subject = Booking, output=i64, emits(Reading), rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{END, START, TRACK}, Reading::LEVEL), probes_earlier(Zones))]
pub struct Sample;

worth_program! {
    pub struct Monitor;
    name:"monitor",



    declare: [Zones, Track,Booking,Reading, Sample, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn zones(code: i64) -> Vec<([f64; 3], [f64; 3])> {
    match code {
        1 => vec![([0.; 3], [1.; 3])],
        2 => vec![([9.5; 3], [9.8; 3])],
        3 => vec![([9.; 3], [10.; 3]), ([-10.; 3], [-9.; 3])],
        4 => vec![([0., 8., 0.], [1., 9., 1.])],
        5 => vec![([0.; 3], [1., 9., 1.]), ([0.; 3], [9., 1., 1.])],
        6 => vec![([8., 0., 0.], [9., 1., 1.])],
        _ => panic!("unknown sensor zone"),
    }
}

fn monitor(disk: &RamDisk, calls: Calls) -> Home<Monitor> {
    worth_query_open::HomeBuilder::<Monitor>::new(RamMedia::new(disk), config())
        .bind_footprint(Booking::START, 1, |code| match zones(code).as_slice() {
            &[(min, max)] => Footprint::SpatialBox3D {
                scope: None,
                min,
                max,
            },
            boxes => Footprint::SpatialBoxes3D {
                scope: None,
                boxes: boxes.to_vec(),
            },
        })
        .bind_row_producer::<Sample>(move |r, id, rows| {
            calls.lock().unwrap().push(r.rank()?.unwrap());
            let track = r.read_field(id, Booking::TRACK)?;
            let mut level = r.read_field(id, Booking::END)?;
            let areas: Vec<_> = zones(r.read_field(id, Booking::START)?)
                .into_iter()
                .map(|(lo, hi)| SpatialBox::new(lo, hi).unwrap())
                .collect();
            for &area in &areas {
                let probe = area;
                for hit in r.earlier().probe::<Zones>(track, probe)? {
                    level += r.read_field(hit, Reading::LEVEL)?;
                }
            }
            for (i, area) in areas.into_iter().enumerate() {
                rows.put(
                    Ordinal(i64::try_from(i).unwrap()),
                    NewReading { area, level },
                )?;
            }
            Ok(level)
        })
        .open()
        .unwrap()
        .0
}

#[test]
fn perimeter_skips_the_gap_and_wakes_once_inside_the_second_zone() -> Result<(), Error> {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let home = monitor(&disk, calls.clone());
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let (seeded, receipt) = s
        .observe_publication(|session| {
            session.act(Edit::ops(vec![
                TimetableOp::InsertTrack {
                    scope: None,
                    calendar: 1,
                    support: 1,
                },
                TimetableOp::InsertBookingOnLastTrack {
                    position: 1,
                    start: 1,
                    end: 5,
                    area: area(0.),
                    marker: false,
                },
                TimetableOp::InsertBookingOnLastTrack {
                    position: 2,
                    start: 3,
                    end: 10,
                    area: area(0.),
                    marker: false,
                },
            ]))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))?;
    let (source, subscriber) = (seeded.bookings[0], seeded.bookings[1]);
    // Both dirty roots share one frontier, so there is no precedence edge.
    assert_eq!(
        (
            receipt.derived().dag_waves,
            receipt.derived().dag_nodes_executed
        ),
        (1, 2)
    );
    worth_query_ops::OpsHome::new(&home).checkpoint()?;
    drop(s);
    drop(home);
    calls.lock().unwrap().clear();
    let home = monitor(&disk, calls.clone());
    let s = home.session(who)?;
    let level = || s.pin()?.output::<Sample>(subscriber);
    assert_eq!(level()?, Some(10));
    assert!(calls.lock().unwrap().is_empty());
    let diagnostics = worth_query_ops::OpsHome::new(&home).diagnostics();
    let stats = || diagnostics.settlement_stats::<Sample>(Some(subscriber.id()));
    let before = stats()?;
    let (_, edit) = s
        .observe_publication(|session| {
            session.act(Edit::one(TimetableOp::SetBookingEnd {
                booking: source,
                end: 6,
            }))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))?;
    assert_eq!(edit.derived().dag_nodes_executed, 1);
    assert_eq!(stats()?.since(before).unwrap().settlement.executions, 0);
    assert_eq!(*calls.lock().unwrap(), [1]);
    assert_eq!(level()?, Some(10));
    calls.lock().unwrap().clear();
    s.act(Edit::one(TimetableOp::SetBookingStart {
        booking: source,
        start: 2,
    }))?;
    assert_eq!(*calls.lock().unwrap(), [1, 2]);
    assert_eq!(stats()?.since(before).unwrap().settlement.executions, 1);
    assert_eq!(level()?, Some(16));
    calls.lock().unwrap().clear();
    s.act(Edit::one(TimetableOp::SetBookingEnd {
        booking: source,
        end: 7,
    }))?;
    assert_eq!(*calls.lock().unwrap(), [1, 2]);
    assert_eq!(stats()?.since(before).unwrap().settlement.executions, 2);
    assert_eq!(level()?, Some(17));
    worth_query_ops::OpsHome::new(&home).checkpoint()?;
    drop(s);
    drop(home);
    calls.lock().unwrap().clear();
    let home = monitor(&disk, calls.clone());
    let s = home.session(who)?;
    assert_eq!(s.pin()?.output::<Sample>(subscriber)?, Some(17));
    assert!(calls.lock().unwrap().is_empty());
    // An isolated reader edit checks its persisted, clean predecessor.
    s.act(Edit::one(TimetableOp::SetBookingEnd {
        booking: subscriber,
        end: 20,
    }))?;
    assert_eq!(*calls.lock().unwrap(), [2]);
    assert_eq!(s.pin()?.output::<Sample>(subscriber)?, Some(27));
    Ok(())
}

#[test]
fn shared_lower_corners_keep_both_arms_of_a_clean_bridge_after_reopen() -> Result<(), Error> {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let home = monitor(&disk, calls.clone());
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let seeded = s.act(Edit::ops(vec![
        TimetableOp::InsertTrack {
            scope: None,
            calendar: 1,
            support: 1,
        },
        TimetableOp::InsertBookingOnLastTrack {
            position: 1,
            start: 4,
            end: 1,
            area: area(0.),
            marker: false,
        },
        TimetableOp::InsertBookingOnLastTrack {
            position: 2,
            start: 5,
            end: 2,
            area: area(0.),
            marker: false,
        },
        TimetableOp::InsertBookingOnLastTrack {
            position: 3,
            start: 6,
            end: 3,
            area: area(0.),
            marker: false,
        },
    ]))?;
    let (a, c) = (seeded.bookings[0], seeded.bookings[2]);
    worth_query_ops::OpsHome::new(&home).checkpoint()?;
    drop(s);
    drop(home);
    calls.lock().unwrap().clear();
    let home = monitor(&disk, calls.clone());
    let s = home.session(who)?;
    let (_, receipt) = s
        .observe_publication(|session| {
            session.act(Edit::ops(vec![
                TimetableOp::SetBookingEnd { booking: a, end: 4 },
                TimetableOp::SetBookingEnd { booking: c, end: 5 },
            ]))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))?;
    assert_eq!(receipt.derived().dag_waves, 3);
    assert_eq!(*calls.lock().unwrap(), [1, 2, 3]);
    assert_eq!(s.pin()?.output::<Sample>(c)?, Some(11));
    Ok(())
}
