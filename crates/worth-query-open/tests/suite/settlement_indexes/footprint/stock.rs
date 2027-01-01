//! Rank zero publishes stock geometry at stage one. Every other rank's
//! stage zero needs both that output and its materialized spatial posting.

mod admission;
pub(super) mod cascade;
mod reads;
mod recovery;
mod restart;
use super::*;
use worth_query_host::SnapshotRead;

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::ProducerRefusal)]
#[worth(name = "stock.unplaced")]
pub enum Unplaced {
    #[worth(say = "nothing earlier holds the stock")]
    NoStock,
}

#[derive(WorthProducer)]
#[worth(name="shop.place", refusal = Unplaced, subject = Booking, output=SpatialBox<2>, rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{END, MARKER, START, TRACK}), reads_earlier(Span::LABEL), probes_earlier(Areas), uses_earlier(Machine))]
pub struct Place;

#[derive(WorthProducer)]
#[worth(name="shop.machine", subject = Booking, output=u64, emits(Span), rank=Booking::POSITION, owner=Booking::TRACK, footprint=Place, reads(Booking::{END, TRACK}, Span::LABEL), probes_earlier(Areas), uses(Place))]
pub struct Machine;

worth_program! {
    pub struct Shop;
    name:"shop.parts",



    declare: [Areas, Track,Booking,Span, Machine,Place, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

type Id = EntityRef<Booking>;

#[derive(Default)]
struct TrackWork {
    counts: Counts,
    running: AtomicUsize,
    peak: AtomicUsize,
}

fn open_shop(disk: &RamDisk, workers: usize, mixed: bool, log: Arc<TrackWork>) -> Home<Shop> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    let projected = log.clone();
    worth_query_open::HomeBuilder::<Shop>::new(RamMedia::new(disk), config().workers(policy))
        .bind_footprint(Booking::POSITION, 1, |rank| {
            if rank == 0 {
                Footprint::All
            } else {
                Footprint::Keys(vec![rank])
            }
        })
        .bind_stage_footprint::<Machine>(1, move |b| {
            projected.counts.layers.fetch_add(1, SeqCst);
            let [x, y] = b.min();
            if mixed && x == 48. {
                return Footprint::All.into();
            }
            Footprint::SpatialBox3D {
                scope: None,
                min: [x, y, 0.],
                max: [b.max()[0], b.max()[1], 1.],
            }
            .into()
        })
        .bind_producer::<Place>(|r, id| {
            let local = r.read_field(id, Booking::START)?;
            if r.rank()? == Some(0) {
                let height = if r.read_field(id, Booking::MARKER)? {
                    2.
                } else {
                    1.
                };
                return Ok(SpatialBox::new([-20., 0.], [-20. + local as f64, height]).unwrap());
            }
            let stock = *r.earlier().subjects()?.first().ok_or(Unplaced::NoStock)?;
            let frame = r.earlier().output::<Machine>(stock)?.unwrap();
            let track = r.read_field(id, Booking::TRACK)?;
            let probe = area(-19.);
            let hits = r.earlier().probe::<Areas>(track, probe)?;
            assert_eq!(hits.len(), 1);
            assert_eq!(
                r.earlier().read_field(hits[0], Span::LABEL)?,
                frame,
                "posting and dimension"
            );
            let width = frame % 100;
            let offset = match local {
                1 => {
                    if width == 4 {
                        0
                    } else {
                        width
                    }
                }
                2 => {
                    if width == 4 {
                        width
                    } else {
                        0
                    }
                }
                _ => local as u64 * 12 + width - 4,
            };
            let x = offset as f64;
            Ok(if frame >= 100 {
                SpatialBox::new([0.1, x], [0.2, x + 0.1]).unwrap()
            } else {
                area(x)
            })
        })
        .bind_row_producer::<Machine>(move |r, id, rows| {
            let track = r.read_field(id, Booking::TRACK)?;
            let rank = r.rank()?.unwrap();
            let b = r.output::<Place>(id)?.unwrap();
            log.counts.calls.lock().unwrap().push(rank);
            let mut label = if rank == 0 {
                (b.max()[0] + 20.) as u64 + if b.max()[1] == 2. { 100 } else { 0 }
            } else {
                let active = log.running.fetch_add(1, SeqCst) + 1;
                log.peak.fetch_max(active, SeqCst);
                if workers > 1 {
                    log.counts.gate.rendezvous(2);
                }
                let mut result = rank;
                for hit in r.earlier().probe::<Areas>(track, b)? {
                    result += r.read_field(hit, Span::LABEL)?;
                }
                log.running.fetch_sub(1, SeqCst);
                result
            };
            label += r.read_field(id, Booking::END)? as u64;
            rows.put(
                Ordinal(0),
                NewSpan {
                    area: b,
                    start: 0,
                    end: 1,
                    label,
                },
            )?;
            Ok(label)
        })
        .open()
        .unwrap()
        .0
}

fn start(home: &Home<Shop>) -> (Session<Shop>, Vec<Id>, DerivedReport) {
    let who = principal(home, "designer", EDITOR);
    let s = home.session(who).unwrap();
    let mut ops = vec![
        TimetableOp::InsertTrack {
            scope: None,
            calendar: 1,
            support: 1,
        },
        TimetableOp::InsertBookingOnLastTrack {
            position: 0,
            start: 4,
            end: 0,
            area: area(0.),
            marker: false,
        },
    ];
    for rank in 1..=8 {
        ops.push(TimetableOp::InsertBookingOnLastTrack {
            position: rank,
            start: rank as i64,
            end: 0,
            area: area(0.),
            marker: false,
        });
    }
    let (seeded, receipt) = s
        .observe_publication(|session| session.act(Edit::ops(ops)))
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    (s, seeded.bookings.into_iter().collect(), receipt.derived())
}

fn observe(s: &Session<Shop>, ids: &[Id]) -> [i64; 3] {
    let pin = s.pin().unwrap();
    let x = |i: usize| pin.output::<Place>(ids[i]).unwrap().unwrap().min()[0] as i64;
    [
        x(1),
        x(2),
        pin.output::<Machine>(ids[2]).unwrap().unwrap() as i64,
    ]
}

type Snapshots = Vec<([i64; 3], usize)>;
pub(super) fn run(workers: usize, mixed: bool) -> (Snapshots, Vec<u8>) {
    let disk = RamDisk::new();
    let log = Arc::<TrackWork>::default();
    let home = open_shop(&disk, workers, mixed, log.clone());
    let (s, ids, initial) = start(&home);
    let mut states = vec![];
    let mut record = |s: &Session<Shop>, report: DerivedReport| {
        assert_eq!(log.counts.layers.swap(0, SeqCst), 9);
        let mut calls = std::mem::take(&mut *log.counts.calls.lock().unwrap());
        assert_eq!(calls.first(), Some(&0));
        calls.sort_unstable();
        assert_eq!(calls, (0..=8).collect::<Vec<_>>());
        states.push((observe(s, &ids), report.dag_waves));
    };
    record(&s, initial);
    assert!(log.peak.load(SeqCst) >= workers.min(2));
    if !mixed {
        let (_, receipt) = s
            .observe_publication(|session| {
                session.act(Edit::one(TimetableOp::SetBookingStart {
                    booking: ids[0],
                    start: 10,
                }))
            })
            .map(|(made, receipt)| (made, receipt.unwrap()))
            .unwrap();
        record(&s, receipt.derived());
    }
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    (states, disk.contents("pages/slots.dat").unwrap())
}

#[test]
fn eight_dependent_features_share_a_wave_after_the_stock_has_published() {
    for mixed in [false, true] {
        let (states, serial) = run(1, mixed);
        let (parallel, pages) = run(4, mixed);
        assert_eq!(parallel, states);
        assert!(serial == pages);
        if mixed {
            assert_eq!(states, [([0, 4, 2], 6)]);
        } else {
            assert_eq!(states, [([0, 4, 2], 4), ([10, 0, 2], 5)]);
        }
    }
}
