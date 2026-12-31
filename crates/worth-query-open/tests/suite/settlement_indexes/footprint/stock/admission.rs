use super::*;
use std::sync::OnceLock;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsCommittedExt;

// A caught violation must poison the callback even if it returns a value.
fn attempt(reader: u64, writer: u64, covered: bool) -> Result<(), Error> {
    let source = Arc::<OnceLock<Id>>::default();
    let read = source.clone();
    let home = worth_query_open::HomeBuilder::<Shop>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_footprint(Booking::POSITION, 1, move |rank| {
            if covered {
                Footprint::All
            } else {
                Footprint::Keys(vec![rank])
            }
        })
        // v2-guard: global-footprint test rank fences even with full downstream coverage
        .bind_stage_footprint::<Machine>(1, |_| Footprint::All.into())
        .bind_producer::<Place>(move |r, id| {
            if r.read_field(id, Booking::MARKER)? {
                let _caught = r.earlier().output::<Machine>(*read.get().unwrap());
            }
            Ok(area(1.))
        })
        .bind_row_producer::<Machine>(|_, _, _| Ok(5))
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
                position: writer,
                start: 1,
                end: 0,
                area: area(0.),
                marker: false,
            },
        ])))?
        .executed()?;
    let (track, id) = (seeded.tracks[0], seeded.bookings[0]);
    source.set(id).unwrap();
    let before = s.pin()?.commit();
    let result = s.act(Run::fresh(Edit::one(booking_row_op(marker(
        track, reader, 1.,
    )))));
    if result.is_err() {
        assert_eq!(s.pin()?.commit(), before);
    }
    result?.executed()?;
    Ok(())
}

#[test]
fn only_a_strict_predecessor_can_supply_a_later_stage_output() {
    attempt(2, 1, true).unwrap();
    attempt(2, 1, false).unwrap();
    assert!(matches!(
        attempt(2, 2, true),
        Err(ref __e) if __e.invariant().map(|v| v.rule()) == Some("distinct_subject_ranks")
    ));
    assert!(matches!(
        attempt(2, 3, true),
        Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"));
}

use super::super::stages::{Add, Reader, StageAddOp};

#[derive(WorthProducer)]
#[worth(name="shop.datum", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::END))]
pub struct Datum;
#[derive(WorthProducer)]
#[worth(name="shop.envelope", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, footprint=Datum, reads(Booking::{END, MARKER}), uses(Datum))]
pub struct Envelope;
#[derive(WorthProducer)]
#[worth(name="shop.locate", subject = Reader, output=u64, rank=Reader::POSITION, owner=Reader::TRACK, uses(Envelope), reads(Reader::SOURCE, Booking::{END, MARKER}))]
pub struct Locate;
#[derive(WorthProducer)]
#[worth(name="shop.cut", subject = Reader, output=u64, rank=Reader::POSITION, owner=Reader::TRACK, footprint=Locate, reads(Reader::SOURCE), uses(Locate))]
pub struct Cut;
worth_program! {
    pub struct Setup;
    name:"shop.setup",



    declare: [Track,Booking,Reader, Cut,Locate,Envelope,Datum, Add],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn named_prerequisites_drain_across_tables_with_different_first_stages() {
    let home =
        worth_query_open::HomeBuilder::<Setup>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
            .bind_footprint(Reader::SOURCE, 1, |source| {
                Footprint::Keys(vec![]).referencing([source.id()])
            })
            .bind_stage_footprint::<Cut>(1, |at| Footprint::Keys(vec![at]).into())
            .bind_stage_footprint::<Envelope>(1, |at| Footprint::Keys(vec![at]).into())
            .bind_producer::<Datum>(|r, id| Ok(r.read_field(id, Booking::END)? as u64))
            .bind_producer::<Envelope>(|r, id| Ok(r.output::<Datum>(id)?.unwrap() + 1))
            .bind_producer::<Locate>(|r, id| {
                let source = r.read_field(id, Reader::SOURCE)?;
                Ok(r.output::<Envelope>(source)?.unwrap())
            })
            .bind_producer::<Cut>(|r, id| Ok(r.output::<Locate>(id)?.unwrap() * 2))
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "designer", EDITOR);
    let s = home.session(who).unwrap();
    let (seeded, receipt) = s
        .act(Run::fresh(Add::ops([
            StageAddOp::InsertTrack {
                calendar: 1,
                support: 1,
            },
            StageAddOp::InsertBookingOnLastTrack {
                position: 10,
                start: 0,
                end: 5,
                area: area(0.),
            },
            StageAddOp::InsertReaderOnLast { position: 20 },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (stock, cut) = (seeded.bookings[0], seeded.readers[0]);
    assert_eq!(receipt.derived().dag_waves, 4);
    assert_eq!(s.pin().unwrap().output::<Cut>(cut).unwrap(), Some(12));
    let result = s.act(Run::fresh(Add::ops([StageAddOp::SetReaderPosition {
        reader: cut,
        position: 10,
    }])));
    result.and_then(Acted::executed).unwrap();
    assert_eq!(s.pin().unwrap().output::<Cut>(cut).unwrap(), Some(12));
    s.act(Run::fresh(Add::ops([StageAddOp::SetBookingEnd {
        booking: stock,
        end: 8,
    }])))
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(s.pin().unwrap().output::<Cut>(cut).unwrap(), Some(18));
}
