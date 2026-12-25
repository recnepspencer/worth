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
            d.insert(booking(track, 1, 0, 2, 1.0))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(receipt.derived().dag_waves, 1);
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
 rank=Reader::POSITION,owner=Reader::TRACK,after(Amount))]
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
 rank=Booking::POSITION,owner=Booking::TRACK)]
pub struct ProjectSpan;
#[derive(WorthProducer)]
#[worth(producer="layers.peer",evaluation=fresh,output=u64,reads(Reader,Booking,Span),required,
 rank=Reader::POSITION,owner=Reader::TRACK,after(ProjectSpan))]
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
        .footprint(Booking::POSITION, |_| Footprint::All)
        .footprint(Reader::POSITION, |_| Footprint::All)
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
