//! Mutual reads of emitted pegs form a cycle even when the board starts
//! level. A named peg that only depends on a scalar has a lawful order.
use super::fixture::{config, principal, OWNER};
use crate::suite::fixture::Ordinal;
use worth_query_decl::lowering::ProgramScope;
use worth_query_decl::lowering::{Declares, Entity};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthBinaryValue,
    WorthEntity, WorthIndex, WorthNameRole, WorthNamingScheme, WorthProducer, WorthQuery,
};
use worth_query_host::{Acted, Draft, Error, InstalledAction, Run, SnapshotRead};
use worth_query_open::{NamePlan, RamDisk, RamMedia};
#[derive(WorthEntity)]
#[worth(name = "seesaw.board")]
pub struct Board {
    pub tilted: bool,
}

#[derive(WorthEntity)]
#[worth(name = "seesaw.left_peg", disclosed_with = Board, via=board, local_key=Ordinal)]
pub struct LeftPeg {
    pub board: EntityRef<Board>,
    pub height: u64,
}

#[derive(WorthEntity)]
#[worth(name = "seesaw.right_peg", disclosed_with = Board, via=board, local_key=Ordinal)]
pub struct RightPeg {
    pub board: EntityRef<Board>,
}

/// Every change in height also updates a managed index.
#[derive(WorthIndex)]
#[worth(name = "seesaw.heights", on = LeftPeg, ordered(height))]
pub struct Heights;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "seesaw.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(WorthNamingScheme)]
#[worth(name = "seesaw.left_names", entity = LeftPeg, role = Role)]
pub struct LeftNames;

#[derive(WorthNamingScheme)]
#[worth(name = "seesaw.right_names", entity = RightPeg, role = Role)]
pub struct RightNames;

#[derive(WorthQuery)]
#[worth(name = "seesaw.lefts", from = LeftPeg, public, order_by(board))]
pub struct Lefts;

#[derive(WorthQuery)]
#[worth(name = "seesaw.rights", from = RightPeg, public, order_by(board))]
pub struct Rights;

/// Reads the right peg to decide whether the left peg stands.
#[derive(WorthProducer)]
#[worth(name = "seesaw.lift", subject = Board, output = u64, emits(LeftPeg), reads(Board::TILTED, RightPeg::BOARD))]
pub struct Lift;

/// Reads the left peg to decide whether the right peg stands.
#[derive(WorthProducer)]
#[worth(name = "seesaw.follow", subject = Board, output = u64, emits(RightPeg), reads(Board::TILTED, LeftPeg::BOARD))]
pub struct Follow;

/// The height the left peg stands at, from the board alone.
#[derive(WorthProducer)]
#[worth(name = "seesaw.height", subject = Board, output = u64, reads(Board::TILTED))]
pub struct Height;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "seesaw.tilt_op")]
#[repr(u8)]
pub enum TiltOp {
    Insert {
        tilted: bool,
    } = 1,
    SetTilted {
        board: EntityRef<Board>,
        tilted: bool,
    } = 2,
}

#[derive(WorthAction)]
#[worth(name = "seesaw.tilt", writes(Board))]
pub struct Tilt {
    pub op: TiltOp,
}

impl<P: ProgramScope + Declares<Entity, Board>> InstalledAction<P> for Tilt {
    type Output = Option<EntityRef<Board>>;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Output, Error> {
        match input.op {
            TiltOp::Insert { tilted } => Ok(Some(d.insert(Board { tilted })?)),
            TiltOp::SetTilted { board, tilted } => {
                d.set(board, Board::TILTED, tilted)?;
                Ok(None)
            }
        }
    }
}

worth_program! {
    pub struct Seesaw;
    name: "seesaw.core",



    declare: [Heights, Board, LeftPeg, RightPeg, Lift, Follow, Tilt, LeftNames, RightNames, Lefts, Rights],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn names_that_wake_each_other_forever_refuse_the_commit_at_once() {
    // The feedback is visible at declaration time. No callback may run,
    // even if its first execution would skip the conditional name read.
    let opened =
        worth_query_open::HomeBuilder::<Seesaw>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_row_producer::<Lift>(|_, _, _| unreachable!())
            .bind_row_producer::<Follow>(|_, _, _| unreachable!())
            .open();
    let Err(worth_query_runtime::ErrorInner::ProducerOrder {
        problem: worth_relational::OrderProblem::Cycle,
        path,
    }) = opened.map_err(worth_query_runtime::error_into_inner)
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
#[worth(name = "seesaw.raise", subject = Board, output = u64, uses(Height), emits(LeftPeg), reads(Board::TILTED))]
pub struct Raise;

worth_program! {
    pub struct Stand;
    name: "seesaw.stand",



    declare: [Heights, Board, LeftPeg, Raise, Height, Tilt, LeftNames, Lefts],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_writer_held_for_its_names_still_reads_the_scalar_it_waits_on() {
    let home =
        worth_query_open::HomeBuilder::<Stand>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_row_producer::<Raise>(|r, board, rows| {
                let height = r.output::<Height>(board)?.unwrap();
                let peg = rows.put(Ordinal(0), NewLeftPeg { height })?;
                rows.name(peg, NamePlan::birth::<LeftNames>(&Ordinal(0)))?;
                Ok(height)
            })
            .bind_producer::<Height>(|r, board| {
                Ok(2 + u64::from(r.read_field(board, Board::TILTED)?))
            })
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "player", OWNER);
    let s = home.session(who).unwrap();
    let (board, _) = s
        .act(Run::fresh(Tilt {
            op: TiltOp::Insert { tilted: false },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let board = board.unwrap();
    let pin = s.pin().unwrap();
    let peg = pin.query(Lefts).unwrap().rows()[0].id().unwrap();
    let name = pin.name_of(peg.id()).unwrap().unwrap();
    assert_eq!(pin.row(peg).unwrap().height, 2);
    s.act(Run::fresh(Tilt {
        op: TiltOp::SetTilted {
            board,
            tilted: true,
        },
    }))
    .and_then(Acted::executed)
    .unwrap();
    let raised = s.pin().unwrap();
    assert_eq!(raised.row(peg).unwrap().height, 3);
    assert_eq!(raised.name_of(peg.id()).unwrap(), Some(name));
}
