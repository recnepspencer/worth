use super::*;
use worth_query_decl::lowering::NoRefusal;
use worth_query_host::SnapshotRead;
use worth_query_open::Unproduced;

#[derive(WorthProducer)]
#[worth(name="layers.cells", subject = Booking, output=u64, emits(Span), rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::AREA))]
pub struct Cells;

#[derive(worth_query_decl::WorthReads)]
#[worth(reads(Booking::{AREA, TRACK}),probes(Areas))]
pub struct Sibling;
#[derive(WorthProducer)]
#[worth(name="layers.mesh", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, includes(Sibling))]
pub struct Mesh;
#[derive(WorthProducer)]
#[worth(name="layers.mass", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, includes(Sibling))]
pub struct MassProperties;
#[derive(WorthProducer)]
#[worth(name="layers.join", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, uses(Mesh,MassProperties))]
pub struct Join;
#[derive(WorthProducer)]
#[worth(name="layers.final", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, uses(Join))]
pub struct Finish;
worth_program! {
    pub struct Pipeline;
    name:"layers.model",



    declare: [Areas, Track,Booking,Span, Finish,MassProperties,Join,Mesh,Cells, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn emitted_cells_release_parallel_mesh_and_mass_before_join_and_finish() {
    assert_eq!(layered(), 18);
}

pub(super) fn layered() -> u64 {
    run_layers(1)
}

#[test]
fn disjoint_ranked_pipelines_share_one_frontier() {
    assert_eq!(run_layers(32), 18);
}

fn run_layers(count: u64) -> u64 {
    let gate = Arc::<Gate>::default();
    let mesh = gate.clone();
    let sibling = |gate: Arc<Gate>, extra: u64| {
        move |r: &mut worth_query_open::ProducerReads<'_, Sibling>, id: EntityRef<Booking>| {
            let track = r.read_field(id, Booking::TRACK)?;
            let probe = r.read_field(id, Booking::AREA)?;
            let hits = r.probe::<Areas>(track, probe)?;
            gate.rendezvous(2);
            Ok::<_, Unproduced<NoRefusal>>(extra + hits.len() as u64)
        }
    };
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    let home = worth_query_open::HomeBuilder::<Pipeline>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(policy),
    )
    .bind_footprint(Booking::POSITION, 1, |x| Footprint::Interval {
        low: x as i64,
        high: x as i64,
    })
    .bind_producer::<Finish>(|r, id| Ok(2 * r.output::<Join>(id)?.unwrap()))
    .bind_producer::<Join>(|r, id| {
        Ok(r.output::<Mesh>(id)?.unwrap() + r.output::<MassProperties>(id)?.unwrap())
    })
    .bind_producer::<Mesh>(move |r, id| sibling(mesh.clone(), 3)(&mut r.scoped(), id))
    .bind_producer::<MassProperties>(move |r, id| sibling(gate.clone(), 4)(&mut r.scoped(), id))
    .bind_row_producer::<Cells>(|r, id, rows| {
        rows.put(
            Ordinal(0),
            NewSpan {
                area: r.read_field(id, Booking::AREA)?,
                start: 0,
                end: 2,
                label: 1,
            },
        )?;
        Ok(1)
    })
    .open()
    .unwrap()
    .0;
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let mut ops = vec![TimetableOp::InsertTrack {
        scope: None,
        calendar: 1,
        support: 1,
    }];
    for position in 2..=count {
        ops.push(TimetableOp::InsertBookingOnLastTrack {
            position,
            start: 0,
            end: 2,
            area: area(position as f64 * 10.0),
            marker: false,
        });
    }
    ops.push(TimetableOp::InsertBookingOnLastTrack {
        position: 1,
        start: 0,
        end: 2,
        area: area(1.0),
        marker: false,
    });
    let (seeded, receipt) = s
        .observe_publication(|session| session.act(Edit::ops(ops)))
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    let id = *seeded.bookings.last().unwrap();
    assert_eq!(receipt.derived().dag_waves, 4);
    assert_eq!(receipt.derived().dag_nodes_executed as u64, 4 * count);
    s.pin().unwrap().output::<Finish>(id).unwrap().unwrap()
}

#[derive(WorthProducer)]
#[worth(name="layers.left", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, uses(Right))]
pub struct Left;
#[derive(WorthProducer)]
#[worth(name="layers.right", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, uses(Left))]
pub struct Right;
worth_program! {
    pub struct Cycle;
    name:"layers.cycle",



    declare: [Track,Booking, Right,Left, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn same_item_cycle_refuses_open_before_evaluation() {
    let opened =
        worth_query_open::HomeBuilder::<Cycle>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, |rank| {
                worth_query_decl::lowering::Footprint::Keys(vec![rank])
            })
            .bind_producer::<Left>(|_, _| unreachable!())
            .bind_producer::<Right>(|_, _| unreachable!())
            .open();
    assert!(matches!(
        opened,
        Err(ref __e) if __e.code() == "HOST_PRODUCER_ORDER"));
}

#[derive(WorthEntity)]
#[worth(name="layers.consumer",disclosed_with=Track)]
pub struct Reader {
    pub track: EntityRef<Track>,
    pub position: u64,
    #[worth(weak_ref = "source booking may have been cancelled")]
    pub source: EntityRef<Booking>,
}
#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "layers.add_op")]
#[repr(u8)]
pub enum StageAddOp {
    InsertTrack {
        calendar: u64,
        support: u64,
    } = 1,
    InsertBookingOnLastTrack {
        position: u64,
        start: i64,
        end: i64,
        area: SpatialBox<2>,
    } = 2,
    InsertReader {
        track: EntityRef<Track>,
        position: u64,
        source: EntityRef<Booking>,
    } = 3,
    InsertReaderOnLast {
        position: u64,
    } = 4,
    SetBookingEnd {
        booking: EntityRef<Booking>,
        end: i64,
    } = 5,
    SetReaderPosition {
        reader: EntityRef<Reader>,
        position: u64,
    } = 6,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.stage_add_out",version=1,life=owner)]
pub struct StageAddOut {
    pub tracks: worth_query_decl::BoundedVec<EntityRef<Track>, 4096>,
    pub bookings: worth_query_decl::BoundedVec<EntityRef<Booking>, 4096>,
    pub readers: worth_query_decl::BoundedVec<EntityRef<Reader>, 4096>,
}

#[derive(WorthAction)]
#[worth(name = "layers.add", writes(Track, Booking, Reader))]
pub struct Add {
    pub ops: worth_query_decl::BoundedVec<StageAddOp, 4096>,
}

impl Add {
    pub fn ops(ops: impl Into<Vec<StageAddOp>>) -> Self {
        Self {
            ops: worth_query_decl::BoundedVec::new(ops.into()).unwrap(),
        }
    }
}

impl<P> worth_query_host::InstalledAction<P> for Add
where
    P: worth_query_decl::lowering::ProgramScope
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Track>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Booking>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Reader>,
{
    type Made = StageAddOut;
    type Refusal = Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = StageAddOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                StageAddOp::InsertTrack { calendar, support } => {
                    out.tracks
                        .try_push(d.insert(Track { calendar, support })?)?;
                }
                StageAddOp::InsertBookingOnLastTrack {
                    position,
                    start,
                    end,
                    area,
                } => {
                    let track = *out.tracks.last().unwrap();
                    let mut row = booking(track, position, start, end, 0.);
                    row.area = area;
                    out.bookings.try_push(d.insert(row)?)?;
                }
                StageAddOp::InsertReader {
                    track,
                    position,
                    source,
                } => {
                    out.readers.try_push(d.insert(Reader {
                        track,
                        position,
                        source,
                    })?)?;
                }
                StageAddOp::InsertReaderOnLast { position } => {
                    let track = *out.tracks.last().unwrap();
                    let source = *out.bookings.last().unwrap();
                    out.readers.try_push(d.insert(Reader {
                        track,
                        position,
                        source,
                    })?)?;
                }
                StageAddOp::SetBookingEnd { booking, end } => {
                    d.set(booking, Booking::END, end)?;
                }
                StageAddOp::SetReaderPosition { reader, position } => {
                    d.set(reader, Reader::POSITION, position)?;
                }
            }
        }
        Ok(out)
    }
}
#[derive(WorthProducer)]
#[worth(name="layers.amount", subject = Booking, reads(Booking::END), output=u64, rank=Booking::POSITION, owner=Booking::TRACK)]
pub struct Amount;
#[derive(WorthProducer)]
#[worth(name="layers.copy", subject = Reader, output=u64, rank=Reader::POSITION, owner=Reader::TRACK, uses(Amount), footprint = global("a copy may depend on any booking in the partition"), reads(Reader::SOURCE))]
pub struct CopyAmount;
worth_program! {
    pub struct SharedRank;
    name:"layers.shared",



    declare: [Track,Booking,Reader, CopyAmount,Amount, Add],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(WorthProducer)]
#[worth(name="layers.span", subject = Booking, output=u64, emits(Span), rank=Booking::POSITION, owner=Booking::TRACK, footprint=global("publish spans across the peer partition"), reads(Booking::END))]
pub struct ProjectSpan;
#[derive(WorthProducer)]
#[worth(name="layers.peer", subject = Reader, output=u64, rank=Reader::POSITION, owner=Reader::TRACK, uses(ProjectSpan), footprint=global("read across all peer spans"), reads(Reader::{SOURCE, TRACK}), probes(Windows))]
pub struct ReadPeer;
worth_program! {
    pub struct PeerIndex;
    name:"layers.index",



    declare: [Windows, Track,Booking,Reader,Span, ReadPeer,ProjectSpan, Add],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn read_peer(indexed: bool, position: u64) -> Result<u64, Error> {
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    let home = worth_query_open::HomeBuilder::<PeerIndex>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(policy),
    )
    .bind_row_producer::<ProjectSpan>(|r, id, rows| {
        let end = r.read_field(id, Booking::END)?;
        rows.put(
            Ordinal(0),
            NewSpan {
                start: 0,
                end,
                label: 1,
                area: area(1.),
            },
        )?;
        Ok(end as u64)
    })
    .bind_producer::<ReadPeer>(move |r, id| {
        if indexed {
            let track = r.read_field(id, Reader::TRACK)?;
            // Consume the count alone, without any point read that
            // could independently refuse an unordered hit.
            let probe = 10;
            return Ok(r.probe::<Windows>(track, probe)?.len() as u64);
        }
        let source = r.read_field(id, Reader::SOURCE)?;
        Ok(r.output::<ProjectSpan>(source)?.unwrap())
    })
    .open()
    .unwrap()
    .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let seeded = s.act(Add::ops([
        StageAddOp::InsertTrack {
            calendar: 1,
            support: 1,
        },
        StageAddOp::InsertBookingOnLastTrack {
            position: 1,
            start: 0,
            end: 42,
            area: area(1.),
        },
        StageAddOp::InsertReaderOnLast { position },
    ]))?;
    let id = seeded.readers[0];
    Ok(s.pin()?.output::<ReadPeer>(id)?.unwrap())
}

#[test]
fn a_completed_supplier_on_another_root_is_visible_at_every_rank() {
    for rank in [0, 1, 2] {
        assert_eq!(read_peer(false, rank).unwrap(), 42);
        assert_eq!(read_peer(true, rank).unwrap(), 1);
    }
}

#[derive(WorthProducer)]
#[worth(name="layers.audit", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, footprint=global("must inspect whole partition"), reads(Booking::POSITION))]
pub struct Audit;
worth_program! {
    pub struct Audits;
    name:"layers.audits",



    declare: [Track,Booking, Audit, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn explicit_global_barrier_serializes_the_partition() -> Result<(), Error> {
    let runs = Arc::new(std::sync::Mutex::new(Vec::new()));
    let observed = runs.clone();
    let policy = ExecutionRequestPolicy::Automatic(4.try_into().unwrap());
    let home = worth_query_open::HomeBuilder::<Audits>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(policy),
    )
    .bind_producer::<Audit>(move |r, id| {
        let rank = r.read_field(id, Booking::POSITION)?;
        observed.lock().unwrap().push(rank);
        Ok(rank)
    })
    .open()?
    .0;
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let mut ops = vec![TimetableOp::InsertTrack {
        scope: None,
        calendar: 1,
        support: 1,
    }];
    for position in (1..=4).rev() {
        ops.push(TimetableOp::InsertBookingOnLastTrack {
            position,
            start: 0,
            end: 2,
            area: area(position as f64),
            marker: false,
        });
    }
    let (_, receipt) = s
        .observe_publication(|session| session.act(Edit::ops(ops)))
        .map(|(made, receipt)| (made, receipt.unwrap()))?;
    assert_eq!(*runs.lock().unwrap(), [1, 2, 3, 4]);
    assert_eq!(receipt.derived().dag_waves, 4);
    assert_eq!(receipt.derived().max_in_flight, 1);
    Ok(())
}

#[derive(WorthProducer)]
#[worth(name="layers.hidden", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, uses(Cells), reads_earlier(Span::TRACK))]
pub struct Hidden;
worth_program! {
    pub struct FalsePrefix;
    name:"layers.false_prefix",



    declare: [Track,Booking,Span, Hidden,Cells, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn earlier_reads_cannot_hide_a_same_item_input() {
    let opened =
        worth_query_open::HomeBuilder::<FalsePrefix>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, |p| Footprint::Keys(vec![p]))
            .bind_producer::<Hidden>(|_, _| unreachable!())
            .bind_row_producer::<Cells>(|_, _, _| unreachable!())
            .open();
    assert!(
        matches!(opened.map_err(worth_query_runtime::error_into_inner),Err(worth_query_runtime::ErrorInner::Unsupported{item:"layers.hidden",why}) if why.contains("reads_earlier"))
    );
}
