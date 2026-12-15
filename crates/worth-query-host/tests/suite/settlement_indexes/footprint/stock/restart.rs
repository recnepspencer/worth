//! U₂ publishes a new hit for previously clean V₂. V₂ feeds W₁,
//! which publishes a hit for X₁ while X₂ is still waiting with an
//! already projected extent. Only X's new extent bridges the sentinels.
use super::*;

#[derive(WorthSchema)]
#[worth(entity="shop.chip",disclosed_with=Track)]
pub struct Chip {
    pub track: EntityRef<Track>,
    pub area: SpatialBox<2>,
}
#[derive(WorthMultikeyIndex)]
#[worth(index="shop.chips",on=Chip,spatial(area))]
pub struct Chips;

#[derive(WorthProducer)]
#[worth(producer="shop.plan",evaluation=fresh,output=u64,reads(Booking),required,
 rank=Booking::POSITION,owner=Booking::TRACK,stage=0)]
pub struct Plan;
#[derive(WorthProducer)]
#[worth(producer="shop.shape",evaluation=fresh,output=i64,reads(Booking,Span),required,
 emits(Span),rank=Booking::POSITION,owner=Booking::TRACK,footprint=Plan)]
pub struct Shape;
#[derive(WorthProducer)]
#[worth(producer="shop.finish",evaluation=fresh,output=u64,reads(Booking,Chip),required,
 emits(Chip),rank=Booking::POSITION,owner=Booking::TRACK,footprint=Shape)]
pub struct Finish;

worth_program! {
    pub struct Parts;
    name:"shop.parts_restart",
    entities:[Track,Booking,Span,Chip],
    indexes:[Areas,Chips],
    actions:[Edit],
    producers:[Finish,Shape,Plan],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

const U: u64 = 1;
const V: u64 = 2;
const W: u64 = 3;
const X: u64 = 5;

fn parts(disk: &RamDisk, workers: usize, version: u64, log: Calls) -> Home<Parts> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    Home::<Parts>::builder(RamMedia::new(disk), config().workers(policy))
        .footprint(Booking::POSITION, |r| {
            Footprint::Keys(vec![if r == W { V } else { r }])
        })
        .stage_footprint::<Shape>(1, |x| Footprint::Keys(vec![x]).into())
        .stage_footprint::<Finish>(version, move |x| {
            log.lock().unwrap().push(x as u64);
            Footprint::Interval {
                low: x,
                high: x + 1,
            }
            .into()
        })
        .produce::<Plan, Booking>(|r, _| {
            let rank = r.rank()?.unwrap();
            Ok(if rank == X { W } else { rank })
        })
        .produce_rows::<Shape, Booking>(|r, id, rows| {
            let track = r.field(id, Booking::TRACK)?;
            match r.rank()?.unwrap() {
                W => {
                    let prev = *r
                        .earlier::<Booking>()?
                        .last()
                        .ok_or_else(|| Unproduced::refused("missing upstream cut"))?;
                    if r.produced::<Finish, _>(prev)? == Some(1) {
                        rows.put(
                            b"edge",
                            Span {
                                track,
                                area: area(30.),
                                start: 0,
                                end: 1,
                                label: 1,
                            },
                        )?;
                    }
                    Ok(70)
                }
                X => {
                    let hits = r.probe_earlier::<Areas>(
                        track,
                        &IndexProbe::overlapping(area(30.)).unwrap(),
                    )?;
                    Ok(if hits.is_empty() { 10 } else { 50 })
                }
                _ => r.field(id, Booking::START),
            }
        })
        .produce_rows::<Finish, Booking>(|r, id, rows| {
            let track = r.field(id, Booking::TRACK)?;
            let edit = r.field(id, Booking::END)?;
            let x = r.produced::<Shape, _>(id)?.unwrap();
            match r.rank()?.unwrap() {
                U if edit != 0 => {
                    rows.put(
                        b"chip",
                        Chip {
                            track,
                            area: area(10.),
                        },
                    )?;
                    Ok(1)
                }
                V => Ok(r
                    .probe_earlier::<Chips>(track, &IndexProbe::overlapping(area(10.)).unwrap())?
                    .len() as u64),
                _ => Ok(x as u64),
            }
        })
        .open()
        .unwrap()
        .0
}

fn run_restart(workers: usize, version: u64) -> [(usize, usize); 2] {
    let disk = RamDisk::new();
    let log = Calls::default();
    let home = parts(&disk, workers, 1, log.clone());
    let who = principal(&home, "designer", EDITOR);
    let s = home.session(who).unwrap();
    let (ids, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let mut ids = Vec::new();
            for (i, start) in [10, 10, 70, 49, 10, 51].into_iter().enumerate() {
                ids.push(d.insert(booking(track, i as u64 + 1, start, 0, 0.))?);
            }
            Ok(ids)
        })
        .and_then(Acted::executed)
        .unwrap();
    log.lock().unwrap().clear();
    let (_, receipt) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(ids[0], Booking::END, 1)?;
            d.set(ids[4], Booking::END, 1)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(receipt.derived().speculated_attempted, 0);
    assert_eq!(
        s.pin().unwrap().produced::<Finish, _>(ids[4]).unwrap(),
        Some(50)
    );
    // Both U and X were projected before U ran. V and W enter later.
    let images = std::mem::take(&mut *log.lock().unwrap());
    assert_eq!(&images[..2], &[10, 10]);
    assert!(images.contains(&50), "{images:?}");
    home.checkpoint().unwrap();
    drop(s);
    drop(home);

    let home = parts(&disk, workers, version, log.clone());
    let s = home.session(who).unwrap();
    let endpoints = |label| {
        let (_, edit) = s
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                d.set(ids[3], Booking::END, label)?;
                d.set(ids[5], Booking::END, label)
            })
            .and_then(Acted::executed)
            .unwrap();
        let report = edit.derived();
        (report.dag_waves, report.dag_nodes_executed)
    };
    let moved = endpoints(2);
    // Reopening a different deployment version rebuilds all six images.
    assert_eq!(log.lock().unwrap().len(), if version == 1 { 2 } else { 8 });
    // Bracket the retired extent [10,11] with [9,10] and [11,12].
    // After the move, an independent label edit must find no bridge.
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(ids[3], Booking::START, 9)?;
        d.set(ids[5], Booking::START, 11)
    })
    .and_then(Acted::executed)
    .unwrap();
    [moved, endpoints(3)]
}

#[test]
fn a_mid_wave_restart_persists_the_same_bridge_as_a_fresh_projection() {
    for workers in [1, 4] {
        let persisted = run_restart(workers, 1);
        assert_eq!(persisted, [(2, 2), (1, 2)]);
        assert_eq!(persisted, run_restart(workers, 2));
    }
}
