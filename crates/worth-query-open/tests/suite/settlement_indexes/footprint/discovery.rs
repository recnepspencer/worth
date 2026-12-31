//! A document's third edit joins two intervals. One is still empty on
//! the retry and acquires its first span in a competing transaction.
mod refusal;
use super::*;
use std::sync::OnceLock;
use worth_query_host::{PreparedPreview, SnapshotRead};

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::ProducerRefusal)]
#[worth(name = "document.unsummarized")]
pub enum Unsummarized {
    #[worth(say = "no predecessor spans")]
    NoPredecessorSpans,
}

#[derive(WorthProducer)]
#[worth(name="document.summarize", refusal = Unsummarized, subject = Booking, output=u64, emits(Span), uses_earlier(Summarize), rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{MARKER, START, TRACK}, Span::LABEL), probes_earlier(Windows))]
pub struct Summarize;

#[derive(Clone, Default)]
pub struct DocumentHooks {
    pub(super) capture: Option<Arc<OnceLock<EntityRef<Booking>>>>,
    pub(super) competitor: Arc<
        Mutex<
            Option<(
                Home<Document>,
                worth_query_decl::EntityId,
                EntityRef<Booking>,
                i64,
            )>,
        >,
    >,
}

#[worth_query_host::action(
    name = "document.edit_with_hooks",
    writes(Track, Booking),
    with = DocumentHooks
)]
pub fn edit_doc(
    d: &mut worth_query_host::Draft<'_, Document, EditDoc>,
    hooks: &DocumentHooks,
    ops: worth_query_decl::BoundedVec<TimetableOp, 4096>,
    capture_first: bool,
    run_competitor: bool,
) -> Result<TimetableOut, Error> {
    let mut out = TimetableOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            TimetableOp::InsertTrack {
                calendar, support, ..
            } => {
                out.tracks.push(d.insert(Track { calendar, support })?);
            }
            TimetableOp::InsertBookingOnLastTrack {
                position,
                start,
                end,
                area,
                marker,
            } => {
                let track = *out.tracks.last().unwrap();
                let mut row = booking(track, position, start, end, 0.);
                row.area = area;
                row.marker = marker;
                let id = d.insert(row)?;
                if capture_first
                    && out.bookings.is_empty()
                    && let Some(slot) = &hooks.capture
                {
                    slot.set(id).unwrap();
                }
                out.bookings.push(id);
            }
            TimetableOp::SetBookingMarker { booking, marker } => {
                d.set(booking, Booking::MARKER, marker)?;
            }
            TimetableOp::SetBookingStart { booking, start } => {
                d.set(booking, Booking::START, start)?;
            }
            TimetableOp::InsertBooking { .. }
            | TimetableOp::InsertBookingOnTrack { .. }
            | TimetableOp::SetTrackCalendar { .. }
            | TimetableOp::SetTrackSupport { .. }
            | TimetableOp::SetBookingTrack { .. }
            | TimetableOp::SetBookingPosition { .. }
            | TimetableOp::SetBookingEnd { .. }
            | TimetableOp::SetBookingArea { .. }
            | TimetableOp::DeleteTrack { .. }
            | TimetableOp::DeleteBooking { .. }
            | TimetableOp::MoveTrackScope { .. } => unreachable!("unused op in EditDoc"),
        }
    }
    if run_competitor
        && let Some((home, who, moving, start)) = hooks.competitor.lock().unwrap().take()
    {
        std::thread::scope(|scope| {
            scope
                .spawn(move || {
                    let other = home.session(who)?;
                    other
                        .act(Run::fresh(Edit::one(TimetableOp::SetBookingStart {
                            booking: moving,
                            start,
                        })))?
                        .executed()
                })
                .join()
                .unwrap()
        })?;
    }
    Ok(out)
}

worth_program! {
    pub struct Document;
    name:"document.intervals",
    resources: [DocumentHooks],
    declare: [Windows, Track,Booking,Span, Summarize, Edit, EditDoc],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Copy, Debug)]
enum Plan {
    Serial,
    Independent,
    FirstPair,
}

fn open_document(
    disk: &RamDisk,
    calls: Calls,
    plan: Plan,
    first: Option<Arc<OnceLock<EntityRef<Booking>>>>,
) -> Home<Document> {
    open_document_with_hooks(
        disk,
        calls,
        plan,
        DocumentHooks {
            capture: first,
            competitor: Arc::default(),
        },
    )
}

fn open_document_with_hooks(
    disk: &RamDisk,
    calls: Calls,
    plan: Plan,
    hooks: DocumentHooks,
) -> Home<Document> {
    let first = hooks.capture.clone();
    let builder = worth_query_open::HomeBuilder::<Document>::new(RamMedia::new(disk), config())
        .provide(hooks);
    let builder = match plan {
        // v2-guard: global-footprint use a fully ordered reference for discovery
        Plan::Serial => builder.bind_footprint(Booking::POSITION, 1, |_| Footprint::All),
        Plan::Independent => {
            builder.bind_footprint(Booking::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
        }
        Plan::FirstPair => builder.bind_footprint(Booking::POSITION, 1, |rank| {
            Footprint::Keys(vec![if rank == 2 { 1 } else { rank }])
        }),
    };
    builder
        .bind_row_producer::<Summarize>(move |r, id, rows| {
            let rank = r.rank()?.unwrap();
            let track = r.read_field(id, Booking::TRACK)?;
            calls.lock().unwrap().push(rank);
            if rank == 2
                && let Some(source) = &first
            {
                let upstream = r
                    .earlier()
                    .output::<Summarize>(*source.get().unwrap())?
                    .unwrap();
                assert_eq!(upstream, 1);
            }
            let mut value = rank;
            if rank == 3 {
                value += u64::from(r.read_field(id, Booking::MARKER)?);
                for at in [10, 20] {
                    for hit in r.earlier().probe::<Windows>(track, at)? {
                        value += r.read_field(hit, Span::LABEL)?;
                    }
                }
            }
            if rank == 3 && value == 3 {
                return Err(Unsummarized::NoPredecessorSpans.into());
            }
            let start = r.read_field(id, Booking::START)?;
            rows.put(
                Ordinal(0),
                NewSpan {
                    start,
                    end: start + 1,
                    label: value,
                    area: area(0.),
                },
            )?;
            Ok(value)
        })
        .open()
        .unwrap()
        .0
}

fn seed(s: &Session<Document>, start: i64) -> [EntityRef<Booking>; 2] {
    let (out, _) = s
        .act(Run::fresh(Edit::ops(vec![
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 1,
                support: 1,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 3,
                start: 40,
                end: 41,
                area: area(0.),
                marker: false,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 2,
                start,
                end: 31,
                area: area(0.),
                marker: false,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 1,
                start: 10,
                end: 11,
                area: area(0.),
                marker: false,
            },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    [out.bookings[1], out.bookings[0]]
}

fn value(s: &Session<Document>, reader: EntityRef<Booking>) -> u64 {
    s.pin()
        .unwrap()
        .output::<Summarize>(reader)
        .unwrap()
        .unwrap()
}

fn fresh(start: i64) -> u64 {
    let home = open_document(&RamDisk::new(), Calls::default(), Plan::Serial, None);
    let s = home.session(principal(&home, "writer", EDITOR)).unwrap();
    value(&s, seed(&s, start)[1])
}

#[test]
fn discovered_footprint_settlement_equals_fresh() -> Result<(), Error> {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let home = open_document(&disk, calls.clone(), Plan::Independent, None);
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let [moving, reader] = seed(&s, 30);
    let initial = value(&s, reader);
    assert_eq!(initial, fresh(30));
    let attempts = calls
        .lock()
        .unwrap()
        .iter()
        .filter(|&&rank| rank == 3)
        .count();
    assert_eq!(attempts, 2);
    worth_query_ops::OpsHome::new(&home).checkpoint()?;
    drop(s);
    drop(home);
    calls.lock().unwrap().clear();
    let home = open_document(&disk, calls.clone(), Plan::Independent, None);
    let s = home.session(who)?;
    assert_eq!(value(&s, reader), initial);
    assert!(calls.lock().unwrap().is_empty());
    let (preview, pending) = s
        .prepare_preview(
            Run::fresh(Edit::one(TimetableOp::SetBookingMarker {
                booking: reader,
                marker: true,
            })),
            |_, pin| Ok(pin.output::<Summarize>(reader)?.unwrap()),
        )
        .and_then(PreparedPreview::settled)?;
    assert_eq!(preview, 5);
    let runs = || {
        std::mem::take(&mut *calls.lock().unwrap())
            .into_iter()
            .filter(|&rank| rank == 3)
            .count() as u64
    };
    let preview_runs = runs();
    let concurrent = home.session(who)?;
    concurrent
        .act(Run::fresh(Edit::one(TimetableOp::SetBookingStart {
            booking: moving,
            start: 20,
        })))?
        .executed()?;
    let fenced = s.publish_preview(pending).unwrap_err();
    assert!(
        matches!(fenced, ref e if e.code() == "REL_HEAD_MOVED"),
        "{fenced:?}"
    );
    let moved_runs = runs();
    let moved = value(&s, reader);
    assert_eq!(moved, fresh(20));
    drop(concurrent);
    drop(s);
    drop(home);
    calls.lock().unwrap().clear();
    let home = open_document(&disk, calls.clone(), Plan::Independent, None);
    let reopened = value(&home.session(who)?, reader);
    let cold = calls.lock().unwrap().len() as u64;
    assert_eq!((reopened, cold), (moved, 0));
    check_conformance([
        (initial, attempts as u64, 0),
        (preview, preview_runs, 0),
        (moved, moved_runs, 1),
        (reopened, cold, 1),
    ]);
    Ok(())
}

fn check_conformance(trace: [(u64, u64, u64); 4]) {
    let source = include_str!("../../../../../../proofs/lean/relational/Discovery.lean");
    let vector = source
        .split_once("def vector : List Nat := [")
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0
        .split(',')
        .map(|n| n.trim().parse::<u64>().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(vector, [trace[0].0, trace[2].0, trace[3].0, trace[3].1]);
    check_trace("discovery.itf.json", ["answer", "runs", "stale"], trace);
}

fn check_trace(filename: &str, labels: [&str; 3], trace: [(u64, u64, u64); 4]) {
    let states = trace
        .into_iter()
        .enumerate()
        .map(|(i, (a, b, c))| {
            let fields = labels
                .into_iter()
                .zip([a, b, c])
                .map(|(name, n)| format!(r##""{name}": {{ "#bigint": "{n}" }}"##))
                .collect::<Vec<_>>()
                .join(", ");
            format!(r##"    {{ "#meta": {{ "index": {} }}, {fields} }}"##, i + 1)
        })
        .collect::<Vec<_>>()
        .join(",\n");
    let produced = format!(
        r##"{{
  "#meta": {{ "format": "ITF" }},
  "vars": ["trace"],
  "states": [
    {{ "#meta": {{ "index": 0 }} }},
{states}
  ]
}}
"##
    );
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../proofs/quint/relational")
        .join(filename);
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        std::fs::write(&path, &produced).unwrap();
    }
    assert_eq!(produced, std::fs::read_to_string(path).unwrap());
}

#[test]
fn concurrent_move_and_reader_edit_preserve_both_effects() -> Result<(), Error> {
    let hooks = DocumentHooks::default();
    let home = open_document_with_hooks(
        &RamDisk::new(),
        Calls::default(),
        Plan::Independent,
        hooks.clone(),
    );
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let [moving, reader] = seed(&s, 30);
    *hooks.competitor.lock().unwrap() = Some((home.clone(), who, moving, 20));
    s.act(Run::fresh(EditDoc {
        ops: worth_query_decl::BoundedVec::new(vec![TimetableOp::SetBookingMarker {
            booking: reader,
            marker: true,
        }])
        .unwrap(),
        capture_first: false,
        run_competitor: true,
    }))?
    .executed()?;
    assert_eq!(value(&s, reader), fresh(20) + 1);
    Ok(())
}

#[test]
fn an_empty_probe_cannot_turn_a_caught_forward_read_into_a_retry() -> Result<(), Error> {
    let later = Arc::<std::sync::OnceLock<EntityRef<Booking>>>::default();
    let input = later.clone();
    let home =
        worth_query_open::HomeBuilder::<Document>::new(RamMedia::new(&RamDisk::new()), config())
            .provide(DocumentHooks {
                capture: Some(later),
                competitor: Arc::default(),
            })
            .bind_footprint(Booking::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
            .bind_row_producer::<Summarize>(move |r, id, rows| {
                let track = r.read_field(id, Booking::TRACK)?;
                let rank = r.rank()?.unwrap();
                if rank == 2 {
                    let probe = 10;
                    if r.earlier().probe::<Windows>(track, probe)?.is_empty() {
                        // Publishing rank one would hide this forbidden read on a retry.
                        let _ = r.read_field(*input.get().unwrap(), Booking::START);
                    }
                } else if rank == 1 {
                    rows.put(
                        Ordinal(1),
                        NewSpan {
                            start: 10,
                            end: 11,
                            label: 1,
                            area: area(0.),
                        },
                    )?;
                }
                Ok(rank)
            })
            .open()?
            .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let before = s.pin()?.commit();
    let result = s.act(Run::fresh(EditDoc {
        ops: worth_query_decl::BoundedVec::new(vec![
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 1,
                support: 1,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 3,
                start: 30,
                end: 31,
                area: area(0.),
                marker: false,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 2,
                start: 20,
                end: 21,
                area: area(0.),
                marker: false,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 1,
                start: 10,
                end: 11,
                area: area(0.),
                marker: false,
            },
        ])
        .unwrap(),
        capture_first: true,
        run_competitor: false,
    }));
    assert!(
        matches!(
            &result,
            Err(__e) if __e.code() == "HOST_PRODUCER_DEFECT"),
        "{result:?}"
    );
    assert_eq!(s.pin()?.commit(), before);
    Ok(())
}
