use super::*;

#[derive(WorthProducer)]
#[worth(producer="calendar.length",evaluation=fresh,output=u64,reads(Track),required)]
pub struct Length;

#[derive(WorthProducer)]
#[worth(producer="calendar.allocate",evaluation=fresh,output=u64,reads(Track),required,emits(Span))]
pub struct Allocate;

#[derive(WorthProducer)]
#[worth(producer="calendar.count",evaluation=fresh,output=u64,reads(Track,Span),required)]
pub struct Count;

#[derive(WorthAction)]
#[worth(action = "calendar.change", writes(Track))]
pub struct Change {}

worth_program! {
    pub struct Calendar;
    name:"calendar",
    entities:[Track,Span],
    indexes:[Windows],
    actions:[Change],
    producers:[Length,Allocate,Count],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn calendar() -> Session<Calendar> {
    let home = Home::<Calendar>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce::<Length, Track>(|reads, id| Ok(reads.field(id, Track::SUPPORT)? * 2))
        .produce_rows::<Allocate, Track>(|reads, track, rows| {
            let length = reads.produced::<Length, _>(track)?.unwrap_or_default();
            rows.put(
                b"span",
                Span {
                    track,
                    start: 0,
                    end: length as i64,
                    label: 1,
                    area: area(0.1),
                },
            )?;
            Ok(length)
        })
        .produce::<Count, Track>(|reads, id| {
            let hits = reads.probe_owned::<Windows>(id, &IndexProbe::Stab(Value::Int(7)))?;
            // A later wake must not mask an early read of the empty partition.
            assert_eq!(hits.len(), 1);
            Ok(hits.len() as u64)
        })
        .open()
        .unwrap()
        .0;
    home.session(principal(&home, "editor", EDITOR)).unwrap()
}

#[test]
fn scalar_feeds_an_unranked_writer_before_the_index_is_read() {
    let s = calendar();
    let (track, _) = s
        .act::<Change, _>(Run::Fresh, s.principal(), None, |d| {
            d.insert(Track {
                calendar: 1,
                support: 4,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.produced::<Allocate, _>(track).unwrap(), Some(8));
    assert_eq!(pin.produced::<Count, _>(track).unwrap(), Some(1));
    s.act::<Change, _>(Run::Fresh, s.principal(), None, |d| d.delete(track))
        .and_then(Acted::executed)
        .unwrap();
    assert!(s
        .pin()
        .unwrap()
        .probe::<Windows>(&IndexProbe::Stab(Value::Int(7)))
        .unwrap()
        .is_empty());
}

fn checkpoint_writer_mode(declared: Option<u16>, reopened: Option<u16>) {
    fn allocate(
        reads: &mut worth_query_host::ProducerReads<'_, '_, '_>,
        track: EntityRef<Track>,
        rows: &mut worth_query_host::RowSet<Allocate>,
    ) -> Result<u64, worth_query_host::Unproduced> {
        let length = reads.field(track, Track::SUPPORT)?;
        rows.put(
            b"span",
            Span {
                track,
                start: 0,
                end: length as i64,
                label: 1,
                area: area(0.1),
            },
        )?;
        Ok(length)
    }

    let disk = RamDisk::new();
    let open = |terminal: Option<u16>| {
        let builder = Home::<Calendar>::builder(RamMedia::new(&disk), config())
            .produce::<Length, Track>(|reads, id| reads.field(id, Track::SUPPORT))
            .produce::<Count, Track>(|reads, id| {
                let hits = reads.probe_owned::<Windows>(id, &IndexProbe::Stab(Value::Int(7)))?;
                Ok(hits.len() as u64)
            });
        if let Some(stage) = terminal {
            builder.produce_terminal_rows::<Allocate, Track>(stage, allocate)
        } else {
            builder.produce_rows::<Allocate, Track>(allocate)
        }
        .open()
    };
    let (home, _) = open(declared).unwrap();
    let who = principal(&home, "editor", EDITOR);
    let (track, _) = home
        .session(who)
        .unwrap()
        .act::<Change, _>(Run::Fresh, who, None, |d| {
            d.insert(Track {
                calendar: 1,
                support: 8,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    home.checkpoint().unwrap();
    drop(home);
    assert!(matches!(
        open(reopened),
        Err(Error::Relational(inner)) if matches!(*inner, worth_relational::Error::Schema("incompatible index or derived declarations"))
    ));
    let (home, _) = open(declared).unwrap();
    let pin = home.session(who).unwrap().pin().unwrap();
    assert_eq!(pin.produced::<Allocate, _>(track).unwrap(), Some(8));
    assert_eq!(pin.produced::<Count, _>(track).unwrap(), Some(1));
}

#[test]
fn checkpoint_refuses_an_ordinary_writer_reopened_as_terminal() {
    checkpoint_writer_mode(None, Some(0));
}

#[test]
fn checkpoint_refuses_a_terminal_writer_reopened_as_ordinary() {
    checkpoint_writer_mode(Some(0), None);
}

#[test]
fn checkpoint_refuses_a_terminal_writer_reopened_at_another_stage() {
    checkpoint_writer_mode(Some(0), Some(1));
    checkpoint_writer_mode(Some(0x100), Some(1));
}

#[derive(WorthManagedIndex)]
#[worth(index = "authored.booking_starts", on = Booking, ordered(start))]
pub struct BookingStarts;

#[derive(WorthProducer)]
#[worth(producer="authored.length",evaluation=fresh,output=u64,reads(Booking),required)]
pub struct BookingLength;

#[derive(WorthProducer)]
#[worth(producer="authored.allocate",evaluation=fresh,output=u64,reads(Booking),required,emits(Span))]
pub struct AllocateFromBooking;

#[derive(WorthProducer)]
#[worth(producer="authored.count",evaluation=fresh,output=u64,reads(Track,Span),required)]
pub struct CountSpans;

#[derive(WorthAction)]
#[worth(action = "authored.change", writes(Track, Booking))]
pub struct ChangeAuthored {}

worth_program! {
    pub struct AuthoredIndexed;
    name:"authored_indexed",
    entities:[Track,Booking,Span],
    indexes:[BookingStarts,Windows],
    actions:[ChangeAuthored],
    producers:[BookingLength,AllocateFromBooking,CountSpans],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn authored_indexed_child_scalar_feeds_an_unranked_emitter() {
    let home = Home::<AuthoredIndexed>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce::<BookingLength, Booking>(|reads, id| {
            Ok((reads.field(id, Booking::END)? - reads.field(id, Booking::START)?) as u64)
        })
        .produce_rows::<AllocateFromBooking, Booking>(|reads, id, rows| {
            let length = reads.produced::<BookingLength, _>(id)?.unwrap_or_default();
            let track = reads.field(id, Booking::TRACK)?;
            let start = reads.field(id, Booking::START)?;
            rows.put(
                b"span",
                Span {
                    track,
                    start,
                    end: start + length as i64,
                    label: 1,
                    area: area(0.1),
                },
            )?;
            Ok(length)
        })
        .produce::<CountSpans, Track>(|reads, id| {
            let hits = reads.probe_owned::<Windows>(id, &IndexProbe::Stab(Value::Int(12)))?;
            assert_eq!(hits.len(), 1);
            Ok(hits.len() as u64)
        })
        .open()
        .unwrap()
        .0;
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let ((track, row), _) = s
        .act::<ChangeAuthored, _>(Run::Fresh, s.principal(), None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let row = d.insert(booking(track, 1, 10, 15, 0.1))?;
            Ok((track, row))
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(
        pin.produced::<AllocateFromBooking, _>(row).unwrap(),
        Some(5)
    );
    assert_eq!(pin.produced::<CountSpans, _>(track).unwrap(), Some(1));
}

#[test]
fn an_early_probe_sees_later_stage_spans_only_from_lower_ranks() {
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    let home = Home::<Timetable>::builder(RamMedia::new(&RamDisk::new()), config().workers(policy))
        .footprint(Booking::POSITION, |rank| {
            worth_query_decl::Footprint::Keys(vec![rank])
        })
        .produce::<Early, Booking>(|r, id| {
            let track = r.field(id, Booking::TRACK)?;
            let hits = r.probe_earlier::<Windows>(track, &IndexProbe::Stab(Value::Int(5)))?;
            let mut total = 0;
            for span in hits {
                total += r.field(span, Span::LABEL)?;
            }
            Ok(total)
        })
        .produce_rows::<Assign, Booking>(|r, id, rows| {
            let label = r.field(id, Booking::POSITION)?;
            rows.put(
                b"span",
                Span {
                    track: r.field(id, Booking::TRACK)?,
                    start: r.field(id, Booking::START)?,
                    end: r.field(id, Booking::END)?,
                    area: area(0.1),
                    label,
                },
            )?;
            Ok(label)
        })
        .produce::<Check, Booking>(|_, _| Ok(0))
        .produce::<Resolve, Marker>(|_, _| Ok(Vec::new()))
        .produce::<Total, Marker>(|_, _| Ok(0))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let ([first, second, last], _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let other = d.insert(Track {
                calendar: 1,
                support: 2,
            })?;
            let last = d.insert(booking(track, 8, 1, 9, 0.1))?;
            d.insert(booking(other, 1, 1, 9, 0.1))?;
            let second = d.insert(booking(track, 4, 1, 9, 0.1))?;
            let first = d.insert(booking(track, 2, 1, 9, 0.1))?;
            Ok([first, second, last])
        })
        .and_then(Acted::executed)
        .unwrap();
    let totals = || {
        let pin = s.pin().unwrap();
        [first, second, last].map(|id| pin.produced::<Early, _>(id).unwrap().unwrap())
    };
    assert_eq!(totals(), [0, 2, 6]);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(first, Booking::START, 6))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(totals(), [0, 0, 4]);
}
