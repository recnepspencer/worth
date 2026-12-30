//! Mutual reads of emitted pegs form a cycle even when the board starts
//! level. A named peg that only depends on a scalar has a lawful order.
use super::fixture::{config, principal, OWNER};
use crate::suite::fixture::Ordinal;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthManagedIndex,
    WorthNameRole, WorthNamingScheme, WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{Acted, Error, Home, NamePlan, RamDisk, RamMedia, Run};
#[derive(WorthSchema)]
#[worth(entity = "seesaw.board")]
pub struct Board {
    pub tilted: bool,
}

#[derive(WorthSchema)]
#[worth(entity = "seesaw.left_peg", disclosed_with = Board, via=board, local_key=Ordinal)]
pub struct LeftPeg {
    pub board: EntityRef<Board>,
    pub height: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "seesaw.right_peg", disclosed_with = Board, via=board, local_key=Ordinal)]
pub struct RightPeg {
    pub board: EntityRef<Board>,
}

/// Every change in height also updates a managed index.
#[derive(WorthManagedIndex)]
#[worth(index = "seesaw.heights", on = LeftPeg, ordered(height))]
pub struct Heights;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "seesaw.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "seesaw.left_names", entity = LeftPeg, role = Role)]
pub struct LeftNames;

#[derive(WorthNamingScheme)]
#[worth(scheme = "seesaw.right_names", entity = RightPeg, role = Role)]
pub struct RightNames;

#[derive(WorthQuery)]
#[worth(query = "seesaw.lefts", from = LeftPeg, public, order_by(board))]
pub struct Lefts;

#[derive(WorthQuery)]
#[worth(query = "seesaw.rights", from = RightPeg, public, order_by(board))]
pub struct Rights;

/// Reads the right peg to decide whether the left peg stands.
#[derive(WorthProducer)]
#[worth(producer = "seesaw.lift", evaluation = fresh, output = u64, reads(Board, RightPeg),
        required, emits(LeftPeg))]
pub struct Lift;

/// Reads the left peg to decide whether the right peg stands.
#[derive(WorthProducer)]
#[worth(producer = "seesaw.follow", evaluation = fresh, output = u64, reads(Board, LeftPeg),
        required, emits(RightPeg))]
pub struct Follow;

/// The height the left peg stands at, from the board alone.
#[derive(WorthProducer)]
#[worth(producer = "seesaw.height", evaluation = fresh, output = u64, reads(Board), required)]
pub struct Height;

#[derive(WorthAction)]
#[worth(action = "seesaw.tilt", writes(Board))]
pub struct Tilt {}

worth_program! {
    pub struct Seesaw;
    name: "seesaw.core",
    entities: [Board, LeftPeg, RightPeg],
    indexes: [Heights],
    actions: [Tilt],
    producers: [Lift, Follow],
    queries: [Lefts, Rights],
    naming: [LeftNames, RightNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn names_that_wake_each_other_forever_refuse_the_commit_at_once() {
    // The feedback is visible at declaration time. No callback may run,
    // even if its first execution would skip the conditional name read.
    let opened = Home::<Seesaw>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<Lift, Board>(|_, _, _| unreachable!())
        .produce_rows::<Follow, Board>(|_, _, _| unreachable!())
        .open();
    let Err(Error::ProducerOrder {
        problem: worth_relational::OrderProblem::Cycle,
        path,
    }) = opened
    else {
        panic!("mutual emitted reads must refuse open")
    };
    let [first, second] = &*path else {
        panic!("expected both writers in the cycle")
    };
    assert_eq!(first.reader, second.writer);
    assert_eq!(second.reader, first.writer);
    assert_ne!(first.reader, second.reader);
}

#[derive(WorthProducer)]
#[worth(producer = "seesaw.raise", evaluation = fresh, output = u64, reads(Board),
        uses(Height), required, emits(LeftPeg))]
pub struct Raise;

worth_program! {
    pub struct Stand;
    name: "seesaw.stand",
    entities: [Board, LeftPeg],
    indexes: [Heights],
    actions: [Tilt],
    producers: [Raise, Height],
    queries: [Lefts],
    naming: [LeftNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_writer_held_for_its_names_still_reads_the_scalar_it_waits_on() {
    let home = Home::<Stand>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<Raise, Board>(|r, board, rows| {
            let height = r.produced::<Height, _>(board)?.unwrap();
            let peg = rows.put(Ordinal(0), NewLeftPeg { height })?;
            rows.name(peg, NamePlan::birth::<LeftNames>(&Ordinal(0)))?;
            Ok(height)
        })
        .produce::<Height, Board>(|r, board| Ok(2 + u64::from(r.field(board, Board::TILTED)?)))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "player", OWNER);
    let s = home.session(who).unwrap();
    let (board, _) = s
        .act::<Tilt, _>(Run::Fresh, who, None, |d| d.insert(Board { tilted: false }))
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let peg = pin.query(Lefts).unwrap().rows()[0].id().unwrap();
    let name = pin.name_of(peg.id()).unwrap().unwrap();
    assert_eq!(pin.row(peg).unwrap().height, 2);
    s.act::<Tilt, _>(Run::Fresh, who, None, |d| d.set(board, Board::TILTED, true))
        .and_then(Acted::executed)
        .unwrap();
    let raised = s.pin().unwrap();
    assert_eq!(raised.row(peg).unwrap().height, 3);
    assert_eq!(raised.name_of(peg.id()).unwrap(), Some(name));
}
