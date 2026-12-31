use super::super::super::linked_spans::HasSpan;
use super::*;
use std::sync::OnceLock;
use worth_query_host::SnapshotRead;

#[derive(WorthProducer)]
#[worth(name="shop.place", subject = Booking, output=SpatialBox<2>, rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{MARKER, TRACK}), reads_earlier(Span::LABEL), incoming(HasSpan), outgoing(HasSpan), probes_earlier(Areas))]
pub struct Place;

#[derive(WorthProducer)]
#[worth(name="shop.link", subject = Booking, output=u64, emits(Span,HasSpan), rank=Booking::POSITION, owner=Booking::TRACK, footprint=Place, reads(Booking::{END, MARKER, START}, Span::TRACK))]
pub struct Link;

worth_program! {
    pub struct LinkedStock;
    name:"shop.linked",




    declare: [Areas, Track,Booking,Span, Link,Place, Edit, HasSpan],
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
    let home =
        worth_query_open::HomeBuilder::<LinkedStock>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, move |rank| {
                Footprint::Keys(vec![if covered { 0 } else { rank }])
            })
            // v2-guard: global-footprint isolate root discovery with full downstream coverage
            .bind_stage_footprint::<Link>(1, |_| Footprint::All.into())
            .bind_producer::<Place>(move |r, _| {
                if r.rank()? == Some(1) {
                    let &(stock, span) = input.get().unwrap();
                    match mode {
                        Read::Exists => assert!(r.earlier().exists(span)?),
                        Read::Out => assert_eq!(r.outgoing::<HasSpan>(stock)?, [span]),
                        Read::In => assert_eq!(r.incoming::<HasSpan>(span)?, [stock]),
                        Read::Empty => assert!(r.outgoing::<HasSpan>(stock)?.is_empty()),
                    }
                }
                Ok(area(1.))
            })
            .bind_row_producer::<Link>(move |r, id, rows| {
                if r.rank()? == Some(0) {
                    let span = rows.put(
                        Ordinal(0),
                        NewSpan {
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
    let (seeded, _) = s
        .act(Run::fresh(Edit::ops(vec![
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 1,
                support: 1,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 0,
                start: 0,
                end: 1,
                area: area(0.),
                marker: false,
            },
        ])))?
        .executed()?;
    let (track, stock) = (seeded.tracks[0], seeded.bookings[0]);
    let pin = s.pin()?;
    let span = pin.probe::<Areas>(area(1.))?[0].id()?;
    ids.set((stock, span)).unwrap();
    let result = s.act(Run::fresh(Edit::one(booking_op(track, 1, 0, 1, 0.))));
    result?.executed()?;
    assert_ne!(s.pin()?.commit(), pin.commit(), "{mode:?}");
    Ok(())
}

#[test]
fn clean_emissions_and_empty_adjacencies_are_discovered_in_both_directions() {
    for mode in [Read::Exists, Read::Out, Read::In, Read::Empty] {
        for covered in [false, true] {
            read_clean(mode, covered).unwrap();
        }
    }
}

#[test]
fn a_new_uncovered_hit_restarts_placement() {
    let home = worth_query_open::HomeBuilder::<Shop>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_footprint(Booking::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
        // v2-guard: global-footprint isolate root discovery with full downstream coverage
        .bind_stage_footprint::<Machine>(1, |_| Footprint::All.into())
        .bind_producer::<super::Place>(|r, id| {
            let track = r.read_field(id, Booking::TRACK)?;
            let hits = r.earlier().probe::<Areas>(track, area(10.))?;
            Ok(area(hits.len() as f64))
        })
        .bind_row_producer::<Machine>(|r, _, rows| {
            if r.rank()? == Some(0) {
                rows.put(
                    Ordinal(0),
                    NewSpan {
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
    let result = s.act(Run::fresh(Edit::ops(vec![
        TimetableOp::InsertTrack {
            scope: None,
            calendar: 1,
            support: 1,
        },
        TimetableOp::InsertBookingOnLastTrack {
            position: 0,
            start: 0,
            end: 1,
            area: area(0.),
            marker: false,
        },
        TimetableOp::InsertBookingOnLastTrack {
            position: 1,
            start: 0,
            end: 1,
            area: area(0.),
            marker: false,
        },
    ])));
    let (seeded, _) = result.unwrap().executed().unwrap();
    let reader = seeded.bookings[1];
    let pin = s.pin().unwrap();
    assert_ne!(pin.commit(), before);
    assert_eq!(pin.output::<super::Place>(reader).unwrap(), Some(area(1.)));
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
    let home =
        worth_query_open::HomeBuilder::<LinkedStock>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
            // v2-guard: global-footprint isolate root discovery with full downstream coverage
            .bind_stage_footprint::<Link>(1, |_| Footprint::All.into())
            .bind_producer::<Place>(move |r, id| {
                let seen = r.read_field(id, Booking::MARKER)?
                    && r.earlier().exists(*input.get().unwrap())?;
                Ok(area(if seen { 2. } else { 1. }))
            })
            .bind_row_producer::<Link>(move |r, id, rows| {
                if r.read_field(id, Booking::MARKER)? {
                    return Ok(1 + u64::from(r.exists(*linked.get().unwrap())?));
                }
                if r.read_field(id, Booking::END)? == 1 {
                    rows.put(
                        Ordinal(0),
                        NewSpan {
                            start: 0,
                            end: 1,
                            label: r.read_field(id, Booking::START)? as u64,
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
    let (seeded, _) = s
        .act(Run::fresh(Edit::ops(vec![
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 1,
                support: 1,
            },
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 1,
                support: 2,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: rank,
                start: 0,
                end: 1,
                area: area(0.),
                marker: false,
            },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (visible, foreign) = (seeded.tracks[0], seeded.bookings[0]);
    let probe = area(7.);
    let spans = |s: &Session<LinkedStock>| {
        let pin = s.pin().unwrap();
        let hits = pin.probe::<Areas>(probe).unwrap();
        hits.iter().map(|h| h.id().unwrap()).collect::<Vec<_>>()
    };
    span.set(spans(&s)[0]).unwrap();
    // The present twin rewrites its span; the absent twin retracts it.
    let twin_op = match present {
        true => TimetableOp::SetBookingStart {
            booking: foreign,
            start: 3,
        },
        false => TimetableOp::SetBookingEnd {
            booking: foreign,
            end: 3,
        },
    };
    s.act(Run::fresh(Edit::one(twin_op)))
        .and_then(Acted::executed)
        .unwrap();
    let before = s.pin().unwrap().commit();
    let mut ops = Vec::new();
    if case == Foreign::SameWave {
        // The present span is retracted by a lower rank in the same
        // stage wave as the marker's second read.
        ops.push(TimetableOp::SetBookingStart {
            booking: foreign,
            start: 4,
        });
        ops.push(TimetableOp::SetBookingEnd {
            booking: foreign,
            end: 0,
        });
    }
    ops.push(booking_row_op(marker(visible, 1, 0.)));
    let read = s.act(Run::fresh(Edit::ops(ops)));
    let (seeded, _) = read
        .and_then(Acted::executed)
        .map_err(|e| format!("{e:?}"))?;
    let reader = seeded.bookings[0];
    assert_ne!(s.pin().unwrap().commit(), before);
    let kept = present && case != Foreign::SameWave;
    let expected = span.get().copied().filter(|_| kept);
    assert_eq!(spans(&s), Vec::from_iter(expected), "{case:?} {present}");
    let pin = s.pin().unwrap();
    Ok((
        pin.output::<Place>(reader).unwrap().unwrap(),
        pin.output::<Link>(reader).unwrap().unwrap(),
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
