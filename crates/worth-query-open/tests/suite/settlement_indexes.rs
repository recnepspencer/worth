//! A timetable partitions proposals by calendar and track. Each marker
//! resolves just the adjacent starts and the intervals covering its time.
use super::fixture::{config, principal, EDITOR};
use crate::suite::fixture::Ordinal;
use std::sync::{Arc, Mutex};
use worth_query_decl::lowering::WorthProducer;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, SpatialBox, WorthAction,
    WorthBinaryValue, WorthEntity, WorthIndex, WorthProducer, WorthQuery,
};
use worth_query_host::{
    Acted, Draft, Error, Home, InstalledAction, Run, Session, SnapshotRead, MAIN,
};
use worth_query_open::{ExecutionRequestPolicy, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "timetable.track", unique(calendar, support))]
pub struct Track {
    pub calendar: u64,
    pub support: u64,
}

#[derive(WorthEntity)]
#[worth(name="timetable.booking",disclosed_with=Track)]
pub struct Booking {
    pub track: EntityRef<Track>,
    pub position: u64,
    pub start: i64,
    pub end: i64,
    pub area: SpatialBox<2>,
    pub marker: bool,
}

#[derive(WorthEntity)]
#[worth(name="timetable.span",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Span {
    pub track: EntityRef<Track>,
    pub start: i64,
    pub end: i64,
    pub label: u64,
    pub area: SpatialBox<2>,
}

#[derive(WorthEntity)]
#[worth(name="timetable.marker",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Marker {
    pub track: EntityRef<Track>,
    pub time: i64,
}

#[derive(WorthIndex)]
#[worth(name="timetable.windows",on=Span,interval(start,end))]
pub struct Windows;
#[derive(WorthIndex)]
#[worth(name="timetable.starts",on=Span,ordered(start,label))]
pub struct Starts;
#[derive(WorthIndex)]
#[worth(name="timetable.areas",on=Span,spatial(area))]
pub struct Areas;
#[derive(WorthProducer)]
#[worth(name="timetable.assign", subject = Booking, output=u64, emits(Span,Marker), rank=Booking::POSITION, owner=Booking::TRACK, uses(Early), reads(Booking::{AREA, END, MARKER, POSITION, START}, Span::LABEL))]
pub struct Assign;
#[derive(worth_query_decl::WorthReads)]
#[worth(probes(Starts, Windows))]
pub struct AttemptClaims;
type Attempt = crate::suite::Unlisted<AttemptClaims>;

#[derive(WorthProducer)]
#[worth(includes(Attempt), name="timetable.early", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::TRACK), reads_earlier(Span::LABEL), probes_earlier(Windows))]
pub struct Early;
#[derive(WorthProducer)]
#[worth(name="timetable.check", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{AREA, MARKER, TRACK}, Span::LABEL), probes(Areas))]
pub struct Check;
#[derive(WorthProducer)]
#[worth(name="timetable.resolve", subject = Marker, output=Vec<u64>, reads(Marker::{TIME, TRACK}, Span::LABEL), probes(Starts, Windows))]
pub struct Resolve;
#[derive(WorthProducer)]
#[worth(name="timetable.total", subject = Marker, output=u64, uses(Resolve), reads(Marker::{TIME, TRACK}))]
pub struct Total;
#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "timetable.op")]
#[repr(u8)]
pub enum TimetableOp {
    InsertTrack {
        scope: Option<u64>,
        calendar: u64,
        support: u64,
    } = 1,
    InsertBooking {
        scope: Option<u64>,
        track: EntityRef<Track>,
        position: u64,
        start: i64,
        end: i64,
        area: SpatialBox<2>,
        marker: bool,
    } = 2,
    InsertBookingOnTrack {
        track_idx: u64,
        scope: Option<u64>,
        position: u64,
        start: i64,
        end: i64,
        area: SpatialBox<2>,
        marker: bool,
    } = 3,
    SetTrackCalendar {
        track: EntityRef<Track>,
        calendar: u64,
    } = 4,
    SetTrackSupport {
        track: EntityRef<Track>,
        support: u64,
    } = 5,
    SetBookingTrack {
        booking: EntityRef<Booking>,
        track: EntityRef<Track>,
    } = 6,
    SetBookingPosition {
        booking: EntityRef<Booking>,
        position: u64,
    } = 7,
    SetBookingStart {
        booking: EntityRef<Booking>,
        start: i64,
    } = 8,
    SetBookingEnd {
        booking: EntityRef<Booking>,
        end: i64,
    } = 9,
    SetBookingArea {
        booking: EntityRef<Booking>,
        area: SpatialBox<2>,
    } = 10,
    SetBookingMarker {
        booking: EntityRef<Booking>,
        marker: bool,
    } = 11,
    DeleteTrack {
        track: EntityRef<Track>,
    } = 12,
    DeleteBooking {
        booking: EntityRef<Booking>,
    } = 13,
    MoveTrackScope {
        track: EntityRef<Track>,
        scope: u64,
    } = 14,
    InsertBookingOnLastTrack {
        position: u64,
        start: i64,
        end: i64,
        area: SpatialBox<2>,
        marker: bool,
    } = 15,
}

#[derive(Clone, Debug, Default)]
pub struct TimetableOut {
    pub tracks: Vec<EntityRef<Track>>,
    pub bookings: Vec<EntityRef<Booking>>,
}

#[derive(WorthAction)]
#[worth(name = "timetable.edit", writes(Booking, Track))]
pub struct Edit {
    pub limit_units: Option<u64>,
    pub limit_bytes: Option<u64>,
    pub ops: worth_query_decl::BoundedVec<TimetableOp, 4096>,
}

impl Edit {
    pub fn ops(ops: Vec<TimetableOp>) -> Self {
        Self {
            limit_units: None,
            limit_bytes: None,
            ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
        }
    }

    pub fn one(op: TimetableOp) -> Self {
        Self::ops(vec![op])
    }
}

impl<P> InstalledAction<P> for Edit
where
    P: worth_query_decl::lowering::ProgramScope
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Track>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Booking>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, Edit>,
{
    type Output = TimetableOut;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Output, Self::Refusal> {
        use worth_query_ops::OpsDraftAdvancedExt;
        if let (Some(units), Some(bytes)) = (input.limit_units, input.limit_bytes) {
            d.limit_settlement(
                super::fixture::budget(units, bytes),
                worth_query_ops::CancellationSource::new().token(),
            );
        }
        let mut out = TimetableOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                TimetableOp::InsertTrack {
                    scope,
                    calendar,
                    support,
                } => {
                    let row = Track { calendar, support };
                    let id = match scope {
                        Some(s) => d
                            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
                            .insert(row)?,
                        None => d.insert(row)?,
                    };
                    out.tracks.push(id);
                }
                TimetableOp::InsertBooking {
                    scope,
                    track,
                    position,
                    start,
                    end,
                    area,
                    marker,
                } => {
                    let row = Booking {
                        track,
                        position,
                        start,
                        end,
                        area,
                        marker,
                    };
                    let id = match scope {
                        Some(s) => d
                            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
                            .insert(row)?,
                        None => d.insert(row)?,
                    };
                    out.bookings.push(id);
                }
                TimetableOp::InsertBookingOnTrack {
                    track_idx,
                    scope,
                    position,
                    start,
                    end,
                    area,
                    marker,
                } => {
                    let track = out.tracks[usize::try_from(track_idx).unwrap()];
                    let row = Booking {
                        track,
                        position,
                        start,
                        end,
                        area,
                        marker,
                    };
                    let id = match scope {
                        Some(s) => d
                            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
                            .insert(row)?,
                        None => d.insert(row)?,
                    };
                    out.bookings.push(id);
                }
                TimetableOp::SetTrackCalendar { track, calendar } => {
                    d.set(track, Track::CALENDAR, calendar)?
                }
                TimetableOp::SetTrackSupport { track, support } => {
                    d.set(track, Track::SUPPORT, support)?
                }
                TimetableOp::SetBookingTrack { booking, track } => {
                    d.set(booking, Booking::TRACK, track)?
                }
                TimetableOp::SetBookingPosition { booking, position } => {
                    d.set(booking, Booking::POSITION, position)?
                }
                TimetableOp::SetBookingStart { booking, start } => {
                    d.set(booking, Booking::START, start)?
                }
                TimetableOp::SetBookingEnd { booking, end } => d.set(booking, Booking::END, end)?,
                TimetableOp::SetBookingArea { booking, area } => {
                    d.set(booking, Booking::AREA, area)?
                }
                TimetableOp::SetBookingMarker { booking, marker } => {
                    d.set(booking, Booking::MARKER, marker)?
                }
                TimetableOp::DeleteTrack { track } => d.delete(track)?,
                TimetableOp::DeleteBooking { booking } => d.delete(booking)?,
                TimetableOp::MoveTrackScope { track, scope } => {
                    d.move_scope(track, worth_query_decl::ScopeKey::__from_raw_storage(scope))?
                }
                TimetableOp::InsertBookingOnLastTrack {
                    position,
                    start,
                    end,
                    area,
                    marker,
                } => {
                    let track = *out.tracks.last().unwrap();
                    let row = Booking {
                        track,
                        position,
                        start,
                        end,
                        area,
                        marker,
                    };
                    out.bookings.push(d.insert(row)?);
                }
            }
        }
        Ok(out)
    }
}

fn booking_op(track: EntityRef<Track>, position: u64, start: i64, end: i64, x: f64) -> TimetableOp {
    TimetableOp::InsertBooking {
        scope: None,
        track,
        position,
        start,
        end,
        area: area(x),
        marker: false,
    }
}

fn booking_on_op(track_idx: u64, position: u64, start: i64, end: i64, x: f64) -> TimetableOp {
    TimetableOp::InsertBookingOnTrack {
        track_idx,
        scope: None,
        position,
        start,
        end,
        area: area(x),
        marker: false,
    }
}

fn booking_row_op(b: Booking) -> TimetableOp {
    TimetableOp::InsertBooking {
        scope: None,
        track: b.track,
        position: b.position,
        start: b.start,
        end: b.end,
        area: b.area,
        marker: b.marker,
    }
}

fn marker_on_op(track_idx: u64, position: u64, x: f64) -> TimetableOp {
    TimetableOp::InsertBookingOnTrack {
        track_idx,
        scope: None,
        position,
        start: 10,
        end: 10,
        area: area(x),
        marker: true,
    }
}
#[derive(WorthQuery)]
#[worth(name="timetable.markers",from=Marker,public,order_by(time))]
pub struct Markers;
#[worth_query_host::action(name = "timetable.delete_booking", writes(Booking))]
pub fn delete_booking(
    d: &mut worth_query_host::Draft<'_, Timetable, DeleteBooking>,
    row: worth_query_decl::EntityRef<Booking>,
) -> Result<(), worth_query_host::Error> {
    d.delete(row)
}

#[worth_query_host::action(name = "timetable.double_limit_track", writes(Track))]
pub fn double_limit_track(
    d: &mut Draft<'_, Timetable, DoubleLimitTrack>,
    cancel_first: bool,
) -> Result<EntityRef<Track>, Error> {
    use std::num::NonZeroU64;
    use worth_query_host::ExecutionBudget;
    use worth_query_ops::{CancellationSource, OpsDraftAdvancedExt};
    let budget = ExecutionBudget::bounded(NonZeroU64::MAX, NonZeroU64::MAX);
    let source = CancellationSource::new();
    if cancel_first {
        source.cancel();
    }
    d.limit_settlement(budget, source.token());
    d.limit_settlement(budget, CancellationSource::new().token());
    d.insert(Track {
        calendar: 1,
        support: 1,
    })
}

worth_program! {
    pub struct Timetable;
    name:"timetable",


    declare: [Windows,Starts,Areas, Track,Booking,Span,Marker, Early,Assign,Check,Resolve,Total, Edit, DoubleLimitTrack, Markers, DeleteBooking],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

mod dependencies;
mod first_neighbor;
pub(crate) mod footprint;
mod linked_spans;
mod ownership;
mod post_terminal;
mod scalar_cutoff;
mod settlement_plan;
mod sibling_stages;
mod strict_prefix;
mod subscriptions;
mod terminal_rows;
type Calls = Arc<Mutex<Vec<u64>>>;
fn open(disk: &RamDisk, workers: usize, calls: Calls) -> Home<Timetable> {
    open_with_events(disk, workers, calls, Calls::default())
}

fn open_with_events(
    disk: &RamDisk,
    workers: usize,
    calls: Calls,
    events: Calls,
) -> Home<Timetable> {
    timetable(disk, workers, calls, events, false, Calls::default())
}

fn timetable(
    disk: &RamDisk,
    workers: usize,
    calls: Calls,
    events: Calls,
    first: bool,
    runs: Calls,
) -> Home<Timetable> {
    let later_probe = move |reads: &mut worth_query_open::ProducerReads<'_, Attempt>, track| {
        let start = 0;
        if first {
            let _caught = reads
                .probe_first::<Starts>(track, worth_query_host::OrderedProbe::pred((start, 0)));
        } else {
            let _caught = reads.probe::<Windows>(track, start);
        }
    };
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    let runs_early = runs.clone();
    let runs_assign = runs.clone();
    let runs_check = runs.clone();
    let runs_total = runs.clone();
    let runs_resolve = runs;
    worth_query_open::HomeBuilder::<Timetable>::new(RamMedia::new(disk), config().workers(policy))
        .bind_footprint(Booking::POSITION, 1, |rank| {
            worth_query_decl::lowering::Footprint::Keys(vec![rank])
        })
        .bind_producer::<Early>(move |reads, id| {
            runs_early.lock().unwrap().push(0);
            if matches!(reads.rank()?, Some(0 | u64::MAX)) {
                let track = reads.read_field(id, Booking::TRACK)?;
                later_probe(&mut reads.scoped(), track);
            }
            Ok(0)
        })
        .bind_row_producer::<Assign>(move |reads, id, rows| {
            runs_assign.lock().unwrap().push(1);

            let position = reads.read_field(id, Booking::POSITION)?;
            let start = reads.read_field(id, Booking::START)?;
            if reads.read_field(id, Booking::MARKER)? {
                rows.put(Ordinal(start), NewMarker { time: start })?;
            } else {
                rows.put(
                    Ordinal(0),
                    NewSpan {
                        start,
                        end: reads.read_field(id, Booking::END)?,
                        label: position,
                        area: reads.read_field(id, Booking::AREA)?,
                    },
                )?;
            }
            Ok(position)
        })
        .bind_producer::<Check>(move |reads, id| {
            runs_check.lock().unwrap().push(2);
            if !reads.read_field(id, Booking::MARKER)? {
                return Ok(0);
            }
            let track = reads.read_field(id, Booking::TRACK)?;
            let query = reads.read_field(id, Booking::AREA)?;
            calls.lock().unwrap().push(reads.rank()?.unwrap());
            let hits = reads.probe::<Areas>(track, query)?;
            Ok(hits.len() as u64)
        })
        .bind_producer::<Total>(move |reads, id| {
            runs_total.lock().unwrap().push(3);
            let hits = reads.output::<Resolve>(id)?.unwrap_or_default();
            Ok(hits.into_iter().skip(2).sum())
        })
        .bind_producer::<Resolve>(move |reads, id| {
            runs_resolve.lock().unwrap().push(4);
            let track = reads.read_field(id, Marker::TRACK)?;
            let time = reads.read_field(id, Marker::TIME)?;
            events.lock().unwrap().push(time as u64);
            let mut result = Vec::new();
            for probe in [
                worth_query_host::OrderedProbe::pred((time, 0)),
                worth_query_host::OrderedProbe::succ((time, u64::MAX)),
            ] {
                let adjacent = reads.probe::<Starts>(track, probe)?;
                result.push(match adjacent.first() {
                    Some(row) => reads.read_field(*row, Span::LABEL)?,
                    None => 0,
                });
            }
            for row in reads.probe::<Windows>(track, time)? {
                result.push(reads.read_field(row, Span::LABEL)?);
            }
            Ok(result)
        })
        .open()
        .unwrap()
        .0
}

fn area(x: f64) -> SpatialBox<2> {
    SpatialBox::new([x, 0.1], [x + 0.1, 0.2]).unwrap()
}
fn booking(track: EntityRef<Track>, position: u64, start: i64, end: i64, x: f64) -> Booking {
    Booking {
        track,
        position,
        start,
        end,
        area: area(x),
        marker: false,
    }
}
fn marker(track: EntityRef<Track>, position: u64, x: f64) -> Booking {
    Booking {
        marker: true,
        ..booking(track, position, 10, 10, x)
    }
}
fn answer(s: &Session<Timetable>) -> Vec<u64> {
    let pin = s.pin().unwrap();
    let id = pin.query(Markers).unwrap().rows()[0].id().unwrap();
    let value = pin.output::<Resolve>(id).unwrap().unwrap();
    assert_eq!(
        pin.output::<Total>(id).unwrap(),
        Some(value.iter().skip(2).sum())
    );
    value
}

fn journey(workers: usize) -> (Vec<Vec<u64>>, Vec<u8>) {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let home = open(&disk, workers, calls.clone());
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let mut ops = vec![
        TimetableOp::InsertTrack {
            scope: None,
            calendar: 1,
            support: 1,
        },
        TimetableOp::InsertTrack {
            scope: None,
            calendar: 1,
            support: 2,
        },
        booking_on_op(1, 2, 9, 20, 0.1),
        marker_on_op(0, 20, 0.1),
        booking_on_op(0, 30, 12, 20, 0.1),
        booking_on_op(0, 7, 8, 15, 0.1),
        booking_on_op(0, 3, 4, 10, 0.1),
    ];
    for rank in 40..56 {
        ops.push(booking_on_op(0, rank, rank as i64, 100, 0.1));
    }
    let (out, _) = s
        .act(Run::fresh(Edit::ops(ops)))
        .and_then(Acted::executed)
        .unwrap();
    let (track, reader, right, left) = (
        out.tracks[0],
        out.bookings[1],
        out.bookings[2],
        out.bookings[3],
    );
    assert_eq!(s.pin().unwrap().output::<Check>(reader).unwrap(), Some(2));
    assert_eq!(*calls.lock().unwrap(), [20]);
    let mut results = vec![answer(&s)];
    assert_eq!(results[0], [7, 30, 3, 7]);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    let pages = disk.contents("pages/slots.dat").unwrap();
    drop(s);
    drop(home);
    let home = open(&disk, workers, calls.clone());
    let s = home.session(who).unwrap();
    s.act(Run::fresh(DeleteBooking { row: left }))
        .and_then(Acted::executed)
        .unwrap();
    results.push(answer(&s));
    assert_eq!(results[1], [3, 30, 3]);
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(answer(&s), results[0]);
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(answer(&s), results[1]);
    let fork = s.branches().create("alternate").unwrap();
    s.branches().switch(fork).unwrap();
    s.act(Run::fresh(Edit::ops(vec![
        TimetableOp::DeleteBooking { booking: right },
        booking_op(track, 1, 9, 10, 0.1),
    ])))
    .and_then(Acted::executed)
    .unwrap();
    results.push(answer(&s));
    assert_eq!(results[2], [1, 40, 1, 3]);
    s.branches().switch(MAIN).unwrap();
    assert_eq!(answer(&s), results[1]);
    (results, pages)
}

#[test]
fn private_roots_feed_ranked_and_terminal_readers_across_history() {
    let serial = journey(1);
    let parallel = journey(8);
    assert_eq!(serial.0, parallel.0);
    // Includes each settled node's read stamps and probe subscriptions.
    assert!(serial.1 == parallel.1);
}

#[test]
fn later_stage_reads_cannot_be_caught_even_on_an_empty_index() {
    for (rank, first) in [(0, false), (u64::MAX, false), (0, true), (u64::MAX, true)] {
        let home = timetable(
            &RamDisk::new(),
            1,
            Calls::default(),
            Calls::default(),
            first,
            Calls::default(),
        );
        let who = principal(&home, "editor", EDITOR);
        let s = home.session(who).unwrap();
        let before = s.pin().unwrap().commit();
        let result = s.act(Run::fresh(Edit::ops(vec![
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 1,
                support: 1,
            },
            booking_on_op(0, rank, 0, 10, 0.0),
        ])));
        assert!(
            matches!(
                &result,
                Err(__e) if __e.code() == "HOST_PRODUCER_DEFECT"),
            "{result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), before);
    }
}

mod adoption;
mod emitted_totals;
