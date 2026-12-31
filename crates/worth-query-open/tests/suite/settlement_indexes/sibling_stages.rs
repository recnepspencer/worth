//! A booking either supplies a time window or schedules two independent checks.
//! Each check publishes a segment, then resolves its own event against segments.
use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsCommittedExt;

#[derive(WorthEntity)]
#[worth(name="schedule.check",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Inspection {
    pub track: EntityRef<Track>,
    pub position: u64,
    pub time: i64,
}

#[derive(WorthEntity)]
#[worth(name="schedule.segment",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Segment {
    pub track: EntityRef<Track>,
    pub start: i64,
    pub end: i64,
}

#[derive(WorthManagedIndex)]
#[worth(name="schedule.cover",on=Segment,interval(start,end))]
pub struct Cover;
#[derive(WorthManagedIndex)]
#[worth(name="schedule.times",on=Segment,ordered(start))]
pub struct Times;

#[derive(WorthProducer)]
#[worth(name="schedule.split", subject = Booking, output=u64, emits(Inspection,Span), rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{END, MARKER, POSITION, START}))]
pub struct Split;
#[derive(WorthProducer)]
#[worth(name="schedule.inspect", subject = Inspection, output=u64, emits(Segment), rank=Booking::POSITION, owner=Booking::TRACK, reads(Inspection::{TIME, TRACK}, Span::TRACK, Segment::{START, TRACK}), probes(Cover, Windows))]
pub struct Inspect;
#[derive(WorthProducer)]
#[worth(name="schedule.resolve", subject = Segment, output=Vec<u64>, emits(Marker), rank=Booking::POSITION, owner=Booking::TRACK, reads(Segment::{START, TRACK}), probes(Times, Cover))]
pub struct Event;
#[derive(WorthQuery)]
#[worth(name="schedule.checks",from=Inspection,public,order_by(time))]
pub struct Checks;
#[derive(WorthQuery)]
#[worth(name="schedule.segments",from=Segment,public,order_by(start))]
pub struct Segments;

worth_program! {
    pub struct Schedule;
    name:"schedule",
    entities:[Track,Booking,Inspection,Span,Segment,Marker],
    indexes:[Windows,Starts,Cover,Times],
    actions:[Edit],
    producers:[Split,Inspect,Event],
    queries:[Checks,Segments,Markers],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn split(
    r: &mut worth_query_open::ProducerReads<'_, Split>,
    id: EntityRef<Booking>,
    rows: &mut worth_query_open::RowSet<Split>,
) -> Result<u64, worth_query_open::Unproduced<worth_query_decl::NoRefusal>> {
    let position = r.read_field(id, Booking::POSITION)?;
    let start = r.read_field(id, Booking::START)?;
    if r.read_field(id, Booking::MARKER)? {
        for (key, time) in [(Ordinal(0), start), (Ordinal(1), start + 20)] {
            rows.put(key, NewInspection { position, time })?;
        }
    } else {
        rows.put(
            Ordinal(0),
            NewSpan {
                start,
                end: r.read_field(id, Booking::END)?,
                label: position,
                area: area(0.1),
            },
        )?;
    }
    Ok(position)
}

fn schedule(
    disk: &RamDisk,
    workers: usize,
    checks: Calls,
    events: Calls,
    resolve: bool,
) -> Home<Schedule> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    worth_query_open::HomeBuilder::<Schedule>::new(RamMedia::new(disk), config().workers(policy))
        .bind_footprint(Booking::POSITION, 1, |rank| {
            worth_query_decl::Footprint::Keys(vec![rank])
        })
        .bind_row_producer::<Split>(split)
        .bind_row_producer::<Inspect>(move |r, id, rows| {
            let track = r.read_field(id, Inspection::TRACK)?;
            let time = r.read_field(id, Inspection::TIME)?;
            checks.lock().unwrap().push(time as u64);
            if time >= 50 {
                return Ok(r.earlier().subjects()?.len() as u64);
            }
            if time < 0 {
                // One long segment each, so siblings would overlap if seen.
                let hits = r.probe::<Cover>(track, &IndexProbe::Stab(Value::Int(time)))?;
                let (start, end) = (-100, 0);
                rows.put(Ordinal(0), NewSegment { start, end })?;
                return Ok(hits.len() as u64);
            }
            let count = r
                .probe::<Windows>(track, &IndexProbe::Stab(Value::Int(time)))?
                .len() as u64;
            rows.put(
                Ordinal(0),
                NewSegment {
                    start: time,
                    end: time + count as i64,
                },
            )?;
            Ok(count)
        })
        .bind_row_producer::<Event>(move |r, id, rows| {
            if !resolve {
                return Ok(Vec::new());
            }
            let track = r.read_field(id, Segment::TRACK)?;
            let time = r.read_field(id, Segment::START)?;
            events.lock().unwrap().push(time as u64);
            let mut result = vec![r.rank()?.unwrap()];
            for query in [
                IndexProbe::pred([Value::Int(time)]),
                IndexProbe::succ([Value::Int(time)]),
            ] {
                let hits = r.probe::<Times>(track, &query)?;
                result.push(match hits.first() {
                    Some(row) => r.read_field(*row, Segment::START)? as u64,
                    None => 0,
                });
            }
            let hits = r.probe::<Cover>(track, &IndexProbe::Stab(Value::Int(time + 1)))?;
            result.push(hits.len() as u64);
            rows.put(Ordinal(0), NewMarker { time })?;
            Ok(result)
        })
        .open()
        .unwrap()
        .0
}

fn take(calls: &Calls) -> Vec<u64> {
    let mut values = std::mem::take(&mut *calls.lock().unwrap());
    values.sort_unstable();
    values
}

fn start(home: &Home<Schedule>) -> (Session<Schedule>, EntityRef<Track>) {
    let who = principal(home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let (track, _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(marker(track, 1, 0.1))?;
            Ok(track)
        })
        .and_then(Acted::executed)
        .unwrap();
    (s, track)
}

#[test]
fn later_overlaps_never_wake_siblings_and_earlier_edits_wake_only_the_hit() {
    let calls = Calls::default();
    let home = schedule(&RamDisk::new(), 8, calls.clone(), Calls::default(), false);
    let (s, track) = start(&home);
    assert_eq!(take(&calls), [10, 30]);
    let add = |rank, start, end| {
        s.act(Run::fresh(s.principal(), Edit {}), |d, _| {
            d.insert(booking(track, rank, start, end, 0.1))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
    };
    let late = add(2, 9, 11);
    assert!(take(&calls).is_empty());
    s.act(Run::fresh(s.principal(), Edit {}), |d, _| {
        d.set(late, Booking::END, 31)
    })
    .and_then(Acted::executed)
    .unwrap();
    assert!(take(&calls).is_empty());
    let early = add(0, 9, 11);
    assert_eq!(take(&calls), [10]);
    let pin = s.pin().unwrap();
    let checks = pin.query(Checks).unwrap();
    assert_eq!(checks.rows().len(), 2);
    for (row, count) in checks.rows().iter().zip([1, 0]) {
        assert_eq!(
            pin.output::<Inspect>(row.id().unwrap()).unwrap(),
            Some(count)
        );
    }
    s.act(Run::fresh(s.principal(), Edit {}), |d, _| {
        d.set(early, Booking::END, 12)
    })
    .and_then(Acted::executed)
    .unwrap();
    assert!(take(&calls).is_empty());
}

#[test]
fn keyed_siblings_track_prefix_gaps_after_reopen() {
    let disk = RamDisk::new();
    let open = || schedule(&disk, 1, Calls::default(), Calls::default(), false);
    let home = open();
    let (s, track) = start(&home);
    let who = s.principal();
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.insert(Booking {
            start: 50,
            ..marker(track, 3, 0.1)
        })
    })
    .and_then(Acted::executed)
    .unwrap();
    let count = |s: &Session<Schedule>| {
        let pin = s.pin().unwrap();
        let id = pin
            .query(Checks)
            .unwrap()
            .rows()
            .last()
            .unwrap()
            .id()
            .unwrap();
        pin.output::<Inspect>(id).unwrap().unwrap()
    };
    assert_eq!(count(&s), 2);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(s);
    drop(home);
    let home = open();
    let s = home.session(who).unwrap();
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.insert(marker(track, 2, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(count(&s), 4);
}

#[test]
fn siblings_of_one_rank_stay_hidden_from_each_others_same_stage_probes() {
    let home = schedule(
        &RamDisk::new(),
        1,
        Calls::default(),
        Calls::default(),
        false,
    );
    let (s, track) = start(&home);
    for rank in [5, 3, 4] {
        s.act(Run::fresh(s.principal(), Edit {}), |d, _| {
            d.insert(Booking {
                start: -30,
                ..marker(track, rank, 0.1)
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    }
    let pin = s.pin().unwrap();
    let mut seen: Vec<_> = pin
        .query(Checks)
        .unwrap()
        .rows()
        .iter()
        .map(|row| (row.decode().unwrap(), row.id().unwrap()))
        .filter(|(check, _)| check.time < 0)
        .map(|(check, id)| (check.position, pin.output::<Inspect>(id).unwrap()))
        .collect();
    seen.sort_unstable();
    // Each rank sees both segments of every lower rank, never its sibling's.
    let expected = [(3, 0), (3, 0), (4, 2), (4, 2), (5, 4), (5, 4)];
    assert_eq!(seen, expected.map(|(rank, hits)| (rank, Some(hits))));
}

mod events;
mod links;
mod prefix;

#[test]
fn the_commit_reports_parallel_siblings_through_the_session() {
    let home = schedule(
        &RamDisk::new(),
        8,
        Calls::default(),
        Calls::default(),
        false,
    );
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let stats = worth_query_ops::OpsHome::new(&home).diagnostics();
    let snapshot = || {
        [
            stats.settlement_stats::<Split>(None).unwrap(),
            stats.settlement_stats::<Inspect>(None).unwrap(),
            stats.settlement_stats::<Event>(None).unwrap(),
        ]
    };
    let [before_split, before_inspect, before_event] = snapshot();
    let (_, committed) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(marker(track, 1, 0.1))?;
            d.insert(marker(track, 2, 0.3))?;
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();
    let report = committed.derived();
    let [split, inspect, event] = snapshot();
    assert_eq!(split.since(before_split).unwrap().settlement.executions, 2);
    assert_eq!(
        inspect.since(before_inspect).unwrap().settlement.executions,
        4
    );
    assert_eq!(event.since(before_event).unwrap().settlement.executions, 4);
    assert_eq!(report.max_in_flight, 4);
    assert_eq!(report.dag_waves, 3);
    assert_eq!(report.dag_nodes_executed, 6);
}
mod authored;
mod authored_windows;
mod birth_disclosure;
