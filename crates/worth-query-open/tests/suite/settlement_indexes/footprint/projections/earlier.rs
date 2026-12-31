//! Each program has one earlier reader so a refusal identifies its supplier.
use super::*;
use worth_query_decl::lowering::{Action, Declares, Entity, NoRefusal};
use worth_query_decl::WorthProgram;
use worth_query_host::SnapshotRead;
use worth_query_open::{ProducerReads, RowSet, Unproduced};

fn emit(
    r: &mut ProducerReads<'_, Place>,
    id: EntityRef<Booking>,
    rows: &mut RowSet<Place>,
) -> Result<u64, Unproduced<NoRefusal>> {
    rows.put(
        Ordinal(0),
        NewPiece {
            start: r.read_field(id, Booking::START)?,
        },
    )?;
    Ok(1)
}

type Seed<P> = (Session<P>, [EntityRef<Booking>; 3]);

fn seed<P>(home: &Home<P>) -> Result<Seed<P>, Error>
where
    P: WorthProgram + Declares<Action, Edit> + Declares<Entity, Track> + Declares<Entity, Booking>,
{
    let who = principal(home, "writer", EDITOR);
    let session = home.session(who)?;
    let (seeded, _) = session
        .act(Run::fresh(Edit::ops(vec![
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 1,
                support: 1,
            },
            // Give every piece the same key so a successor probe counts the whole prefix.
            TimetableOp::InsertBookingOnLastTrack {
                position: 3,
                start: 3,
                end: 10,
                area: area(0.1),
                marker: false,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 1,
                start: 3,
                end: 10,
                area: area(0.1),
                marker: false,
            },
            TimetableOp::InsertBookingOnLastTrack {
                position: 2,
                start: 3,
                end: 10,
                area: area(0.1),
                marker: false,
            },
        ])))?
        .executed()?;
    let ids = [seeded.bookings[1], seeded.bookings[2], seeded.bookings[0]];
    Ok((session, ids))
}

#[derive(WorthIndex)]
#[worth(name="formula.starts",on=Piece,ordered(start))]
pub struct PieceStarts;

macro_rules! earlier_probe {
    ($test:ident, $program:ident, $index:ident, $after:literal) => {
        #[test]
        fn $test() -> Result<(), Error> {
            #[derive(WorthProducer)]
            #[worth(name="formula.count", subject=Booking, output=u64,
                rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::TRACK), probes_earlier($index))]
            struct Count;
            worth_program! {
                struct $program;
                name:"formula.earlier_layout",


    declare: [$index, Booking, Track, Piece, Place, Count, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
            }
            let home = worth_query_open::HomeBuilder::<$program>::new(RamMedia::new(&RamDisk::new()), config())
                .bind_footprint(Booking::POSITION, 1, |r| Footprint::Keys(vec![r]))
                .bind_row_producer::<Place>(emit)
                .bind_producer::<Count>(|r, id| {
                    let owner = r.read_field(id, Booking::TRACK)?;
                    Ok(r.earlier().probe::<$index>(owner, worth_query_host::OrderedProbe::succ($after))?.len() as u64)
                })
                .open()?.0;
            let (s, ids) = seed(&home)?;
            let pin = s.pin()?;
            assert_eq!(ids.map(|id| pin.output::<Count>(id).unwrap()), [Some(0), Some(1), Some(2)]);
            Ok(())
        }
    };
}
earlier_probe!(earlier_probe_on_emitted_derived_upper_bound, ByEnd, Ends, 4);
earlier_probe!(
    earlier_probe_on_stored_key_beside_derived_bound,
    ByStart,
    PieceStarts,
    2
);

#[derive(WorthProducer)]
#[worth(name="formula.unit", subject=Piece, output=u64,
    rank=Booking::POSITION, owner=Booking::TRACK)]
pub struct Unit;
#[derive(WorthProducer)]
#[worth(name="formula.total", subject=Piece, output=Vec<u64>,
    rank=Booking::POSITION, owner=Booking::TRACK, uses_earlier(Unit))]
pub struct Total;
worth_program! {
    pub struct ByOutput;
    name:"formula.by_output",


    declare: [Ends, Booking, Track, Piece, Place, Unit, Total, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn earlier_outputs_on_pieces_with_an_unrelated_derived_bound() -> Result<(), Error> {
    let home =
        worth_query_open::HomeBuilder::<ByOutput>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, |r| Footprint::Keys(vec![r]))
            .bind_row_producer::<Place>(emit)
            .bind_producer::<Unit>(|_, _| Ok(1))
            .bind_producer::<Total>(|r, _| {
                let mut count = 0;
                for piece in r.earlier().subjects()? {
                    count += r.earlier().output::<Unit>(piece)?.unwrap();
                }
                Ok(vec![r.rank()?.unwrap(), count])
            })
            .open()?
            .0;
    let (s, _) = seed(&home)?;
    let pin = s.pin()?;
    let mut totals = Vec::new();
    for piece in pin.probe::<Ends>(worth_query_host::OrderedProbe::succ(4))? {
        totals.push(pin.output::<Total>(piece.id()?)?.unwrap());
    }
    totals.sort();
    assert_eq!(totals, [vec![1, 0], vec![2, 1], vec![3, 2]]);
    Ok(())
}
