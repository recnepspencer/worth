use super::*;
use worth_query_host::SnapshotRead;

#[derive(Clone, Copy, Debug)]
enum Read {
    Field,
    Existence,
    Incoming,
    PriorLink,
    PriorOutput,
    Index,
    FirstNeighbor,
    Link,
    Output,
    Reduction,
}

fn seed(terminal: bool, read: Read) -> (Session<Calendar>, EntityRef<Track>, EntityRef<Booking>) {
    let prior = Arc::new(std::sync::OnceLock::<(EntityRef<Segment>, EntityRef<Marker>)>::new());
    let retained = prior.clone();
    let attempt = move |r: &mut worth_query_open::ProducerReads<'_, Attempt>, id| {
        let track = r.read_field(id, Marker::TRACK)?;
        if matches!(r.read_field(id, Marker::TIME)?, -2 | 30) {
            match read {
                Read::Field => {
                    let _caught = r.read_field(retained.get().unwrap().0, Segment::END);
                }
                Read::Existence => {
                    let _caught = r.exists(retained.get().unwrap().0);
                }
                Read::Incoming => {
                    let _caught = r.incoming::<Gap>(retained.get().unwrap().0);
                }
                Read::PriorLink => {
                    let _caught = r.outgoing::<Gap>(retained.get().unwrap().1);
                }
                Read::PriorOutput => {
                    let _caught = r.output::<Partition>(retained.get().unwrap().1);
                }
                Read::Index => {
                    let _caught = r.probe::<Times>(track, worth_query_host::OrderedProbe::succ(-5));
                }
                Read::FirstNeighbor => {
                    let _caught =
                        r.probe_first::<Times>(track, worth_query_host::OrderedProbe::succ(-5));
                }
                Read::Link => {
                    let _caught = r.outgoing::<Gap>(id);
                }
                Read::Output => {
                    let _caught = r.output::<Partition>(id);
                }
                Read::Reduction => {
                    let _caught = r.output::<Coverage>(id);
                }
            }
        }
        Ok::<_, worth_query_open::ProducerStop>(())
    };
    let ranked_attempt = attempt.clone();
    let home = builder(&RamDisk::new(), 1)
        .bind_producer::<Label>(move |r, id| {
            if !terminal {
                ranked_attempt(&mut r.scoped(), id)?;
            }
            Ok(0)
        })
        .bind_row_producer::<Partition>(move |r, id, rows| {
            if terminal {
                attempt(&mut r.scoped(), id)?;
            }

            let start = r.read_field(id, Marker::TIME)?;
            if start < 20 {
                let slot = rows.put(Ordinal(0), NewSegment { start, end: 20 })?;
                rows.link::<Gap>(id.into(), slot.into())?;
            }
            Ok(0)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let (out, _) = s
        .act(Run::fresh(Edit::ops(vec![
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 1,
                support: 1,
            },
            booking_on_op(0, 1, 10, 20, 0.1),
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (track, booking) = (out.tracks[0], out.bookings[0]);
    check(&s, &[[10, 20]]);
    let pin = s.pin().unwrap();
    assert!(prior
        .set((
            pin.query(Segments).unwrap().rows()[0].id().unwrap(),
            pin.query(Markers).unwrap().rows()[0].id().unwrap(),
        ))
        .is_ok());
    (s, track, booking)
}

/// The partition declares fields of the segments it emits, so its own order
/// refuses them. Every other attempt here is outside the declared inputs.
fn refusal(terminal: bool, read: Read) -> worth_relational::ProducerDefect {
    match (terminal, read) {
        (true, Read::Field | Read::Existence) => worth_relational::ProducerDefect::OutOfOrder,
        _ => worth_relational::ProducerDefect::Undeclared,
    }
}

fn caught_read(terminal: bool, read: Read) {
    let (s, _, booking) = seed(terminal, read);
    let _who = s.principal();
    let before = s.pin().unwrap().commit();
    // Try both the populated and the empty adjacency on the previous head.
    for populated in [true, false] {
        let op = if populated {
            TimetableOp::SetBookingStart { booking, start: -2 }
        } else {
            TimetableOp::SetBookingEnd { booking, end: 30 }
        };
        let result = s.act(Run::fresh(Edit::one(op)));
        assert!(
            matches!(result.as_ref().map_err(worth_query_runtime::error_inner), Err(worth_query_runtime::ErrorInner::ProducerDefect { defect, .. }) if *defect == refusal(terminal, read)),
            "{read:?}: {result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), before);
        check(&s, &[[10, 20]]);
    }
}

fn retained_read(read: Read) {
    for terminal in [false, true] {
        // A forbidden reference must give the same refusal when the row
        // belongs to a different owner and when it has been retracted.
        for retracted in [true, false] {
            let (s, track, original) = seed(terminal, read);
            let _who = s.principal();
            if retracted {
                s.act(Run::fresh(Edit::one(TimetableOp::DeleteBooking {
                    booking: original,
                })))
                .and_then(Acted::executed)
                .unwrap();
                check(&s, &[]);
                assert!(s.pin().unwrap().query(Markers).unwrap().rows().is_empty());
            }
            let before = s.pin().unwrap().commit();
            let ops = if retracted {
                vec![booking_op(track, 2, 25, 30, 0.1)]
            } else {
                vec![
                    TimetableOp::InsertTrack {
                        scope: None,
                        calendar: 2,
                        support: 1,
                    },
                    booking_on_op(0, 2, 25, 30, 0.1),
                ]
            };
            let result = s.act(Run::fresh(Edit::ops(ops)));
            assert!(
                matches!(result.as_ref().map_err(worth_query_runtime::error_inner), Err(worth_query_runtime::ErrorInner::ProducerDefect { defect, .. }) if *defect == refusal(terminal, read)),
                "{read:?} terminal={terminal} retracted={retracted}: {result:?}"
            );
            assert_eq!(s.pin().unwrap().commit(), before);
        }
    }
}

#[test]
fn retracted_segment_fields_cannot_feed_ordered_producers() {
    retained_read(Read::Field);
}

#[test]
fn retracted_segment_existence_cannot_feed_ordered_producers() {
    retained_read(Read::Existence);
}

#[test]
fn retracted_segment_adjacency_cannot_feed_ordered_producers() {
    retained_read(Read::Incoming);
}

#[test]
fn retracted_marker_links_cannot_feed_ordered_producers() {
    retained_read(Read::PriorLink);
}

#[test]
fn retracted_marker_outputs_cannot_feed_ordered_producers() {
    retained_read(Read::PriorOutput);
}

#[test]
fn ranked_readers_cannot_catch_reads_of_terminal_rows_links_or_outputs() {
    for read in [
        Read::Field,
        Read::Existence,
        Read::Index,
        Read::FirstNeighbor,
        Read::Link,
        Read::Output,
    ] {
        caught_read(false, read);
    }
}

#[test]
fn terminal_writers_cannot_feed_back_their_outputs_or_downstream_reductions() {
    for read in [
        Read::Field,
        Read::Existence,
        Read::Index,
        Read::FirstNeighbor,
        Read::Link,
        Read::Output,
        Read::Reduction,
    ] {
        caught_read(true, read);
    }
}
