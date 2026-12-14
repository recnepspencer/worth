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
    assert_eq!(
        s.pin().unwrap().produced::<Finish, _>(id).unwrap(),
        Some(18)
    );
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
