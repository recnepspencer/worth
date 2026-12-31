//! The last feature probes an earlier feature's emitted spatial posting.
use worth_query_ops::OpsCommittedExt;
mod accounting;
mod branching;
mod discovery;
mod edits;
mod ownership;
mod perimeter;
pub(crate) mod persistence;
mod preview;
mod projections;
mod refinement;
mod scopes;
mod stages;
mod stock;
use super::*;
use std::sync::{
    atomic::{AtomicUsize, Ordering::SeqCst},
    Condvar,
};
use std::time::Duration;
use worth_query_decl::lowering::Footprint;
use worth_query_host::DerivedReport;
use worth_query_host::SnapshotRead;

#[derive(WorthProducer)]
#[worth(name="shape.pocket", subject = Booking, output=u64, emits(Span), rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{AREA, END, POSITION, START, TRACK}, Span::LABEL), probes_earlier(Areas))]
pub struct Pocket;

worth_program! {
    pub struct Model;
    name:"shape.model",



    declare: [Areas, Track,Booking,Span, Pocket, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Default)]
pub(super) struct Gate {
    reached: Mutex<usize>,
    changed: Condvar,
}
impl Gate {
    pub(super) fn rendezvous(&self, need: usize) {
        let mut n = self.reached.lock().unwrap();
        *n += 1;
        self.changed.notify_all();
        let (n, _) = self
            .changed
            .wait_timeout_while(n, Duration::from_secs(5), |n| *n < need)
            .unwrap();
        assert!(*n >= need, "only {n} simultaneous callbacks");
    }
}

#[derive(Default)]
struct Counts {
    layers: AtomicUsize,
    calls: Mutex<Vec<u64>>,
    gate: Gate,
}

#[derive(Clone, Copy)]
enum Mode {
    Boxes,
    Omitted,
    Barrier,
}

fn model(disk: &RamDisk, workers: usize, mode: Mode, counts: Arc<Counts>) -> Home<Model> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    let cheap = counts.clone();
    worth_query_open::HomeBuilder::<Model>::new(RamMedia::new(disk), config().workers(policy))
        .bind_footprint(Booking::START, 1, move |x| {
            cheap.layers.fetch_add(1, SeqCst);
            match mode {
                Mode::Barrier if x == 7 => Footprint::All,
                Mode::Omitted => Footprint::Keys(vec![x as u64]),
                Mode::Boxes | Mode::Barrier => {
                    let low = if x == 7 { 1.0 } else { x as f64 };
                    Footprint::SpatialBox3D {
                        scope: None,
                        min: [low, 0., 0.],
                        max: [low + 0.1, 1., 1.],
                    }
                }
            }
        })
        .bind_row_producer::<Pocket>(move |r, id, rows| {
            let track = r.read_field(id, Booking::TRACK)?;
            let rank = r.rank()?.unwrap();
            let area = r.read_field(id, Booking::AREA)?;
            let start = r.read_field(id, Booking::START)?;
            let end = r.read_field(id, Booking::END)?;
            counts.calls.lock().unwrap().push(rank);
            if workers == 8 && rank <= 6 {
                counts.gate.rendezvous(4);
            }
            let mut answer = rank;
            if rank == 7 {
                let probe = area;
                for hit in r.earlier().probe::<Areas>(track, probe)? {
                    answer += r.read_field(hit, Span::LABEL)?;
                }
            }
            rows.put(
                Ordinal(0),
                NewSpan {
                    area,
                    start,
                    end,
                    label: rank,
                },
            )?;
            Ok(answer)
        })
        .open()
        .unwrap()
        .0
}

fn features(workers: usize, mode: Mode) -> Result<([usize; 5], Vec<u8>), Error> {
    let disk = RamDisk::new();
    let counts = Arc::<Counts>::default();
    let home = model(&disk, workers, mode, counts.clone());
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let mut ops = vec![
        TimetableOp::InsertTrack {
            scope: None,
            calendar: 1,
            support: 1,
        },
        TimetableOp::InsertBookingOnLastTrack {
            position: 7,
            start: 7,
            end: 8,
            area: area(1.0),
            marker: false,
        },
    ];
    for rank in (1..=6).rev() {
        ops.push(TimetableOp::InsertBookingOnLastTrack {
            position: rank,
            start: rank as i64,
            end: 8,
            area: area(rank as f64),
            marker: false,
        });
    }
    let (seeded, receipt) = s.act(Run::fresh(Edit::ops(ops)))?.executed()?;
    let fillet = seeded.bookings[0];
    let report = receipt.derived();
    let discovered = matches!(mode, Mode::Omitted);
    assert_eq!(report.dag_nodes_executed, 7 + usize::from(discovered));
    assert_eq!(counts.layers.load(SeqCst), 7);
    let mut calls = counts.calls.lock().unwrap().clone();
    assert_eq!(calls.last(), Some(&7));
    calls.sort_unstable();
    assert_eq!(
        calls,
        if discovered {
            vec![1, 2, 3, 4, 5, 6, 7, 7]
        } else {
            vec![1, 2, 3, 4, 5, 6, 7]
        }
    );
    let answer = s.pin()?.output::<Pocket>(fillet)?.unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint()?;
    Ok((
        [
            report.dag_waves,
            report.max_in_flight,
            calls.len(),
            calls.len() - 7,
            answer as usize,
        ],
        disk.contents("pages/slots.dat").unwrap(),
    ))
}

#[test]
fn six_independent_pockets_run_once_before_the_intersecting_fillet() {
    let (serial, one) = features(1, Mode::Boxes).unwrap();
    let (parallel, eight) = features(8, Mode::Boxes).unwrap();
    assert_eq!(serial, [2, 1, 7, 0, 8]);
    assert_eq!(parallel, [2, 6, 7, 0, 8]);
    assert_eq!(one, eight);
    assert_eq!(features(8, Mode::Barrier).unwrap().0, parallel);
}

#[test]
fn empty_spatial_probe_cannot_hide_a_same_wave_posting() {
    assert_eq!(features(8, Mode::Omitted).unwrap().0, [2, 7, 8, 1, 8]);
}

#[test]
fn one_edit_projects_only_the_dirty_root_in_a_populated_index() {
    let counts = Arc::<Counts>::default();
    let disk = RamDisk::new();
    let home = model(&disk, 8, Mode::Boxes, counts.clone());
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let mut ops = vec![TimetableOp::InsertTrack {
        scope: None,
        calendar: 1,
        support: 1,
    }];
    for rank in 10..1034 {
        ops.push(TimetableOp::InsertBookingOnLastTrack {
            position: rank,
            start: rank as i64,
            end: 2000,
            area: area(rank as f64),
            marker: false,
        });
    }
    ops.push(TimetableOp::InsertBookingOnLastTrack {
        position: 2000,
        start: 2000,
        end: 2001,
        area: area(2000.0),
        marker: false,
    });
    let (seeded, _) = s
        .act(Run::fresh(Edit::ops(ops)))
        .and_then(Acted::executed)
        .unwrap();
    let item = *seeded.bookings.last().unwrap();
    assert_eq!(counts.layers.swap(0, SeqCst), 1025);
    counts.calls.lock().unwrap().clear();
    let (_, receipt) = s
        .act(Run::fresh(Edit::one(TimetableOp::SetBookingEnd {
            booking: item,
            end: 2002,
        })))
        .and_then(Acted::executed)
        .unwrap();
    let DerivedReport {
        dag_waves,
        dag_nodes_executed,
        footprint_updates,
        ..
    } = receipt.derived();
    assert_eq!(
        (dag_waves, dag_nodes_executed, footprint_updates),
        (1, 1, 1)
    );
    assert_eq!(counts.layers.load(SeqCst), 1);
    assert_eq!(*counts.calls.lock().unwrap(), [2000]);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(s);
    drop(home);
    let home = model(&disk, 8, Mode::Boxes, counts.clone());
    let s = home.session(who).unwrap();
    counts.calls.lock().unwrap().clear();
    counts.layers.store(0, SeqCst);
    let (_, edit) = s
        .act(Run::fresh(Edit::one(TimetableOp::SetBookingEnd {
            booking: item,
            end: 2003,
        })))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(edit.derived().footprint_updates, 1);
    assert_eq!(edit.derived().dag_waves, 1);
    assert_eq!(counts.layers.load(SeqCst), 1);
    assert_eq!(*counts.calls.lock().unwrap(), [2000]);
}

#[test]
fn recorded_frontier_matches_the_verified_serial_result() {
    let (values, _) = features(8, Mode::Boxes).unwrap();
    let discovered = features(8, Mode::Omitted).unwrap().0;
    let fields = [
        "waves",
        "width",
        "calls",
        "retries",
        "last",
        "discovered",
        "attempts",
        "layered",
    ]
    .iter()
    .zip(
        values
            .into_iter()
            .chain([discovered[4], discovered[2], stages::layered() as usize]),
    )
    .map(|(k, v)| format!(r##""{k}": {{ "#bigint": "{v}" }}"##))
    .collect::<Vec<_>>()
    .join(", ");
    let produced = format!("{{\n  \"#meta\": {{ \"format\": \"ITF\" }},\n  \"vars\": [\"trace\"],\n  \"states\": [\n    {{ \"#meta\": {{ \"index\": 0 }} }},\n    {{ \"#meta\": {{ \"index\": 1 }}, {fields} }}\n  ]\n}}\n");
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/quint/relational/footprint_dag.itf.json"
    );
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        std::fs::write(path, &produced).unwrap();
    }
    assert_eq!(produced, std::fs::read_to_string(path).unwrap());
    let source = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/lean/relational/FootprintDag.lean"
    ));
    let vector = source
        .split_once("def dagVector : List Nat := [")
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0
        .split(',')
        .map(|s| s.trim().parse::<usize>().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(values.as_slice(), vector);
}

#[test]
fn disjoint_spatial_edit_skips_the_later_reader() -> Result<(), Error> {
    let calls = edits::Visits::default();
    let home = edits::opening(&RamDisk::new(), true, calls.clone());
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let (seeded, _) = s
        .act(Run::fresh(Edit::ops(vec![
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 2,
                support: 2,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 1,
                start: 0,
                end: 2,
                area: area(1.),
                marker: false,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 2,
                start: 0,
                end: 3,
                area: area(9.),
                marker: false,
            },
        ])))?
        .executed()?;
    let (a, b) = (seeded.bookings[0], seeded.bookings[1]);
    let diagnostics = worth_query_ops::OpsHome::new(&home).diagnostics();
    let sample = || diagnostics.settlement_stats::<Pocket>(Some(b.id()));
    let before = sample()?;
    calls.lock().unwrap().clear();
    s.act(Run::fresh(Edit::one(TimetableOp::SetBookingArea {
        booking: a,
        area: area(3.),
    })))?
    .executed()?;
    let delta = sample()?.since(before).unwrap();
    assert_eq!(delta.settlement.executions, 0);
    assert!(delta.settlement.footprint_skips > 0, "{delta:?}");
    assert_eq!(*calls.lock().unwrap(), [(1, 3)]);
    s.act(Run::fresh(Edit::one(TimetableOp::SetBookingArea {
        booking: a,
        area: area(9.),
    })))?
    .executed()?;
    assert_eq!(sample()?.settlement.executions, 1);
    assert_eq!(s.pin()?.output::<Pocket>(b)?, Some(5));
    Ok(())
}
