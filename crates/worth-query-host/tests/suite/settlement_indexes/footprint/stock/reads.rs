use super::super::super::linked_spans::HasSpan;
use super::*;
use std::sync::OnceLock;

#[derive(WorthProducer)]
#[worth(producer="shop.link",evaluation=fresh,output=u64,reads(Booking),required,
 emits(Span,HasSpan),rank=Booking::POSITION,owner=Booking::TRACK,footprint=Place)]
pub struct Link;

worth_program! {
    pub struct LinkedStock;
    name:"shop.linked",
    entities:[Track,Booking,Span],
    relations:[HasSpan],
    indexes:[Areas],
    actions:[Edit],
    producers:[Link,Place],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Copy, Debug)]
enum Read {
    Exists,
    Out,
    In,
    Empty,
}

fn read_clean(mode: Read, covered: bool) -> Result<(), Error> {
    let ids = Arc::<OnceLock<(Id, EntityRef<Span>)>>::default();
    let input = ids.clone();
    let home = Home::<LinkedStock>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Booking::POSITION, move |rank| {
            Footprint::Keys(vec![if covered { 0 } else { rank }])
        })
        .stage_footprint::<Link>(1, |_| Footprint::All.into())
        .produce::<Place, Booking>(move |r, _| {
            if r.rank()? == Some(1) {
                let &(stock, span) = input.get().unwrap();
                match mode {
                    Read::Exists => assert!(r.exists(span)?),
                    Read::Out => assert_eq!(r.neighbors::<HasSpan>(stock)?, [span]),
                    Read::In => assert_eq!(r.neighbors_in::<HasSpan>(span)?, [stock]),
                    Read::Empty => assert!(r.neighbors::<HasSpan>(stock)?.is_empty()),
                }
            }
            Ok(area(1.))
        })
        .produce_rows::<Link, Booking>(move |r, id, rows| {
            if r.rank()? == Some(0) {
                let span = rows.put(
                    b"stock",
                    Span {
                        track: r.field(id, Booking::TRACK)?,
                        start: 0,
                        end: 1,
                        label: 1,
                        area: area(1.),
                    },
                )?;
                if !matches!(mode, Read::Empty) {
                    rows.link::<HasSpan>(id.into(), span.into())?;
                }
            }
            Ok(1)
        })
        .open()?
        .0;
    let who = principal(&home, "designer", EDITOR);
    let s = home.session(who)?;
    let ((track, stock), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            Ok((track, d.insert(booking(track, 0, 0, 1, 0.))?))
        })?
        .executed()?;
    let pin = s.pin()?;
    let span = pin.probe::<Areas>(&IndexProbe::overlapping(area(1.)).unwrap())?[0].id()?;
    ids.set((stock, span)).unwrap();
    let result = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.insert(booking(track, 1, 0, 1, 0.))
    });
    if !covered {
        assert_eq!(s.pin()?.commit(), pin.commit(), "{mode:?}");
    }
    result?.executed()?;
    Ok(())
}

#[test]
fn emitted_existence_requires_a_covered_lower_rank() {
    read_clean(Read::Exists, true).unwrap();
    assert!(matches!(
        read_clean(Read::Exists, false),
        Err(Error::ProducerRefused { .. })
    ));
}

#[test]
fn both_adjacency_directions_and_empty_ranges_require_covered_lower_ranks() {
    for mode in [Read::Out, Read::In, Read::Empty] {
        read_clean(mode, true).unwrap();
        assert!(
            matches!(read_clean(mode, false), Err(Error::ProducerRefused { .. })),
            "{mode:?}"
        );
    }
}

#[test]
fn a_new_uncovered_hit_cannot_be_accepted_as_a_placement_restart() {
    let home = Home::<Shop>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Booking::POSITION, |rank| Footprint::Keys(vec![rank]))
        .stage_footprint::<Machine>(1, |_| Footprint::All.into())
        .produce::<Place, Booking>(|r, id| {
            let track = r.field(id, Booking::TRACK)?;
            let hits =
                r.probe_earlier::<Areas>(track, &IndexProbe::overlapping(area(10.)).unwrap())?;
            Ok(area(hits.len() as f64))
        })
        .produce_rows::<Machine, Booking>(|r, id, rows| {
            if r.rank()? == Some(0) {
                rows.put(
                    b"stock",
                    Span {
                        track: r.field(id, Booking::TRACK)?,
                        start: 0,
                        end: 1,
                        label: 1,
                        area: area(10.),
                    },
                )?;
            }
            Ok(1)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "designer", EDITOR);
    let s = home.session(who).unwrap();
    let before = s.pin().unwrap().commit();
    let result = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        let track = d.insert(Track {
            calendar: 1,
            support: 1,
        })?;
        d.insert(booking(track, 0, 0, 1, 0.))?;
        d.insert(booking(track, 1, 0, 1, 0.))
    });
    assert!(
        matches!(result, Err(Error::FootprintViolation)),
        "{result:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), before);
}
