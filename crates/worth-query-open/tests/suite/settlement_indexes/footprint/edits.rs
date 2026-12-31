//! Compare the same probes and keyed rows against strict serial execution.
use super::*;
use worth_query_decl::lowering::{Action, Declares, Entity, Producer};
use worth_query_decl::{lowering::Emits, WorthProgram};
use worth_query_host::SnapshotRead;
use worth_query_open::{ProducerReads, ProducerStop, RowSet};
use worth_query_ops::OpsCommittedExt;

pub(super) type Visits = Arc<Mutex<Vec<(u64, i64)>>>;

#[derive(WorthProducer)]
#[worth(name="schedule.area", subject = Booking, output=SpatialBox<2>, rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::AREA))]
pub struct ResolveArea;

#[derive(WorthProducer)]
#[worth(name="schedule.reserve", subject = Booking, output=u64, emits(Span), rank=Booking::POSITION, owner=Booking::TRACK, footprint=ResolveArea, reads(Booking::{END, TRACK}, Span::LABEL), probes_earlier(Areas), uses(ResolveArea))]
pub struct Reserve;

worth_program! {
    pub struct Schedule;
    name:"schedule.spans",



    declare: [Areas, Track,Booking,Span, ResolveArea,Reserve, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn bounds(a: f64, b: f64) -> SpatialBox<2> {
    SpatialBox::new([a, 0.0], [b, 1.0]).unwrap()
}

fn spatial(b: SpatialBox<2>) -> Footprint {
    let [a, c] = b.min();
    let [x, y] = b.max();
    Footprint::SpatialBox3D {
        scope: None,
        min: [a, c, 0.],
        max: [x, y, 1.],
    }
}

pub(super) fn reserve<
    W: WorthProducer
        + Emits<Span>
        + worth_query_decl::lowering::ReadsField<Booking, <Booking as worth_query_decl::lowering::GroupField<{ Booking::END.position() }>>::Marker>
        + worth_query_decl::lowering::ReadsField<Booking, <Booking as worth_query_decl::lowering::GroupField<{ Booking::TRACK.position() }>>::Marker>
        + worth_query_decl::lowering::ReadsField<Span, <Span as worth_query_decl::lowering::GroupField<{ Span::LABEL.position() }>>::Marker>
        + worth_query_decl::lowering::Ranked
        + worth_query_decl::lowering::ProbesEarlier<Areas>,
>(
    r: &mut ProducerReads<'_, W>,
    id: EntityRef<Booking>,
    rows: &mut RowSet<W>,
    area: SpatialBox<2>,
    calls: &Visits,
) -> Result<u64, ProducerStop>{
    let track = r.read_field(id, Booking::TRACK)?;
    let mut label = r.read_field(id, Booking::END)? as u64;
    let rank = r.rank()?.unwrap();
    calls.lock().unwrap().push((rank, area.min()[0] as i64));
    for hit in r.earlier().probe::<Areas>(track, area)? {
        label += r.read_field(hit, Span::LABEL)?;
    }
    rows.put(
        Ordinal(0),
        NewSpan {
            area,
            label,
            start: 0,
            end: 10,
        },
    )?;
    Ok(label)
}

fn staged(disk: &RamDisk, workers: usize, calls: Visits) -> Home<Schedule> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    let builder = worth_query_open::HomeBuilder::<Schedule>::new(
        RamMedia::new(disk),
        config().workers(policy),
    )
    .bind_footprint(Booking::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
    .bind_stage_footprint::<Reserve>(1, |b| spatial(b).into())
    .bind_producer::<ResolveArea>(|r, id| Ok(r.read_field(id, Booking::AREA)?));
    builder
        .bind_row_producer::<Reserve>(move |r, id, rows| {
            let area = r.output::<ResolveArea>(id)?.unwrap();
            Ok(reserve(r, id, rows, area, &calls)?)
        })
        .open()
        .unwrap()
        .0
}

pub(super) fn opening(disk: &RamDisk, dag: bool, calls: Visits) -> Home<Model> {
    let policy = if dag {
        ExecutionRequestPolicy::Automatic(8.try_into().unwrap())
    } else {
        ExecutionRequestPolicy::Serial
    };
    let builder =
        worth_query_open::HomeBuilder::<Model>::new(RamMedia::new(disk), config().workers(policy));
    let builder = if dag {
        builder.bind_footprint(Booking::AREA, 1, spatial)
    } else {
        // v2-guard: global-footprint compare spatial edits against a fully ordered reference
        builder.bind_footprint(Booking::POSITION, 1, |_| Footprint::All)
    };
    builder
        .bind_row_producer::<Pocket>(move |r, id, rows| {
            let area = r.read_field(id, Booking::AREA)?;
            Ok(reserve(r, id, rows, area, &calls)?)
        })
        .open()
        .unwrap()
        .0
}

#[derive(Clone, Copy)]
enum EditKind {
    Move,
    Shrink,
    Vacate,
    Retract,
    Pair,
    Single,
}
enum Plan {
    Serial,
    Authored,
    Derived,
}

struct Outcome {
    labels: Vec<u64>,
    waves: usize,
    visits: Vec<(u64, i64)>,
}

fn run(kind: EditKind, dag: bool, cold: bool) -> Vec<u64> {
    exercise::<Model, Pocket>(
        kind,
        cold,
        |disk, calls| opening(disk, dag, calls),
        if dag { Plan::Authored } else { Plan::Serial },
    )
    .labels
}

fn exercise<P, W>(
    kind: EditKind,
    cold: bool,
    open: impl Fn(&RamDisk, Visits) -> Home<P>,
    plan: Plan,
) -> Outcome
where
    P: WorthProgram
        + Declares<Producer, W>
        + Declares<Entity, Track>
        + Declares<Entity, Booking>
        + Declares<Action, Edit>,
    W: worth_query_decl::lowering::SettledProducer<Subject = Booking, Output = u64>,
{
    let disk = RamDisk::new();
    let calls = Visits::default();
    let home = open(&disk, calls.clone());
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let boxes = match kind {
        EditKind::Move | EditKind::Shrink => vec![(1, 0., 5.), (7, 4., 6.)],
        EditKind::Vacate => vec![(1, 0., 1.), (2, 4., 5.)],
        EditKind::Pair | EditKind::Retract => vec![(1, 0., 2.), (2, 1., 4.), (3, 3., 6.)],
        EditKind::Single => vec![(1, 0., 2.), (2, 1., 4.), (3, 3., 6.), (4, 1.5, 8.)],
    };
    let mut ops = vec![TimetableOp::InsertTrack {
        scope: None,
        calendar: 1,
        support: 1,
    }];
    for (rank, a, b) in boxes {
        ops.push(TimetableOp::InsertBookingOnLastTrack {
            position: rank,
            start: 0,
            end: 1,
            area: bounds(a, b),
            marker: false,
        });
    }
    let (seeded, _) = s
        .act(Run::fresh(Edit::ops(ops)))
        .and_then(Acted::executed)
        .unwrap();
    let items = seeded.bookings;
    drop(s);
    let home = if cold {
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        drop(home);
        open(&disk, calls.clone())
    } else {
        home
    };
    let s = home.session(who).unwrap();
    calls.lock().unwrap().clear();
    let edit_ops = match kind {
        EditKind::Move | EditKind::Shrink => {
            let x = if matches!(kind, EditKind::Move) {
                10.
            } else {
                0.
            };
            vec![
                TimetableOp::SetBookingArea {
                    booking: items[0],
                    area: bounds(x, x + 1.),
                },
                TimetableOp::SetBookingEnd {
                    booking: items[1],
                    end: 2,
                },
            ]
        }
        EditKind::Vacate => vec![
            TimetableOp::SetBookingArea {
                booking: items[0],
                area: bounds(10., 11.),
            },
            TimetableOp::SetBookingArea {
                booking: items[1],
                area: bounds(0., 1.),
            },
            TimetableOp::SetBookingEnd {
                booking: items[1],
                end: 2,
            },
        ],
        EditKind::Retract => vec![
            TimetableOp::SetBookingArea {
                booking: items[0],
                area: bounds(10., 11.),
            },
            TimetableOp::SetBookingEnd {
                booking: items[2],
                end: 3,
            },
        ],
        EditKind::Pair => vec![
            TimetableOp::SetBookingEnd {
                booking: items[0],
                end: 2,
            },
            TimetableOp::SetBookingEnd {
                booking: items[2],
                end: 3,
            },
        ],
        EditKind::Single => vec![TimetableOp::SetBookingEnd {
            booking: items[0],
            end: 2,
        }],
    };
    let (_, receipt) = s
        .act(Run::fresh(Edit::ops(edit_ops)))
        .and_then(Acted::executed)
        .unwrap();
    let report = receipt.derived();
    let visits = calls.lock().unwrap().clone();
    if !matches!(plan, Plan::Serial) {
        if matches!(plan, Plan::Authored) {
            assert_eq!(report.footprint_updates, items.len());
        }
        assert_eq!(
            report.dag_waves,
            items.len() + usize::from(matches!(plan, Plan::Derived))
        );
        assert_eq!(visits.len(), items.len());
        assert!(visits.windows(2).all(|pair| pair[0].0 < pair[1].0));
    }
    let pin = s.pin().unwrap();
    let labels = items
        .into_iter()
        .map(|id| pin.output::<W>(id).unwrap().unwrap())
        .collect();
    Outcome {
        labels,
        waves: report.dag_waves,
        visits,
    }
}

fn differential(kind: EditKind, expected: &[u64]) {
    for cold in [false, true] {
        let serial = run(kind, false, cold);
        assert_eq!(serial, expected);
        assert_eq!(run(kind, true, cold), serial);
    }
}
#[test]
fn moving_a_box_away_releases_its_previous_reader_after_retraction() {
    differential(EditKind::Move, &[1, 2]);
}
#[test]
fn shrinking_a_box_orders_readers_of_its_removed_region() {
    differential(EditKind::Shrink, &[1, 2]);
}
#[test]
fn editing_both_ends_waits_for_the_clean_intermediate() {
    differential(EditKind::Pair, &[2, 3, 6]);
}
#[test]
fn a_forked_wake_waits_for_the_newly_dirty_middle_reader() {
    differential(EditKind::Single, &[2, 3, 4, 10]);
}

fn compare(kind: EditKind, expected: &[u64]) {
    for cold in [false, true] {
        let serial = run(kind, false, cold);
        assert_eq!(serial, expected);
        for workers in [1, 8] {
            let outcome = exercise::<Schedule, Reserve>(
                kind,
                cold,
                |disk, calls| staged(disk, workers, calls),
                Plan::Derived,
            );
            assert_eq!(outcome.labels, serial);
        }
    }
}

#[test]
fn readers_wait_for_moved_and_shrunken_spans_to_leave_the_index() {
    compare(EditKind::Move, &[1, 2]);
    compare(EditKind::Shrink, &[1, 2]);
}

#[test]
fn moving_into_a_vacated_box_sees_the_retracted_index() {
    compare(EditKind::Vacate, &[1, 2]);
}

#[test]
fn retraction_wakes_the_clean_middle_before_its_dirty_successor() {
    compare(EditKind::Retract, &[1, 1, 4]);
}

pub(super) fn vacated() -> ([i64; 3], usize) {
    let outcome = exercise::<Schedule, Reserve>(
        EditKind::Vacate,
        true,
        |disk, calls| staged(disk, 8, calls),
        Plan::Derived,
    );
    (
        [
            outcome.visits[0].1,
            outcome.visits[1].1,
            outcome.labels[1] as i64,
        ],
        outcome.waves,
    )
}

// A deleted root's posting is retired as its deletion commits, before
// planning. A stale posting would bridge the disjoint survivors around it.
fn delete_between(dag: bool, cold: bool) -> (Vec<u64>, usize) {
    let disk = RamDisk::new();
    let open = |disk: &RamDisk| opening(disk, dag, Visits::default());
    let home = open(&disk);
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let mut ops = vec![TimetableOp::InsertTrack {
        scope: None,
        calendar: 1,
        support: 1,
    }];
    for (rank, a, b) in [(1, 0., 2.), (2, 1., 4.), (3, 3., 6.)] {
        ops.push(TimetableOp::InsertBookingOnLastTrack {
            position: rank,
            start: 0,
            end: 1,
            area: bounds(a, b),
            marker: false,
        });
    }
    let (seeded, _) = s
        .act(Run::fresh(Edit::ops(ops)))
        .and_then(Acted::executed)
        .unwrap();
    let items = seeded.bookings;
    drop(s);
    let home = if cold {
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        drop(home);
        open(&disk)
    } else {
        home
    };
    let s = home.session(who).unwrap();
    let (_, receipt) = s
        .act(Run::fresh(Edit::ops(vec![
            TimetableOp::DeleteBooking { booking: items[1] },
            TimetableOp::SetBookingEnd {
                booking: items[0],
                end: 2,
            },
            TimetableOp::SetBookingEnd {
                booking: items[2],
                end: 3,
            },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let labels = [items[0], items[2]]
        .into_iter()
        .map(|id| pin.output::<Pocket>(id).unwrap().unwrap())
        .collect();
    (labels, receipt.derived().dag_waves)
}

#[test]
fn a_deleted_root_never_bridges_its_disjoint_survivors() {
    for cold in [false, true] {
        let (serial, _) = delete_between(false, cold);
        assert_eq!(delete_between(true, cold), (serial, 1), "cold {cold}");
    }
}
