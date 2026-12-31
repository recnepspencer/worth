//! U₂ publishes a new hit for previously clean V₂. V₂ feeds W₁,
//! which publishes a hit for X₁ while X₂ is still waiting with an
//! already projected extent. Only X's new extent bridges the sentinels.
use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsCommittedExt;

#[derive(WorthEntity)]
#[worth(name="shop.chip",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Chip {
    pub track: EntityRef<Track>,
    pub area: SpatialBox<2>,
}
#[derive(WorthIndex)]
#[worth(name="shop.chips",on=Chip,spatial(area))]
pub struct Chips;

#[derive(WorthProducer)]
#[worth(name="shop.plan", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{END, START, TRACK}))]
pub struct Plan;
#[derive(WorthProducer)]
#[worth(name="shop.shape", subject = Booking, output=i64, emits(Span), rank=Booking::POSITION, owner=Booking::TRACK, footprint=Plan, uses_earlier(Finish), reads(Booking::{START, TRACK}, Span::TRACK), probes_earlier(Areas))]
pub struct Shape;
#[derive(WorthProducer)]
#[worth(name="shop.finish", subject = Booking, output=u64, emits(Chip), rank=Booking::POSITION, owner=Booking::TRACK, footprint=Shape, reads(Booking::{END, TRACK}, Chip::TRACK), probes_earlier(Chips), uses(Shape))]
pub struct Finish;

worth_program! {
    pub struct Parts;
    name:"shop.parts_restart",



    declare: [Areas,Chips, Track,Booking,Span,Chip, Finish,Shape,Plan, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

const U: u64 = 1;
const V: u64 = 2;
const W: u64 = 3;
const X: u64 = 5;

fn parts(disk: &RamDisk, workers: usize, version: u64, log: Calls) -> Home<Parts> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    worth_query_open::HomeBuilder::<Parts>::new(RamMedia::new(disk), config().workers(policy))
        .bind_footprint(Booking::POSITION, 1, |r| {
            Footprint::Keys(vec![if r == W { V } else { r }])
        })
        .bind_stage_footprint::<Shape>(1, |x| Footprint::Keys(vec![x]).into())
        .bind_stage_footprint::<Finish>(version, move |x| {
            log.lock().unwrap().push(x as u64);
            Footprint::Interval {
                low: x,
                high: x + 1,
            }
            .into()
        })
        .bind_producer::<Plan>(|r, _| {
            let rank = r.rank()?.unwrap();
            Ok(if rank == X { W } else { rank })
        })
        .bind_row_producer::<Shape>(|r, id, rows| {
            let track = r.read_field(id, Booking::TRACK)?;
            match r.rank()?.unwrap() {
                W => {
                    let prev = *r.earlier().subjects()?.last().expect("an upstream cut");
                    if r.earlier().output::<Finish>(prev)? == Some(1) {
                        rows.put(
                            Ordinal(0),
                            NewSpan {
                                area: area(30.),
                                start: 0,
                                end: 1,
                                label: 1,
                            },
                        )?;
                    }
                    Ok(70)
                }
                X => {
                    let hits = r.earlier().probe::<Areas>(track, area(30.))?;
                    Ok(if hits.is_empty() { 10 } else { 50 })
                }
                _ => Ok(r.read_field(id, Booking::START)?),
            }
        })
        .bind_row_producer::<Finish>(|r, id, rows| {
            let track = r.read_field(id, Booking::TRACK)?;
            let edit = r.read_field(id, Booking::END)?;
            let x = r.output::<Shape>(id)?.unwrap();
            match r.rank()?.unwrap() {
                U if edit != 0 => {
                    rows.put(Ordinal(0), NewChip { area: area(10.) })?;
                    Ok(1)
                }
                V => Ok(r.earlier().probe::<Chips>(track, area(10.))?.len() as u64),
                _ => Ok(x as u64),
            }
        })
        .open()
        .unwrap()
        .0
}

fn run_restart(workers: usize, version: u64) -> [(usize, usize); 2] {
    let disk = RamDisk::new();
    let log = Calls::default();
    let home = parts(&disk, workers, 1, log.clone());
    let who = principal(&home, "designer", EDITOR);
    let s = home.session(who).unwrap();
    let mut ops = vec![TimetableOp::InsertTrack {
        scope: None,
        calendar: 1,
        support: 1,
    }];
    for (i, start) in [10, 10, 70, 49, 10, 51].into_iter().enumerate() {
        ops.push(TimetableOp::InsertBookingOnLastTrack {
            position: i as u64 + 1,
            start,
            end: 0,
            area: area(0.),
            marker: false,
        });
    }
    let (seeded, _) = s
        .act(Run::fresh(Edit::ops(ops)))
        .and_then(Acted::executed)
        .unwrap();
    let ids = seeded.bookings;
    log.lock().unwrap().clear();
    let (_, _receipt) = s
        .act(Run::fresh(Edit::ops(vec![
            TimetableOp::SetBookingEnd {
                booking: ids[0],
                end: 1,
            },
            TimetableOp::SetBookingEnd {
                booking: ids[4],
                end: 1,
            },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(s.pin().unwrap().output::<Finish>(ids[4]).unwrap(), Some(50));
    // Both U and X were projected before U ran. V and W enter later.
    let images = std::mem::take(&mut *log.lock().unwrap());
    assert_eq!(&images[..2], &[10, 10]);
    assert!(images.contains(&50), "{images:?}");
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(s);
    drop(home);

    let home = parts(&disk, workers, version, log.clone());
    let s = home.session(who).unwrap();
    let endpoints = |label| {
        let (_, edit) = s
            .act(Run::fresh(Edit::ops(vec![
                TimetableOp::SetBookingEnd {
                    booking: ids[3],
                    end: label,
                },
                TimetableOp::SetBookingEnd {
                    booking: ids[5],
                    end: label,
                },
            ])))
            .and_then(Acted::executed)
            .unwrap();
        let report = edit.derived();
        (report.dag_waves, report.dag_nodes_executed)
    };
    let moved = endpoints(2);
    // Reopening a different deployment version rebuilds all six images.
    assert_eq!(log.lock().unwrap().len(), if version == 1 { 2 } else { 8 });
    // Bracket the retired extent [10,11] with [9,10] and [11,12].
    // After the move, an independent label edit must find no bridge.
    s.act(Run::fresh(Edit::ops(vec![
        TimetableOp::SetBookingStart {
            booking: ids[3],
            start: 9,
        },
        TimetableOp::SetBookingStart {
            booking: ids[5],
            start: 11,
        },
    ])))
    .and_then(Acted::executed)
    .unwrap();
    [moved, endpoints(3)]
}

#[test]
fn a_mid_wave_restart_persists_the_same_bridge_as_a_fresh_projection() {
    for workers in [1, 4] {
        let persisted = run_restart(workers, 1);
        assert_eq!(persisted, [(2, 2), (1, 2)]);
        assert_eq!(persisted, run_restart(workers, 2));
    }
}
