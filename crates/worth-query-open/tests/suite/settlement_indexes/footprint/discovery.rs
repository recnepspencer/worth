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

worth_program! {
    pub struct Document;
    name:"document.intervals",
    entities:[Track,Booking,Span],
    indexes:[Windows],
    actions:[Edit],
    producers:[Summarize],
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
    let builder = worth_query_open::HomeBuilder::<Document>::new(RamMedia::new(disk), config());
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
                    for hit in r
                        .earlier()
                        .probe::<Windows>(track, &IndexProbe::Stab(Value::Int(at)))?
                    {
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
    s.act(Run::fresh(s.principal(), Edit {}), |d, _| {
        let doc = d.insert(Track {
            calendar: 1,
            support: 1,
        })?;
        let reader = d.insert(booking(doc, 3, 40, 41, 0.))?;
        let other = d.insert(booking(doc, 2, start, 31, 0.))?;
        d.insert(booking(doc, 1, 10, 11, 0.))?;
        Ok([other, reader])
    })
    .and_then(Acted::executed)
    .unwrap()
    .0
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
        .prepare_preview::<_, _, _>(
            Run::fresh(who, Edit {}),
            |d, _| d.set(reader, Booking::MARKER, true),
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
        .act(Run::fresh(who, Edit {}), |d, _| {
            d.set(moving, Booking::START, 20)
        })?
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
    let home = open_document(&RamDisk::new(), Calls::default(), Plan::Independent, None);
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let [moving, reader] = seed(&s, 30);
    let mut competitor = Some(home.session(who)?);
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.set(reader, Booking::MARKER, true)?;
        if let Some(other) = competitor.take() {
            std::thread::scope(|scope| {
                scope
                    .spawn(move || {
                        other
                            .act(Run::fresh(who, Edit {}), |draft, _| {
                                draft.set(moving, Booking::START, 20)
                            })?
                            .executed()
                    })
                    .join()
                    .unwrap()
            })?;
        }
        Ok(())
    })?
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
            .bind_footprint(Booking::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
            .bind_row_producer::<Summarize>(move |r, id, rows| {
                let track = r.read_field(id, Booking::TRACK)?;
                let rank = r.rank()?.unwrap();
                if rank == 2 {
                    let probe = IndexProbe::Stab(Value::Int(10));
                    if r.earlier().probe::<Windows>(track, &probe)?.is_empty() {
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
    let result = s.act(Run::fresh(who, Edit {}), |d, _| {
        let doc = d.insert(Track {
            calendar: 1,
            support: 1,
        })?;
        later.set(d.insert(booking(doc, 3, 30, 31, 0.))?).unwrap();
        d.insert(booking(doc, 2, 20, 21, 0.))?;
        d.insert(booking(doc, 1, 10, 11, 0.))
    });
    assert!(
        matches!(
            &result,
            Err(__e) if __e.code() == "HOST_PRODUCER_DEFECT"),
        "{result:?}"
    );
    assert_eq!(s.pin()?.commit(), before);
    Ok(())
}
