//! The origin controls the spacing and orientation of fixed local offsets.
//! Only the first producer sees the origin. The second reads earlier
//! results exactly when the projected unit boxes intersect.

mod conformance;
mod history;
use super::*;
use worth_query_host::SnapshotRead;

#[derive(WorthProducer)]
#[worth(name="schedule.resolve", subject = Booking, output=i64, rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{END, MARKER, START}))]
pub struct ResolveOffset;
#[derive(WorthProducer)]
#[worth(name="schedule.occupy", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, footprint=ResolveOffset, reads(Booking::{AREA, MARKER}), uses(ResolveOffset), uses_earlier(Occupy))]
pub struct Occupy;
worth_program! {
    pub struct Layout;
    name:"schedule.layout",



    declare: [Track,Booking, Occupy,ResolveOffset, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn layout(
    disk: &RamDisk,
    workers: usize,
    n: usize,
    counts: Arc<Counts>,
    version: u64,
) -> Home<Layout> {
    let project = counts.clone();
    worth_query_open::HomeBuilder::<Layout>::new(
        RamMedia::new(disk),
        config().workers(ExecutionRequestPolicy::Automatic(
            workers.try_into().unwrap(),
        )),
    )
    .bind_footprint(Booking::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
    .bind_stage_footprint::<Occupy>(version, move |x| {
        project.layers.fetch_add(1, SeqCst);
        if version == 3 {
            return Footprint::Interval {
                low: x,
                high: x + 1,
            }
            .into();
        }
        let low = if version == 2 { x * 2 } else { x };
        Footprint::SpatialBox3D {
            scope: None,
            min: [low as f64, 0., 0.],
            max: [(low + 1) as f64, 1., 1.],
        }
        .into()
    })
    .bind_producer::<ResolveOffset>(|r, id| {
        let Some(&origin) = r.earlier().subjects()?.first() else {
            return Ok(-10);
        };
        let spacing = r.read_field(origin, Booking::START)?;
        let rotated = r.read_field(origin, Booking::MARKER)?;
        let local = r.read_field(id, Booking::START)?;
        let x = (2 - local) * (3 - spacing) + 3 * local;
        let y = r.read_field(id, Booking::END)?;
        Ok(if rotated { -y } else { x })
    })
    .bind_producer::<Occupy>(move |r, id| {
        let rank = r.rank()?.unwrap();
        counts.calls.lock().unwrap().push(rank);
        if workers == 8 && n >= 4 && rank > 0 {
            counts.gate.rendezvous(4);
        }
        let at = r.output::<ResolveOffset>(id)?.unwrap();
        // A label edit can wake the endpoints without moving the
        // intervening source image.
        let mut result = rank + u64::from(r.read_field(id, Booking::AREA)?.min()[0] > 10.);
        if let Some(&previous) = r.earlier().subjects()?.last() {
            let prior = r.output::<ResolveOffset>(previous)?.unwrap();
            if !r.read_field(id, Booking::MARKER)? && at.abs_diff(prior) <= 1 {
                result += r
                    .earlier()
                    .output::<Occupy>(previous)?
                    .expect("a settled predecessor");
            }
        }
        Ok(result)
    })
    .open()
    .unwrap()
    .0
}

type Id = EntityRef<Booking>;

fn seed(home: &Home<Layout>, n: usize) -> (Session<Layout>, Vec<Id>, DerivedReport) {
    let who = principal(home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let mut ops = vec![
        TimetableOp::InsertTrack {
            scope: None,
            calendar: 1,
            support: 1,
        },
        TimetableOp::InsertBookingOnLastTrack {
            position: 0,
            start: 3,
            end: 0,
            area: area(0.),
            marker: false,
        },
    ];
    for i in 0..n as i64 {
        ops.push(TimetableOp::InsertBookingOnLastTrack {
            position: 1 + i as u64,
            start: i,
            end: -8 - i,
            area: area(0.),
            // A marker reserves its extent without consuming its predecessor.
            marker: n == 3 && i == 1,
        });
    }
    let (seeded, c) = s
        .observe_publication(|session| session.act(Edit::ops(ops)))
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    (s, seeded.bookings.into_iter().collect(), c.derived())
}

fn observe(s: &Session<Layout>, ids: &[Id]) -> [i64; 3] {
    let pin = s.pin().unwrap();
    [
        pin.output::<ResolveOffset>(ids[1]).unwrap().unwrap(),
        pin.output::<ResolveOffset>(ids[2]).unwrap().unwrap(),
        pin.output::<Occupy>(ids[2]).unwrap().unwrap() as i64,
    ]
}

fn change(
    s: &Session<Layout>,
    origin: Id,
    rotate: bool,
    active: bool,
) -> Result<DerivedReport, Error> {
    let op = if rotate {
        TimetableOp::SetBookingMarker {
            booking: origin,
            marker: active,
        }
    } else {
        TimetableOp::SetBookingStart {
            booking: origin,
            start: if active { 1 } else { 3 },
        }
    };
    let (_, c) = s
        .observe_publication(|session| session.act(Edit::one(op)))
        .map(|(made, receipt)| (made, receipt.unwrap()))?;
    Ok(c.derived())
}

fn assert_plan(report: DerivedReport, counts: &Counts, waves: usize) {
    // One prerequisite wave, followed by the consumer frontiers.
    assert_eq!(report.dag_waves, 1 + waves);
    assert_eq!(report.dag_nodes_executed, 4);
    let mut calls = std::mem::take(&mut *counts.calls.lock().unwrap());
    calls.sort_unstable();
    assert_eq!(calls, [1, 2]);
    assert_eq!(counts.layers.swap(0, SeqCst), 2);
}

#[test]
fn resizing_only_the_origin_replans_both_unchanged_offsets() {
    for workers in [1, 8] {
        let counts = Arc::<Counts>::default();
        let home = layout(&RamDisk::new(), workers, 2, counts.clone(), 1);
        let (s, ids, _) = seed(&home, 2);
        assert_eq!(observe(&s, &ids), [0, 3, 2]);
        counts.calls.lock().unwrap().clear();
        counts.layers.store(0, SeqCst);
        assert_plan(change(&s, ids[0], false, true).unwrap(), &counts, 2);
        assert_eq!(observe(&s, &ids), [4, 5, 3]);
        // The old intersection still orders the edit that retracts it.
        assert_plan(change(&s, ids[0], false, false).unwrap(), &counts, 2);
        assert_eq!(observe(&s, &ids), [0, 3, 2]);
    }
}

#[test]
fn independent_consumers_overlap_after_resolution_and_checkpoint_identically() {
    let run = |workers| {
        let disk = RamDisk::new();
        let counts = Arc::<Counts>::default();
        let home = layout(&disk, workers, 6, counts.clone(), 1);
        let (_, _, report) = seed(&home, 6);
        assert_eq!((report.dag_waves, report.dag_nodes_executed), (2, 14));
        let mut calls = counts.calls.lock().unwrap().clone();
        calls.sort_unstable();
        assert_eq!(calls, [0, 1, 2, 3, 4, 5, 6]);
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        disk.contents("pages/slots.dat").unwrap()
    };
    assert_eq!(run(1), run(8));
}

#[test]
fn underreported_intersection_waits_for_the_upstream_edit() {
    for workers in [1, 8] {
        let home = layout(&RamDisk::new(), workers, 2, Arc::default(), 2);
        let (s, ids, _) = seed(&home, 2);
        change(&s, ids[0], true, true).unwrap();
        assert_eq!(observe(&s, &ids), [8, 9, 3]);
    }
}

#[test]
fn a_stage_projection_tracks_the_source_and_requires_registration() {
    let make = || {
        worth_query_open::HomeBuilder::<Layout>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_producer::<ResolveOffset>(|r, id| Ok(r.read_field(id, Booking::START)?))
            .bind_producer::<Occupy>(|_, _| Ok(0))
    };
    assert!(make().open().is_err());
    let home = make()
        .bind_footprint(Booking::POSITION, 1, |rank| {
            worth_query_decl::lowering::Footprint::Keys(vec![rank])
        })
        .bind_stage_footprint::<Occupy>(1, |x| Footprint::Interval { low: x, high: x }.into())
        .open()
        .unwrap()
        .0;
    let (s, ids, initial) = seed(&home, 2);
    // Three disjoint roots and three distinct offsets take one wave each.
    assert_eq!(initial.dag_waves, 2);
    let report = change(&s, ids[0], false, true).unwrap();
    assert_eq!(report.dag_nodes_executed, 2);
    assert_eq!(report.dag_waves, 2);
}
