use super::*;
use worth_query_decl::NoRefusal;
use worth_query_host::SnapshotRead;
use worth_query_open::Unproduced;
use worth_query_ops::OpsCommittedExt;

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
    entities:[Track,Booking,Span],
    indexes:[Areas],
    actions:[Edit],
    producers:[Finish,MassProperties,Join,Mesh,Cells],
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
            let probe = IndexProbe::overlapping(r.read_field(id, Booking::AREA)?).unwrap();
            let hits = r.probe::<Areas>(track, &probe)?;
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
    let (id, receipt) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            for position in 2..=count {
                d.insert(booking(track, position, 0, 2, position as f64 * 10.0))?;
            }
            d.insert(booking(track, 1, 0, 2, 1.0))
        })
        .and_then(Acted::executed)
        .unwrap();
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
    entities:[Track,Booking],
    actions:[Edit],
    producers:[Right,Left],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn same_item_cycle_refuses_open_before_evaluation() {
    let opened =
        worth_query_open::HomeBuilder::<Cycle>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, |rank| {
                worth_query_decl::Footprint::Keys(vec![rank])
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
#[derive(WorthAction)]
#[worth(name = "layers.add", writes(Track, Booking, Reader))]
pub struct Add {}
#[derive(WorthProducer)]
#[worth(name="layers.amount", subject = Booking, reads(Booking::END), output=u64, rank=Booking::POSITION, owner=Booking::TRACK)]
pub struct Amount;
#[derive(WorthProducer)]
#[worth(name="layers.copy", subject = Reader, output=u64, rank=Reader::POSITION, owner=Reader::TRACK, uses(Amount), footprint = global("a copy may depend on any booking in the partition"), reads(Reader::SOURCE))]
pub struct CopyAmount;
worth_program! {
    pub struct SharedRank;
    name:"layers.shared",
    entities:[Track,Booking,Reader],
    actions:[Add],
    producers:[CopyAmount,Amount],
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
    entities:[Track,Booking,Reader,Span],
    indexes:[Windows],
    actions:[Add],
    producers:[ReadPeer,ProjectSpan],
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
            let probe = IndexProbe::Stab(Value::Int(10));
            return Ok(r.probe::<Windows>(track, &probe)?.len() as u64);
        }
        let source = r.read_field(id, Reader::SOURCE)?;
        Ok(r.output::<ProjectSpan>(source)?.unwrap())
    })
    .open()
    .unwrap()
    .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let (id, _) = s
        .act(Run::fresh(who, Add {}), |d, _| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let source = d.insert(booking(track, 1, 0, 42, 1.))?;
            d.insert(Reader {
                track,
                source,
                position,
            })
        })
        .and_then(Acted::executed)?;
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
    entities:[Track,Booking],
    actions:[Edit],
    producers:[Audit],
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
    let (_, receipt) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            for position in (1..=4).rev() {
                d.insert(booking(track, position, 0, 2, position as f64))?;
            }
            Ok(())
        })?
        .executed()?;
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
    entities:[Track,Booking,Span],
    actions:[Edit],
    producers:[Hidden,Cells],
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
