use super::super::super::linked_spans::HasSpan;
use super::*;
use std::sync::OnceLock;

#[derive(WorthProducer)]
#[worth(producer="shop.link",evaluation=fresh,output=u64,reads(Booking,Span),required,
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

#[derive(Clone, Copy, Debug, PartialEq)]
enum Foreign {
    Lower,
    Higher,
    SameWave,
}

/// A marker on the visible track asks, at both stages, whether a span
/// emitted on another track exists. Twin worlds differ only in whether
/// that span does.
fn foreign_read(case: Foreign, present: bool) -> Result<(SpatialBox<2>, u64), String> {
    let span = Arc::<OnceLock<EntityRef<Span>>>::default();
    let (input, linked) = (span.clone(), span.clone());
    let home = Home::<LinkedStock>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Booking::POSITION, |rank| Footprint::Keys(vec![rank]))
        .stage_footprint::<Link>(1, |_| Footprint::All.into())
        .produce::<Place, Booking>(move |r, id| {
            let seen = r.field(id, Booking::MARKER)? && r.exists(*input.get().unwrap())?;
            Ok(area(if seen { 2. } else { 1. }))
        })
        .produce_rows::<Link, Booking>(move |r, id, rows| {
            if r.field(id, Booking::MARKER)? {
                return Ok(1 + u64::from(r.exists(*linked.get().unwrap())?));
            }
            if r.field(id, Booking::END)? == 1 {
                rows.put(
                    b"stock",
                    Span {
                        track: r.field(id, Booking::TRACK)?,
                        start: 0,
                        end: 1,
                        label: r.field(id, Booking::START)? as u64,
                        area: area(7.),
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
    let rank = if case == Foreign::Higher { 5 } else { 0 };
    let ((visible, foreign), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let visible = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let withheld = d.insert(Track {
                calendar: 1,
                support: 2,
            })?;
            Ok((visible, d.insert(booking(withheld, rank, 0, 1, 0.))?))
        })
        .and_then(Acted::executed)
        .unwrap();
    let probe = IndexProbe::overlapping(area(7.)).unwrap();
    let spans = |s: &Session<LinkedStock>| {
        let pin = s.pin().unwrap();
        let hits = pin.probe::<Areas>(&probe).unwrap();
        hits.iter().map(|h| h.id().unwrap()).collect::<Vec<_>>()
    };
    span.set(spans(&s)[0]).unwrap();
    // The present twin rewrites its span; the absent twin retracts it.
    s.act::<Edit, _>(Run::Fresh, who, None, |d| match present {
        true => d.set(foreign, Booking::START, 3),
        false => d.set(foreign, Booking::END, 3),
    })
    .and_then(Acted::executed)
    .unwrap();
    let before = s.pin().unwrap().commit();
    let read = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        if case == Foreign::SameWave {
            // The present span is retracted by a lower rank in the same
            // stage wave as the marker's second read.
            d.set(foreign, Booking::START, 4)?;
            d.set(foreign, Booking::END, 0)?;
        }
        d.insert(marker(visible, 1, 0.))
    });
    let (reader, _) = read
        .and_then(Acted::executed)
        .map_err(|e| format!("{e:?}"))?;
    assert_ne!(s.pin().unwrap().commit(), before);
    let kept = present && case != Foreign::SameWave;
    let expected = span.get().copied().filter(|_| kept);
    assert_eq!(spans(&s), Vec::from_iter(expected), "{case:?} {present}");
    let pin = s.pin().unwrap();
    Ok((
        pin.produced::<Place, _>(reader).unwrap().unwrap(),
        pin.produced::<Link, _>(reader).unwrap().unwrap(),
    ))
}

#[test]
fn another_tracks_span_reads_absent_without_ordering_or_refusing_the_reader() {
    for case in [Foreign::Lower, Foreign::Higher, Foreign::SameWave] {
        let absent = foreign_read(case, false);
        assert_eq!(absent, Ok((area(1.), 1)), "{case:?}");
        assert_eq!(foreign_read(case, true), absent, "{case:?}");
    }
}
