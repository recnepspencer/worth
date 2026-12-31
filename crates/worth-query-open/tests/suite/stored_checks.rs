//! What a stockroom's checks conclude for whoever asks. A check that fails
//! keeps the design it judged, and only a proof its reader may see passes:
//! one that never ran, is undecided or is withheld never does.

use worth_query_decl::lowering::CheckVerdict;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, ExactSum, ProducerRefusal, RebacPolicy, Verdict,
    WorthEntity, WorthGroup, WorthProducer, WorthReduction,
};
use worth_query_host::{Acted, Draft, Error, Home, InstalledAction, Run, Session, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{config, entrant, principal, OWNER, VIEWER};

/// One room is counted against what it should hold.
#[derive(WorthEntity)]
#[worth(name = "stock.room")]
pub struct Room {
    pub expected: i64,
    pub counted: Option<i64>,
    #[worth(sensitive)]
    pub cost_cents: i64,
}

#[derive(WorthEntity)]
#[worth(name = "stock.carton", disclosed_with = Room, via = room)]
pub struct Carton {
    pub room: EntityRef<Room>,
    pub lot: i64,
    pub units: i64,
}

#[derive(WorthGroup)]
#[worth(name = "stock.by_lot", groups(Carton by (Carton::LOT)))]
pub struct ByLot;

#[derive(WorthReduction)]
#[worth(name = "stock.lot_units", group = ByLot, leaf(Carton::UNITS), summary = ExactSum<i64>)]
pub struct LotUnits;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "stock.count_reason")]
pub enum CountReason {
    #[worth(say = "short by {by}")]
    Short { by: i64 },
    #[worth(say = "nobody has counted")]
    NotCounted,
    #[worth(say = "a count of {counted} is no count")]
    Negative { counted: i64 },
}

#[derive(WorthProducer)]
#[worth(
    name = "stock.check_count", subject = Room,
    check(pass = i64, fail = CountReason), reads(Room::{EXPECTED, COUNTED})
)]
pub struct CheckCount;

/// A whole lot holds at least [`FULL_LOT`] units.
#[derive(WorthProducer)]
#[worth(
    name = "stock.check_lot", subject = ByLot,
    check(pass = i64, fail = CountReason), reductions(LotUnits)
)]
pub struct CheckLot;

/// Its verdict shows what the room cost.
#[derive(WorthProducer)]
#[worth(
    name = "stock.check_cost", subject = Room,
    check(pass = i64, fail = CountReason), reads(Room::COST_CENTS)
)]
pub struct CheckCost;

#[worth_query_host::action(name = "stock.seed_rooms", writes(Room))]
pub fn seed_rooms(d: &mut Draft<'_, Stockroom, SeedRooms>) -> Result<[EntityRef<Room>; 4], Error> {
    Ok([
        d.insert(room(5, Some(5)))?,
        d.insert(room(5, Some(3)))?,
        d.insert(room(5, None))?,
        d.insert(room(0, None))?,
    ])
}

#[worth_query_host::action(name = "stock.insert_room", writes(Room))]
pub fn insert_room(
    d: &mut Draft<'_, Stockroom, InsertRoom>,
    expected: i64,
    counted: Option<i64>,
) -> Result<EntityRef<Room>, Error> {
    d.insert(room(expected, counted))
}

#[worth_query_host::action(name = "stock.set_counted", writes(Room))]
pub fn set_counted(
    d: &mut Draft<'_, Stockroom, SetCounted>,
    room: EntityRef<Room>,
    counted: Option<i64>,
) -> Result<(), Error> {
    d.set(room, Room::COUNTED, counted)
}

#[worth_query_host::action(name = "stock.seed_lots", writes(Room, Carton))]
pub fn seed_lots(
    d: &mut Draft<'_, Stockroom, SeedLots>,
) -> Result<(EntityRef<Room>, EntityRef<Room>, EntityRef<Carton>), Error> {
    let (bay, other) = (d.insert(room(1, None))?, d.insert(room(1, None))?);
    d.insert(carton(bay, 1, 6))?;
    d.insert(carton(bay, 1, 4))?;
    let last = d.insert(carton(bay, 2, 9))?;
    d.insert(carton(other, 2, 10))?;
    Ok((bay, other, last))
}

#[worth_query_host::action(name = "stock.set_carton_units", writes(Carton))]
pub fn set_carton_units(
    d: &mut Draft<'_, Stockroom, SetCartonUnits>,
    carton: EntityRef<Carton>,
    units: i64,
) -> Result<(), Error> {
    d.set(carton, Carton::UNITS, units)
}

#[worth_query_host::action(name = "stock.delete_carton", writes(Carton))]
pub fn delete_carton(
    d: &mut Draft<'_, Stockroom, DeleteCarton>,
    carton: EntityRef<Carton>,
) -> Result<(), Error> {
    d.delete(carton)
}

#[worth_query_host::action(name = "stock.delete_room", writes(Room))]
pub fn delete_room(
    d: &mut Draft<'_, Stockroom, DeleteRoom>,
    room: EntityRef<Room>,
) -> Result<(), Error> {
    d.delete(room)
}

worth_program! {
    pub struct Stockroom;
    name: "stock.checks",



    declare: [
        Room, Carton, CheckCount, CheckLot, CheckCost,
        SeedRooms, InsertRoom, SetCounted, SeedLots, SetCartonUnits, DeleteCarton, DeleteRoom,
        LotUnits
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const FULL_LOT: i64 = 10;

fn against(expected: i64, counted: i64) -> Verdict<i64, CountReason> {
    match expected.saturating_sub(counted) {
        by if by > 0 => Verdict::Refuted(CountReason::Short { by }),
        _ => Verdict::Proved(counted),
    }
}

fn open() -> Home<Stockroom> {
    worth_query_open::HomeBuilder::<Stockroom>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_producer::<CheckCount>(|reads, room| {
            let expected = reads.read_field(room, Room::EXPECTED)?;
            Ok(match reads.read_field(room, Room::COUNTED)? {
                _ if expected == 0 => Verdict::NotApplicable,
                None => Verdict::Undecided(CountReason::NotCounted),
                Some(counted) if counted < 0 => {
                    return Err(CountReason::Negative { counted }.into())
                }
                Some(counted) => against(expected, counted),
            })
        })
        .bind_producer::<CheckLot>(|reads, lot| {
            let (_, units) = reads.read_reduction::<LotUnits>(&lot)?.total().unwrap();
            Ok(against(FULL_LOT, units.try_into().unwrap()))
        })
        .bind_producer::<CheckCost>(|reads, room| {
            Ok(Verdict::Proved(reads.read_field(room, Room::COST_CENTS)?))
        })
        .open()
        .unwrap()
        .0
}

fn act<A>(session: &Session<Stockroom>, input: A) -> Result<A::Output, Error>
where
    Stockroom: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
    A: InstalledAction<Stockroom, Refusal = Error>
        + worth_query_decl::lowering::WorthAction<Basis = worth_query_decl::lowering::Latest>,
{
    session
        .act(Run::fresh(input))
        .and_then(Acted::executed)
        .map(|(answer, _)| answer)
}

fn room(expected: i64, counted: Option<i64>) -> Room {
    Room {
        expected,
        counted,
        cost_cents: 900,
    }
}

fn carton(room: EntityRef<Room>, lot: i64, units: i64) -> Carton {
    Carton { room, lot, units }
}

fn world() -> (Home<Stockroom>, Session<Stockroom>) {
    let home = open();
    let keeper = home.session(principal(&home, "keeper", OWNER)).unwrap();
    (home, keeper)
}

/// Every way a check can end short of a proof, asked through a real pin.
#[test]
fn a_verdict_never_launders_to_pass_however_its_reader_comes_by_it() {
    let (home, keeper) = world();
    let [full, short, uncounted, exempt] = act(&keeper, SeedRooms {}).unwrap();
    let clerk = home.session(principal(&home, "clerk", VIEWER)).unwrap();
    let pin = clerk.pin().unwrap();
    let count = |room| pin.check::<CheckCount>(room).unwrap();
    assert_eq!(count(full), CheckVerdict::Pass);
    assert_eq!(count(short), CheckVerdict::Fail);
    assert_eq!(count(uncounted), CheckVerdict::Undecided);
    assert_eq!(count(exempt), CheckVerdict::NotApplicable);
    // The proof stands, but not for a reader it is withheld from.
    let cost = |session: &Session<Stockroom>| session.pin().unwrap().check::<CheckCost>(full);
    assert_eq!(cost(&keeper).unwrap(), CheckVerdict::Pass);
    assert_eq!(cost(&clerk).unwrap(), CheckVerdict::NotRun);
    // One of them is enough to keep a whole design from passing.
    assert_eq!(
        CheckVerdict::worst_of([count(full), count(exempt)]),
        CheckVerdict::Pass
    );
    for short_of in [count(short), count(uncounted), cost(&clerk).unwrap()] {
        let design = CheckVerdict::worst_of([count(full), short_of, count(exempt)]);
        assert_eq!(design, short_of);
    }
    assert_eq!(CheckVerdict::worst_of([]), CheckVerdict::NotRun);
}

#[test]
fn a_failing_check_saves_the_design_with_its_evidence_and_a_refusal_does_not() {
    let (_home, keeper) = world();
    let bay = act(
        &keeper,
        InsertRoom {
            expected: 5,
            counted: Some(5),
        },
    )
    .unwrap();
    act(
        &keeper,
        SetCounted {
            room: bay,
            counted: Some(1),
        },
    )
    .unwrap();
    let saved = keeper.pin().unwrap();
    assert_eq!(saved.view(bay).unwrap().counted, Some(1));
    assert_eq!(
        saved.output::<CheckCount>(bay).unwrap(),
        Some(Verdict::Refuted(CountReason::Short { by: 4 }))
    );
    let refused = act(
        &keeper,
        SetCounted {
            room: bay,
            counted: Some(-1),
        },
    )
    .unwrap_err();
    assert_eq!(
        refused.producer_refusal_meta(),
        Some(("stock.check_count", bay.id()))
    );
    assert_eq!(
        refused
            .producer_refusal_checked::<CheckCount>()
            .unwrap()
            .unwrap(),
        CountReason::Negative { counted: -1 }
    );
    assert!(
        refused.producer_refusal_checked::<CheckLot>().is_none(),
        "another check's"
    );
    let after = keeper.pin().unwrap();
    assert_eq!(after.commit(), saved.commit());
    assert_eq!(
        after.check::<CheckCount>(bay).unwrap(),
        CheckVerdict::Fail,
        "the refused commit left the last verdict alone"
    );
}

/// The lots of one room are judged one by one, and a lot nobody stocked, or
/// that was emptied, has no verdict to give.
#[test]
fn a_check_of_a_group_answers_for_that_group_alone() {
    let (home, keeper) = world();
    let (bay, other, last) = act(&keeper, SeedLots {}).unwrap();
    let lot = |session: &Session<Stockroom>, room, lot| {
        let pin = session.pin().unwrap();
        pin.check::<CheckLot>(&worth_query_decl::lowering::GroupRef::<ByLot>::new(
            room,
            (lot,),
        ))
    };
    assert_eq!(lot(&keeper, bay, 1).unwrap(), CheckVerdict::Pass);
    assert_eq!(lot(&keeper, bay, 2).unwrap(), CheckVerdict::Fail);
    assert_eq!(lot(&keeper, other, 2).unwrap(), CheckVerdict::Pass);
    assert_eq!(lot(&keeper, other, 1).unwrap(), CheckVerdict::NotRun);
    // A preview answers for the draft, the pin for what is committed.
    let filled = keeper
        .preview(
            Run::fresh(SetCartonUnits {
                carton: last,
                units: 10,
            }),
            |(), preview| {
                preview.check::<CheckLot>(&worth_query_decl::lowering::GroupRef::<ByLot>::new(
                    bay,
                    (2,),
                ))
            },
        )
        .unwrap();
    assert_eq!(filled, CheckVerdict::Pass);
    assert_eq!(lot(&keeper, bay, 2).unwrap(), CheckVerdict::Fail);
    act(&keeper, DeleteCarton { carton: last }).unwrap();
    assert_eq!(lot(&keeper, bay, 2).unwrap(), CheckVerdict::NotRun);
    // A room out of sight and one that is gone answer alike.
    act(&keeper, DeleteRoom { room: other }).unwrap();
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    for (session, room) in [(&stranger, bay), (&keeper, other)] {
        assert!(
            matches!(lot(session, room, 1), Err(ref __e) if __e.not_found() == Some(room.id()))
        );
        let count = session.pin().unwrap().check::<CheckCount>(room);
        assert!(matches!(count, Err(ref __e) if __e.not_found() == Some(room.id())));
    }
}

mod managed_outputs {
    use super::*;
    use crate::suite::one_job::AskOnce;
    use worth_query_decl::WorthComponents;
    type Inspection = (u64, (bool, bool));

    #[derive(worth_query_decl::WorthRelation)]
    #[worth(name="stock.tied", from=Carton, to=Carton, same_partition, on_delete=detach)]
    pub struct Tied;

    #[derive(WorthComponents)]
    #[worth(name="stock.bundle", of=Carton, joined_by(Tied))]
    pub struct Bundle;

    #[derive(WorthProducer)]
    #[worth(name="stock.size", subject=Bundle, output=u64)]
    pub struct Size;

    #[derive(WorthProducer)]
    #[worth(name="stock.ready", subject=Bundle, uses(Size, CheckLot), output=u64)]
    pub struct Ready;

    #[derive(worth_query_decl::WorthRecipe)]
    #[worth(name="stock.inspect", question=EntityRef<Carton>,
        uses(Size, CheckLot, CheckCost), output=Inspection)]
    pub struct Inspect;

    #[derive(worth_query_decl::WorthRecipe)]
    #[worth(name="stock.only_lot", question=EntityRef<Carton>,
        reads(Carton::LOT), output=bool)]
    pub struct OnlyLot;

    #[worth_query_host::action(name = "stock.seed_bundle", writes(Room, Carton, Tied))]
    pub fn seed_bundle(
        d: &mut Draft<'_, Packing, SeedBundle>,
    ) -> Result<(EntityRef<Carton>, EntityRef<Carton>), Error> {
        let owner = d.insert(room(1, None))?;
        let a = d.insert(carton(owner, 2, 10))?;
        let b = d.insert(carton(owner, 2, 5))?;
        d.relate::<Tied>(a, b)?;
        Ok((a, b))
    }

    #[worth_query_host::action(name = "stock.set_carton_lot", writes(Carton))]
    pub fn set_carton_lot(
        d: &mut Draft<'_, Packing, SetCartonLot>,
        carton: EntityRef<Carton>,
        lot: i64,
    ) -> Result<(), Error> {
        d.set(carton, Carton::LOT, lot)
    }

    #[worth_query_host::action(name = "stock.untie", writes(Tied))]
    pub fn untie(
        d: &mut Draft<'_, Packing, Untie>,
        a: EntityRef<Carton>,
        b: EntityRef<Carton>,
    ) -> Result<(), Error> {
        d.unrelate::<Tied>(a, b)
    }

    worth_program! {
        pub struct Packing;
        name:"stock.packing",


    declare: [Room, Carton, Size, CheckLot, CheckCost, Ready, SeedBundle, SetCartonLot, Untie, LotUnits, Inspect, OnlyLot, Tied],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    #[test]
    fn settled_and_confined_reads_follow_membership_and_disclosed_verdicts() -> Result<(), Error> {
        let home =
            worth_query_open::HomeBuilder::<Packing>::new(RamMedia::new(&RamDisk::new()), config())
                .bind_producer::<Size>(|r, bundle| Ok(r.members(&bundle)?.len() as u64))
                .bind_producer::<CheckLot>(|r, lot| {
                    let (_, units) = r.read_reduction::<LotUnits>(&lot)?.total().unwrap();
                    Ok(against(FULL_LOT, units.try_into().unwrap()))
                })
                .bind_producer::<CheckCost>(|r, room| {
                    Ok(Verdict::Proved(r.read_field(room, Room::COST_CENTS)?))
                })
                .bind_producer::<Ready>(|r, bundle| {
                    let size = r.output::<Size>(&bundle)?.unwrap();
                    let lot =
                        worth_query_decl::lowering::GroupRef::<ByLot>::new(bundle.owner(), (1,));
                    Ok(
                        if matches!(r.output::<CheckLot>(&lot)?, Some(Verdict::Proved(_))) {
                            size
                        } else {
                            0
                        },
                    )
                })
                .bind_recipe::<OnlyLot>(|r, member| {
                    Ok(r.component_of::<Bundle>(*member)?.is_some())
                })
                .bind_recipe::<Inspect>(|r, member| {
                    let Some(bundle) = r.component_of::<Bundle>(*member)? else {
                        return Ok((0, (false, false)));
                    };
                    let size = r.output::<Size>(&bundle)?.unwrap();
                    let lot =
                        worth_query_decl::lowering::GroupRef::<ByLot>::new(bundle.owner(), (1,));
                    let proved = matches!(r.output::<CheckLot>(&lot)?, Some(Verdict::Proved(_)));
                    assert_eq!(proved, r.check::<CheckLot>(&lot)? == CheckVerdict::Pass);
                    Ok((
                        size,
                        (
                            proved,
                            r.check::<CheckCost>(bundle.owner())? == CheckVerdict::Pass,
                        ),
                    ))
                })
                .open()?
                .0;
        let s = home.session(principal(&home, "packer", OWNER))?;
        let clerk = home.session(principal(&home, "clerk", VIEWER))?;
        let ((a, b), _) = s.act(Run::fresh(SeedBundle {}))?.executed()?;
        let read = |size, ready| -> Result<(), Error> {
            let pin = s.pin()?;
            let bundle = pin.component_of::<Bundle>(b)?.unwrap();
            assert_eq!(
                pin.output::<Ready>(&bundle)?,
                Some(if ready { size } else { 0 })
            );
            assert_eq!(pin.once::<Inspect>(b)?, (size, (ready, true)));
            assert_eq!(clerk.pin()?.once::<Inspect>(b)?, (size, (ready, false)));
            Ok(())
        };
        assert!(matches!(
            s.pin()?.once::<OnlyLot>(b),
            Err(ref __e) if __e.code() == "HOST_OUTSIDE_FOOTPRINT"));
        read(2, false)?;
        s.act(Run::fresh(SetCartonLot { carton: a, lot: 1 }))?
            .executed()?;
        read(2, true)?;
        s.act(Run::fresh(Untie { a, b }))?.executed()?;
        read(1, true)?;
        let outside = home.session(entrant(&home, "outsider"))?;
        assert_eq!(outside.pin()?.once::<Inspect>(b)?, (0, (false, false)));
        Ok(())
    }
}
