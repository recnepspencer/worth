use super::*;
use worth_query_host::Unproduced;

#[derive(WorthProducer)]
#[worth(producer="layers.cells",evaluation=fresh,output=u64,reads(Booking),required,
 emits(Span),rank=Booking::POSITION,owner=Booking::TRACK)]
pub struct Cells;

#[derive(WorthProducer)]
#[worth(producer="layers.mesh",evaluation=fresh,output=u64,reads(Booking,Span),required,
 rank=Booking::POSITION,owner=Booking::TRACK)]
pub struct Mesh;
#[derive(WorthProducer)]
#[worth(producer="layers.mass",evaluation=fresh,output=u64,reads(Booking,Span),required,
 rank=Booking::POSITION,owner=Booking::TRACK)]
pub struct MassProperties;
#[derive(WorthProducer)]
#[worth(producer="layers.join",evaluation=fresh,output=u64,reads(Booking),required,
 rank=Booking::POSITION,owner=Booking::TRACK,after(Mesh,MassProperties))]
pub struct Join;
#[derive(WorthProducer)]
#[worth(producer="layers.final",evaluation=fresh,output=u64,reads(Booking),required,
 rank=Booking::POSITION,owner=Booking::TRACK,after(Join))]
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
    let sibling = |gate: Arc<Gate>, extra: u64| {
        move |r: &mut worth_query_host::ProducerReads<'_, '_, '_>, id: EntityRef<Booking>| {
            let track = r.field(id, Booking::TRACK)?;
            let probe = IndexProbe::overlapping(r.field(id, Booking::AREA)?).unwrap();
            let hits = r.probe_owned::<Areas>(track, &probe)?;
            gate.rendezvous(2);
            Ok::<_, Unproduced>(extra + hits.len() as u64)
        }
    };
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    let home = Home::<Pipeline>::builder(RamMedia::new(&RamDisk::new()), config().workers(policy))
        .footprint(Booking::POSITION, |x| Footprint::Interval {
            low: x as i64,
            high: x as i64,
        })
        .produce::<Finish, Booking>(|r, id| Ok(2 * r.produced::<Join, _>(id)?.unwrap()))
        .produce::<Join, Booking>(|r, id| {
            Ok(r.produced::<Mesh, _>(id)?.unwrap() + r.produced::<MassProperties, _>(id)?.unwrap())
        })
        .produce::<Mesh, Booking>(sibling(gate.clone(), 3))
        .produce::<MassProperties, Booking>(sibling(gate, 4))
        .produce_rows::<Cells, Booking>(|r, id, rows| {
            rows.put(
                b"cell",
                Span {
                    track: r.field(id, Booking::TRACK)?,
                    area: r.field(id, Booking::AREA)?,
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
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
    assert_eq!(receipt.derived().dag_waves, 1);
    assert_eq!(receipt.derived().dag_nodes_executed as u64, count);
    s.pin().unwrap().produced::<Finish, _>(id).unwrap().unwrap()
}

#[derive(WorthProducer)]
#[worth(producer="layers.left",evaluation=fresh,output=u64,reads(Booking),required,
 rank=Booking::POSITION,owner=Booking::TRACK,after(Right))]
pub struct Left;
#[derive(WorthProducer)]
#[worth(producer="layers.right",evaluation=fresh,output=u64,reads(Booking),required,
 rank=Booking::POSITION,owner=Booking::TRACK,after(Left))]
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
    let opened = Home::<Cycle>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Booking::POSITION, |rank| {
            worth_query_decl::Footprint::Keys(vec![rank])
        })
        .produce::<Left, Booking>(|_, _| unreachable!())
        .produce::<Right, Booking>(|_, _| unreachable!())
        .open();
    assert!(matches!(opened, Err(Error::ProducerStageCycle)));
}

#[derive(WorthSchema)]
#[worth(entity="layers.consumer",disclosed_with=Track)]
pub struct Reader {
    pub track: EntityRef<Track>,
    pub position: u64,
    #[worth(weak_ref = "source booking may have been cancelled")]
    pub source: EntityRef<Booking>,
}
#[derive(WorthAction)]
#[worth(action = "layers.add", writes(Track, Booking, Reader))]
pub struct Add {}
#[derive(WorthProducer)]
#[worth(producer="layers.amount",evaluation=fresh,output=u64,reads(Booking),required,
 rank=Booking::POSITION,owner=Booking::TRACK)]
pub struct Amount;
#[derive(WorthProducer)]
#[worth(producer="layers.copy",evaluation=fresh,output=u64,reads(Reader,Booking),required,
 rank=Reader::POSITION,owner=Reader::TRACK,after(Amount), footprint = global("a copy may depend on any booking in the partition"))]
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
#[worth(producer="layers.span",evaluation=fresh,output=u64,reads(Booking),required,emits(Span),
 rank=Booking::POSITION,owner=Booking::TRACK, footprint=global("publish spans across the peer partition"))]
pub struct ProjectSpan;
#[derive(WorthProducer)]
#[worth(producer="layers.peer",evaluation=fresh,output=u64,reads(Reader,Booking,Span),required,
 rank=Reader::POSITION,owner=Reader::TRACK,after(ProjectSpan),footprint=global("read across all peer spans"))]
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
    let home = Home::<PeerIndex>::builder(RamMedia::new(&RamDisk::new()), config().workers(policy))
        .produce_rows::<ProjectSpan, Booking>(|r, id, rows| {
            let end = r.field(id, Booking::END)?;
            rows.put(
                b"span",
                Span {
                    track: r.field(id, Booking::TRACK)?,
                    start: 0,
                    end,
                    label: 1,
                    area: area(1.),
                },
            )?;
            Ok(end as u64)
        })
        .produce::<ReadPeer, Reader>(move |r, id| {
            if indexed {
                let track = r.field(id, Reader::TRACK)?;
                // Consume the count alone, without any point read that
                // could independently refuse an unordered hit.
                let probe = IndexProbe::Stab(Value::Int(10));
                return Ok(r.probe_owned::<Windows>(track, &probe)?.len() as u64);
            }
            let source = r.field(id, Reader::SOURCE)?;
            Ok(r.produced::<ProjectSpan, _>(source)?.unwrap())
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let (id, _) = s
        .act::<Add, _>(Run::Fresh, who, None, |d| {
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
    Ok(s.pin()?.produced::<ReadPeer, _>(id)?.unwrap())
}

#[test]
fn a_stage_does_not_admit_an_equal_rank_on_another_root() {
    assert_eq!(read_peer(false, 2).unwrap(), 42);
    assert_eq!(read_peer(true, 2).unwrap(), 1);
    for indexed in [true, false] {
        let result = read_peer(indexed, 1);
        assert!(
            matches!(&result, Err(Error::ProducerRefused { reason })
            if reason.as_ref() == "read outside the strict rank prefix"),
            "{result:?}"
        );
    }
}

#[derive(WorthProducer)]
#[worth(producer="layers.audit",evaluation=fresh,output=u64,reads(Booking),required,
 rank=Booking::POSITION,owner=Booking::TRACK,footprint=global("must inspect whole partition"))]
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
    let home = Home::<Audits>::builder(RamMedia::new(&RamDisk::new()), config().workers(policy))
        .produce::<Audit, Booking>(move |r, id| {
            let rank = r.field(id, Booking::POSITION)?;
            observed.lock().unwrap().push(rank);
            Ok(rank)
        })
        .open()?
        .0;
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let (_, receipt) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
#[worth(producer="layers.hidden",evaluation=fresh,output=u64,reads(Booking),reads_earlier(Span),
 required,rank=Booking::POSITION,owner=Booking::TRACK,after(Cells))]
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
    let opened = Home::<FalsePrefix>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Booking::POSITION, |p| Footprint::Keys(vec![p]))
        .produce::<Hidden, Booking>(|_, _| unreachable!())
        .produce_rows::<Cells, Booking>(|_, _, _| unreachable!())
        .open();
    assert!(
        matches!(opened,Err(Error::Unsupported{item:"layers.hidden",why}) if why.contains("reads_earlier"))
    );
}
