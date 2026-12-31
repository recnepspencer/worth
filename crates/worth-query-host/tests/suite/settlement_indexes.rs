//! A timetable partitions proposals by calendar and track. Each marker
//! resolves just the adjacent starts and the intervals covering its time.
use super::fixture::{config, principal, EDITOR};
use crate::suite::fixture::Ordinal;
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, IndexProbe, RebacPolicy, SpatialBox, Value,
    WorthAction, WorthManagedIndex, WorthMultikeyIndex, WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, Error, ExecutionRequestPolicy, Home, ProducerDefect, RamDisk, RamMedia, Run, Session,
    SnapshotRead, Stop, MAIN,
};

#[derive(WorthSchema)]
#[worth(entity = "timetable.track", unique(calendar, support))]
pub struct Track {
    pub calendar: u64,
    pub support: u64,
}

#[derive(WorthSchema)]
#[worth(entity="timetable.booking",disclosed_with=Track)]
pub struct Booking {
    pub track: EntityRef<Track>,
    pub position: u64,
    pub start: i64,
    pub end: i64,
    pub area: SpatialBox<2>,
    pub marker: bool,
}

#[derive(WorthSchema)]
#[worth(entity="timetable.span",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Span {
    pub track: EntityRef<Track>,
    pub start: i64,
    pub end: i64,
    pub label: u64,
    pub area: SpatialBox<2>,
}

#[derive(WorthSchema)]
#[worth(entity="timetable.marker",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Marker {
    pub track: EntityRef<Track>,
    pub time: i64,
}

#[derive(WorthManagedIndex)]
#[worth(index="timetable.windows",on=Span,interval(start,end))]
pub struct Windows;
#[derive(WorthManagedIndex)]
#[worth(index="timetable.starts",on=Span,ordered(start,label))]
pub struct Starts;
#[derive(WorthMultikeyIndex)]
#[worth(index="timetable.areas",on=Span,spatial(area))]
pub struct Areas;
#[derive(WorthProducer)]
#[worth(producer="timetable.assign", subject = Booking, output=u64, emits(Span,Marker), rank=Booking::POSITION, owner=Booking::TRACK, uses(Early), reads(Booking::{AREA, END, MARKER, POSITION, START}, Span::LABEL))]
pub struct Assign;
#[derive(worth_query_decl::WorthReads)]
#[worth(probes(Starts, Windows))]
pub struct AttemptClaims;
type Attempt = crate::suite::Unlisted<AttemptClaims>;

#[derive(WorthProducer)]
#[worth(includes(Attempt), producer="timetable.early", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::TRACK), reads_earlier(Span::LABEL), probes_earlier(Windows))]
pub struct Early;
#[derive(WorthProducer)]
#[worth(producer="timetable.check", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{AREA, MARKER, TRACK}, Span::LABEL), probes(Areas))]
pub struct Check;
#[derive(WorthProducer)]
#[worth(producer="timetable.resolve", subject = Marker, output=Vec<u64>, reads(Marker::{TIME, TRACK}, Span::LABEL), probes(Starts, Windows))]
pub struct Resolve;
#[derive(WorthProducer)]
#[worth(producer="timetable.total", subject = Marker, output=u64, uses(Resolve), reads(Marker::{TIME, TRACK}))]
pub struct Total;
#[derive(WorthAction)]
#[worth(action = "timetable.edit", writes(Booking, Track))]
pub struct Edit {}
#[derive(WorthQuery)]
#[worth(query="timetable.markers",from=Marker,public,order_by(time))]
pub struct Markers;
worth_program! {
    pub struct Timetable;
    name:"timetable",
    entities:[Track,Booking,Span,Marker],
    indexes:[Windows,Starts,Areas],
    actions:[Edit],
    producers:[Early,Assign,Check,Resolve,Total],
    queries:[Markers],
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
    let later_probe = move |reads: &mut worth_query_host::ProducerReads<'_, Attempt>, track| {
        let start = 0;
        if first {
            let _caught = reads.probe_first::<Starts>(
                track,
                &IndexProbe::pred([Value::Int(start), Value::UInt(0)]),
            );
        } else {
            let _caught = reads.probe::<Windows>(track, &IndexProbe::Stab(Value::Int(start)));
        }
    };
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    let runs_early = runs.clone();
    let runs_assign = runs.clone();
    let runs_check = runs.clone();
    let runs_total = runs.clone();
    let runs_resolve = runs;
    Home::<Timetable>::builder(RamMedia::new(disk), config().workers(policy))
        .footprint(Booking::POSITION, |rank| {
            worth_query_decl::Footprint::Keys(vec![rank])
        })
        .produce::<Early>(move |reads, id| {
            runs_early.lock().unwrap().push(0);
            if matches!(reads.rank()?, Some(0 | u64::MAX)) {
                let track = reads.field(id, Booking::TRACK)?;
                later_probe(&mut reads.scoped(), track);
            }
            Ok(0)
        })
        .produce_rows::<Assign>(move |reads, id, rows| {
            runs_assign.lock().unwrap().push(1);

            let position = reads.field(id, Booking::POSITION)?;
            let start = reads.field(id, Booking::START)?;
            if reads.field(id, Booking::MARKER)? {
                rows.put(Ordinal(start), NewMarker { time: start })?;
            } else {
                rows.put(
                    Ordinal(0),
                    NewSpan {
                        start,
                        end: reads.field(id, Booking::END)?,
                        label: position,
                        area: reads.field(id, Booking::AREA)?,
                    },
                )?;
            }
            Ok(position)
        })
        .produce::<Check>(move |reads, id| {
            runs_check.lock().unwrap().push(2);
            if !reads.field(id, Booking::MARKER)? {
                return Ok(0);
            }
            let track = reads.field(id, Booking::TRACK)?;
            let query = IndexProbe::overlapping(reads.field(id, Booking::AREA)?).unwrap();
            calls.lock().unwrap().push(reads.rank()?.unwrap());
            let hits = reads.probe::<Areas>(track, &query)?;
            Ok(hits.len() as u64)
        })
        .produce::<Total>(move |reads, id| {
            runs_total.lock().unwrap().push(3);
            let hits = reads.output::<Resolve>(id)?.unwrap_or_default();
            Ok(hits.into_iter().skip(2).sum())
        })
        .produce::<Resolve>(move |reads, id| {
            runs_resolve.lock().unwrap().push(4);
            let track = reads.field(id, Marker::TRACK)?;
            let time = reads.field(id, Marker::TIME)?;
            events.lock().unwrap().push(time as u64);
            let mut result = Vec::new();
            for probe in [
                IndexProbe::pred([Value::Int(time), Value::UInt(0)]),
                IndexProbe::succ([Value::Int(time), Value::UInt(u64::MAX)]),
            ] {
                let adjacent = reads.probe::<Starts>(track, &probe)?;
                result.push(match adjacent.first() {
                    Some(row) => reads.field(*row, Span::LABEL)?,
                    None => 0,
                });
            }
            for row in reads.probe::<Windows>(track, &IndexProbe::Stab(Value::Int(time)))? {
                result.push(reads.field(row, Span::LABEL)?);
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
    let value = pin.produced::<Resolve>(id).unwrap().unwrap();
    assert_eq!(
        pin.produced::<Total>(id).unwrap(),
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
    let ((track, reader, left, right), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let other = d.insert(Track {
                calendar: 1,
                support: 2,
            })?;
            d.insert(booking(other, 2, 9, 20, 0.1))?;
            let reader = d.insert(marker(track, 20, 0.1))?;
            let right = d.insert(booking(track, 30, 12, 20, 0.1))?;
            let left = d.insert(booking(track, 7, 8, 15, 0.1))?;
            d.insert(booking(track, 3, 4, 10, 0.1))?;
            for rank in 40..56 {
                d.insert(booking(track, rank, rank as i64, 100, 0.1))?;
            }
            Ok((track, reader, left, right))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(s.pin().unwrap().produced::<Check>(reader).unwrap(), Some(2));
    assert_eq!(*calls.lock().unwrap(), [20]);
    let mut results = vec![answer(&s)];
    assert_eq!(results[0], [7, 30, 3, 7]);
    home.checkpoint().unwrap();
    let pages = disk.contents("pages/slots.dat").unwrap();
    drop(s);
    drop(home);
    let home = open(&disk, workers, calls.clone());
    let s = home.session(who).unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.delete(left))
        .and_then(Acted::executed)
        .unwrap();
    results.push(answer(&s));
    assert_eq!(results[1], [3, 30, 3]);
    s.undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(answer(&s), results[0]);
    s.redo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(answer(&s), results[1]);
    let fork = s.branches().create("alternate").unwrap();
    s.branches().switch(fork).unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.delete(right)?;
        d.insert(booking(track, 1, 9, 10, 0.1))
    })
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
        let result = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(booking(track, rank, 0, 10, 0.0))
        });
        assert!(
            matches!(
                &result,
                Err(Error::ProducerDefect {
                    defect: ProducerDefect::Undeclared,
                    ..
                })
            ),
            "{result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), before);
    }
}

mod emitted_totals;

#[test]
fn adopting_ranked_emissions_wakes_history_once_without_running_any_stage() {
    let disk = RamDisk::new();
    let runs = Calls::default();
    let open = || {
        timetable(
            &disk,
            1,
            Calls::default(),
            Calls::default(),
            false,
            runs.clone(),
        )
    };
    let take = || std::mem::take(&mut *runs.lock().unwrap());
    let home = open();
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let (left, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(marker(track, 20, 0.1))?;
            d.insert(booking(track, 7, 8, 15, 0.1))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(answer(&s), [7, 0, 7]);
    // Count every user producer, including speculative calls.
    let mut phases = vec![take()];
    let mut stream = s.changes().unwrap();
    let before = s.branch_head().unwrap();
    let gesture = s.begin_gesture().unwrap();
    for start in [9, 11] {
        gesture
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                d.set(left, Booking::START, start)
            })
            .and_then(Acted::executed)
            .unwrap();
        phases.push(take());
    }
    let stats = home.diagnostics();
    let executions = || {
        [
            stats
                .settlement_stats::<Assign>(None)
                .unwrap()
                .settlement
                .executions,
            stats
                .settlement_stats::<Check>(None)
                .unwrap()
                .settlement
                .executions,
            stats
                .settlement_stats::<Resolve>(None)
                .unwrap()
                .settlement
                .executions,
            stats
                .settlement_stats::<Total>(None)
                .unwrap()
                .settlement
                .executions,
            stats
                .settlement_stats::<Early>(None)
                .unwrap()
                .settlement
                .executions,
        ]
    };
    let before_adoption = executions();
    let receipt = gesture.adopt_with_summary("Move booking").unwrap();
    assert_eq!(executions(), before_adoption);
    phases.push(take());
    assert_eq!(answer(&s), [0, 7]);
    assert!(matches!(
        stream.poll().unwrap(),
        worth_query_host::Frame::Delta(_)
    ));
    assert_eq!(stream.poll().unwrap(), worth_query_host::Frame::Quiet);
    let log = s.commit_log(None, 1).unwrap();
    assert_eq!(Some(log.records()[0].commit()), receipt.commit());
    assert_eq!(log.records()[0].summary(), "Move booking");
    assert!(s.undo(&before).is_err());
    s.undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(answer(&s), [7, 0, 7]);
    s.redo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(answer(&s), [0, 7]);
    phases.push(take());
    drop(stream);
    drop(s);
    drop(home);
    let home = open();
    assert_eq!(answer(&home.session(who).unwrap()), [0, 7]);
    phases.push(take());
    assert_eq!(
        phases.iter().map(Vec::len).collect::<Vec<_>>(),
        // Base, two drags, adoption, undo/redo and cold reopen.
        [8, 2, 3, 0, 0, 0],
        "{phases:?}"
    );
}

#[test]
fn draft_settlement_stop_survives_a_second_limit_and_releases_the_unique_key() {
    use std::num::NonZeroU64;
    use worth_query_host::{CancellationSource, ExecutionBudget, ExecutionStop};
    let home = open(&RamDisk::new(), 2, Calls::default());
    let who = principal(&home, "editor", EDITOR);
    let session = home.session(who).unwrap();
    let source = CancellationSource::new();
    let budget = ExecutionBudget::bounded(NonZeroU64::MAX, NonZeroU64::MAX);
    let write = |stop: &CancellationSource| {
        session
            .act::<Edit, _>(Run::Fresh, who, None, |draft| {
                draft.limit_settlement(budget, stop.token());
                draft.limit_settlement(budget, CancellationSource::new().token());
                draft.insert(Track {
                    calendar: 1,
                    support: 1,
                })
            })
            .and_then(Acted::executed)
    };
    source.cancel();
    assert_eq!(
        write(&source).err().unwrap().interruption(),
        Some(Stop::Execution(ExecutionStop::Cancelled))
    );
    write(&CancellationSource::new()).unwrap();
}
