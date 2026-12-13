use super::*;

#[derive(Clone, Copy, Debug)]
enum Read {
    Field,
    Existence,
    Index,
    Link,
    Output,
    Reduction,
}

fn caught_read(terminal: bool, read: Read) {
    let prior = Arc::new(std::sync::OnceLock::<EntityRef<Segment>>::new());
    let segment = prior.clone();
    let attempt = move |r: &mut worth_query_host::ProducerReads<'_, '_, '_>, id| {
        let track = r.field(id, Marker::TRACK)?;
        if matches!(r.field(id, Marker::TIME)?, -2 | 30) {
            match read {
                Read::Field => {
                    let _caught = r.field(*segment.get().unwrap(), Segment::END);
                }
                Read::Existence => {
                    let _caught = r.exists(*segment.get().unwrap());
                }
                Read::Index => {
                    let _caught =
                        r.probe_owned::<Times>(track, &IndexProbe::succ([Value::Int(-5)]));
                }
                Read::Link => {
                    let _caught = r.neighbors::<Gap>(id);
                }
                Read::Output => {
                    let _caught = r.produced::<Partition, _>(id);
                }
                Read::Reduction => {
                    let _caught = r.produced::<Coverage, _>(id);
                }
            }
        }
        Ok::<_, worth_query_host::Unproduced>(())
    };
    let ranked_attempt = attempt.clone();
    let home = builder(&RamDisk::new(), 1)
        .produce::<Label, Marker>(move |r, id| {
            if !terminal {
                ranked_attempt(r, id)?;
            }
            Ok(0)
        })
        .produce_terminal_rows::<Partition, Marker>(move |r, id, rows| {
            if terminal {
                attempt(r, id)?;
            }
            let track = r.field(id, Marker::TRACK)?;
            let start = r.field(id, Marker::TIME)?;
            if start < 20 {
                let slot = rows.put(
                    b"gap",
                    Segment {
                        track,
                        start,
                        end: 20,
                    },
                )?;
                rows.link::<Gap>(id.into(), slot.into())?;
            }
            Ok(0)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let (booking, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(booking(track, 1, 10, 20, 0.1))
        })
        .and_then(Acted::executed)
        .unwrap();
    check(&s, &[[10, 20]]);
    let pin = s.pin().unwrap();
    assert!(prior
        .set(pin.query(Segments).unwrap().rows()[0].id().unwrap())
        .is_ok());
    let before = pin.commit();
    // Try both the populated and the empty adjacency on the previous head.
    for populated in [true, false] {
        let result = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            if populated {
                d.set(booking, Booking::START, -2)
            } else {
                d.set(booking, Booking::END, 30)
            }
        });
        assert!(
            matches!(&result, Err(Error::ProducerRefused {reason}) if reason.contains("strict predecessor order")),
            "{read:?}: {result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), before);
        check(&s, &[[10, 20]]);
    }
}

#[test]
fn ranked_readers_cannot_catch_reads_of_terminal_rows_links_or_outputs() {
    for read in [
        Read::Field,
        Read::Existence,
        Read::Index,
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
        Read::Link,
        Read::Output,
        Read::Reduction,
    ] {
        caught_read(true, read);
    }
}
