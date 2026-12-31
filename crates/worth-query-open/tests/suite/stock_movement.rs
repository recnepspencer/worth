//! The field owns one merge choice, including both halves of the selected edge.
use worth_query_ops::OpsReadExt;
mod settlement;
use super::fixture::{config, grant, principal, EDITOR, OWNER};
use worth_query_decl::lowering::Disclosed;
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, RebacPolicy, WorthBinaryValue,
    WorthEntity,
};
use worth_query_host::{
    Acted, Error, GrantTarget, LandingOutcome, Run, Session, Side, SnapshotRead, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "stock.bin")]
pub struct Bin {
    pub aisle: u64,
}

#[derive(WorthEntity)]
#[worth(name = "stock.movement")]
pub struct Movement {
    #[worth(link=Destination)]
    pub bin: Option<EntityRef<Bin>>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="stock.destination",from=Movement,to=Bin,max_out=1,on_delete=block)]
pub struct Destination;

#[derive(WorthEntity)]
#[worth(name = "stock.private_movement")]
pub struct PrivateMovement {
    #[worth(link = PrivateDestination, sensitive)]
    pub bin: Option<EntityRef<Bin>>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="stock.private_destination",from=PrivateMovement,to=Bin,max_out=1,on_delete=block)]
pub struct PrivateDestination;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "stock.move_op")]
#[repr(u8)]
pub enum MoveOp {
    SeedThreeAndMovement = 1,
    SeedPrivateMovement {
        filled: bool,
    } = 2,
    DeleteMovement {
        row: EntityRef<Movement>,
    } = 3,
    DeleteBin {
        row: EntityRef<Bin>,
    } = 4,
    SetMovementBin {
        row: EntityRef<Movement>,
        bin: Option<EntityRef<Bin>>,
    } = 5,
}

#[derive(Debug, Default)]
pub struct MoveOut {
    pub bins: Vec<EntityRef<Bin>>,
    pub movements: Vec<EntityRef<Movement>>,
    pub privates: Vec<EntityRef<PrivateMovement>>,
}

pub type Move = MoveStock;
#[worth_query_host::action(name = "stock.move", writes(Movement, PrivateMovement, Bin))]
pub fn move_stock(
    d: &mut worth_query_host::Draft<'_, Stockroom, Move>,
    ops: worth_query_decl::BoundedVec<MoveOp, 4096>,
) -> Result<MoveOut, Error> {
    let mut out = MoveOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            MoveOp::SeedThreeAndMovement => {
                let bins = [
                    d.insert(Bin { aisle: 1 })?,
                    d.insert(Bin { aisle: 2 })?,
                    d.insert(Bin { aisle: 3 })?,
                ];
                let item = d.insert(Movement { bin: Some(bins[0]) })?;
                out.bins.extend(bins);
                out.movements.push(item);
            }
            MoveOp::SeedPrivateMovement { filled } => {
                let bin = d.insert(Bin { aisle: 1 })?;
                let item = d.insert(PrivateMovement {
                    bin: filled.then_some(bin),
                })?;
                out.bins.push(bin);
                out.privates.push(item);
            }
            MoveOp::DeleteMovement { row } => d.delete(row)?,
            MoveOp::DeleteBin { row } => d.delete(row)?,
            MoveOp::SetMovementBin { row, bin } => d.set(row, Movement::BIN, bin)?,
        }
    }
    Ok(out)
}

#[worth_query_host::action(name = "stock.room.set_movement_bin", writes(Movement::BIN))]
pub fn set_movement_bin(
    d: &mut worth_query_host::Draft<'_, Stockroom, SetMovementBin>,
    row: worth_query_decl::EntityRef<Movement>,
    value: Option<EntityRef<Bin>>,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Movement::BIN, value)
}

#[worth_query_host::action(
    name = "stock.room.set_private_movement_bin",
    writes(PrivateMovement::BIN)
)]
pub fn set_private_movement_bin(
    d: &mut worth_query_host::Draft<'_, Stockroom, SetPrivateMovementBin>,
    row: worth_query_decl::EntityRef<PrivateMovement>,
    value: Option<EntityRef<Bin>>,
) -> Result<(), worth_query_host::Error> {
    d.set(row, PrivateMovement::BIN, value)
}

#[worth_query_host::action(name = "stock.room.insert_movement", writes(Movement))]
pub fn insert_movement(
    d: &mut worth_query_host::Draft<'_, Stockroom, InsertMovement>,
    scope: Option<u64>,
    bin: Option<EntityRef<Bin>>,
) -> Result<worth_query_decl::EntityRef<Movement>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Movement { bin }),
        None => d.insert(Movement { bin }),
    }
}

#[worth_query_host::action(name = "stock.room.set_bin_aisle", writes(Bin::AISLE))]
pub fn set_bin_aisle(
    d: &mut worth_query_host::Draft<'_, Stockroom, SetBinAisle>,
    row: worth_query_decl::EntityRef<Bin>,
    value: u64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Bin::AISLE, value)
}

#[worth_query_host::action(name = "stock.room.act_new", writes(Movement, PrivateMovement, Bin))]
pub fn act_new(
    d: &mut worth_query_host::Draft<'_, Stockroom, ActNew>,
) -> Result<[worth_query_decl::EntityRef<Bin>; 3], worth_query_host::Error> {
    Ok([
        d.insert(Bin { aisle: 1 })?,
        d.insert(Bin { aisle: 2 })?,
        d.insert(Bin { aisle: 3 })?,
    ])
}

#[worth_query_host::action(name = "stock.room.seed_movement_and_bins", writes(Movement, Bin))]
pub fn seed_movement_and_bins(
    d: &mut worth_query_host::Draft<'_, Stockroom, SeedMovementAndBins>,
) -> Result<(EntityRef<Movement>, EntityRef<Bin>, EntityRef<Bin>), Error> {
    Ok((
        d.insert(Movement { bin: None })?,
        d.insert(Bin { aisle: 1 })?,
        d.insert(Bin { aisle: 2 })?,
    ))
}

#[worth_query_host::action(name = "stock.room.replace_bin", writes(Movement::BIN, Bin))]
pub fn replace_bin(
    d: &mut worth_query_host::Draft<'_, Stockroom, ReplaceBin>,
    item: EntityRef<Movement>,
    old_bin: EntityRef<Bin>,
) -> Result<(), Error> {
    let replacement = d.insert(Bin { aisle: 1 })?;
    d.set(item, Movement::BIN, Some(replacement))?;
    d.delete(old_bin)
}

worth_program! {
    pub struct Stockroom;
    name:"stock.room",



    declare: [Movement,PrivateMovement,Bin, Move, Destination, PrivateDestination, SetMovementBin, SetPrivateMovementBin, InsertMovement, SetBinAisle, ActNew, SeedMovementAndBins, ReplaceBin],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Test = Result<(), Box<dyn std::error::Error>>;

fn check(
    session: &Session<Stockroom>,
    item: EntityRef<Movement>,
    bins: [EntityRef<Bin>; 3],
    expected: Option<EntityRef<Bin>>,
) -> Test {
    let pin = session.pin()?;
    assert_eq!(pin.row(item)?.bin, expected);
    assert_eq!(
        pin.neighbors::<Destination>(item, 2)?.steps().len(),
        usize::from(expected.is_some())
    );
    for bin in bins {
        assert_eq!(pin.edge::<Destination>(item, bin)?, Some(bin) == expected);
        let reverse = pin.neighbors_in::<Destination>(bin, 2)?;
        assert_eq!(reverse.steps().len(), usize::from(Some(bin) == expected));
        if Some(bin) == expected {
            assert_eq!(reverse.steps()[0].1.id()?, item);
        }
    }
    Ok(())
}

#[test]
fn destination_changes_once() -> Test {
    let (home, _) =
        worth_query_open::HomeBuilder::<Stockroom>::new(RamMedia::new(&RamDisk::new()), config())
            .open()?;
    let who = principal(&home, "manager", OWNER);
    let s = home.session(who)?;
    let (out, _) = s
        .act(Run::fresh(Move {
            ops: worth_query_decl::BoundedVec::new(vec![MoveOp::SeedThreeAndMovement]).unwrap(),
        }))?
        .executed()?;
    let item = out.movements[0];
    let bins = [out.bins[0], out.bins[1], out.bins[2]];
    let change = |target| {
        s.act(Run::fresh(SetMovementBin {
            row: item,
            value: target,
        }))
        .and_then(Acted::executed)
    };
    check(&s, item, bins, Some(bins[0]))?;
    let branches = s.branches();
    let fork = branches.create("restock")?;
    branches.switch(fork)?;
    change(Some(bins[1]))?;
    branches.switch(MAIN)?;
    change(Some(bins[2]))?;
    check(&s, item, bins, Some(bins[2]))?;
    let mut review = branches.review(worth_query_host::ReviewTarget::Merge(fork))?;
    assert_eq!(
        review
            .conflicts()
            .iter()
            .filter(|c| matches!(
                c,
                worth_query_host::Conflict::Relation { .. }
                    | worth_query_host::Conflict::Name { .. }
                    | worth_query_host::Conflict::Unique { .. }
            ))
            .count(),
        0
    );
    let [conflict] = review.conflicts() else {
        return Err("expected a single field conflict".into());
    };
    assert_eq!(conflict.matches_field(Movement::BIN), Some(item));
    let conflict = conflict.clone();
    review.resolve(&conflict, Side::Source)?;
    assert!(matches!(
        review.commit(None, None)?,
        LandingOutcome::Landed { .. }
    ));
    check(&s, item, bins, Some(bins[1]))?;

    let clerk = home.govern(|tx| tx.set_principal(b"clerk", true))?.0;
    grant(&home, ("counter", clerk), EDITOR, GrantTarget::Branch(MAIN));
    grant(
        &home,
        ("movement", clerk),
        EDITOR,
        GrantTarget::Entity(item.id()),
    );
    let limited = home.session(clerk)?;
    assert!(limited.pin()?.get_row(item)?.is_some());
    assert!(limited.pin()?.get_row(bins[1])?.is_none());
    let before = s.pin()?.commit();
    assert!(limited
        .act(Run::fresh(SetMovementBin {
            row: item,
            value: None
        }))
        .and_then(Acted::executed)
        .is_err());
    assert_eq!(s.pin()?.commit(), before);
    check(&s, item, bins, Some(bins[1]))?;
    change(None)?;
    check(&s, item, bins, None)
}

#[test]
fn withheld_destination_gives_the_same_refusal_as_a_withheld_empty_field() -> Test {
    let attempt = |filled: bool| -> Result<_, Box<dyn std::error::Error>> {
        let (home, _) = worth_query_open::HomeBuilder::<Stockroom>::new(
            RamMedia::new(&RamDisk::new()),
            config(),
        )
        .open()?;
        let who = principal(&home, "manager", OWNER);
        let s = home.session(who)?;
        let (out, _) = s
            .act(Run::fresh(Move {
                ops: worth_query_decl::BoundedVec::new(vec![MoveOp::SeedPrivateMovement {
                    filled,
                }])
                .unwrap(),
            }))?
            .executed()?;
        let (item, bin) = (out.privates[0], out.bins[0]);
        let clerk = home.govern(|tx| tx.set_principal(b"clerk", true))?.0;
        let access = &[Ability::Read, Ability::Write];
        grant(&home, ("branch", clerk), access, GrantTarget::Branch(MAIN));
        grant(
            &home,
            ("movement", clerk),
            access,
            GrantTarget::Entity(item.id()),
        );
        let limited = home.session(clerk)?;
        assert_eq!(limited.pin()?.view(item)?.bin, Disclosed::Withheld);
        assert!(limited.pin()?.get_row(bin)?.is_none());
        let before = s.pin()?.commit();
        let error = limited
            .act(Run::fresh(SetPrivateMovementBin {
                row: item,
                value: None,
            }))
            .and_then(Acted::executed)
            .err()
            .ok_or("withheld link cleared")?;
        assert!(
            matches!(error, ref __e if __e.not_found() == Some(item.id())),
            "{error:?}"
        );
        assert_eq!(s.pin()?.commit(), before);
        Ok((
            format!("{error:?}").into_bytes(),
            error.to_string().into_bytes(),
        ))
    };
    assert_eq!(attempt(false)?, attempt(true)?);
    Ok(())
}

struct Stock {
    s: Session<Stockroom>,
    bins: [EntityRef<Bin>; 3],
    item: EntityRef<Movement>,
}

impl Stock {
    fn new(linked: bool) -> Result<Self, Error> {
        let (home, _) = worth_query_open::HomeBuilder::<Stockroom>::new(
            RamMedia::new(&RamDisk::new()),
            config(),
        )
        .open()?;
        let who = principal(&home, "manager", OWNER);
        let s = home.session(who)?;
        let (bins, _) = s.act(Run::fresh(ActNew {}))?.executed()?;
        let (item, _) = s
            .act(Run::fresh(InsertMovement {
                scope: None,
                bin: linked.then_some(bins[0]),
            }))?
            .executed()?;
        Ok(Self { s, bins, item })
    }

    fn unrelated(&self) -> Test {
        self.s
            .act(Run::fresh(SetBinAisle {
                row: self.bins[2],
                value: 99,
            }))?
            .executed()?;
        Ok(())
    }

    fn merge_delete(&self) -> Test {
        let branches = self.s.branches();
        let fork = branches.create("remove")?;
        branches.switch(fork)?;
        self.s
            .act(Run::fresh(Move {
                ops: worth_query_decl::BoundedVec::new(vec![MoveOp::DeleteMovement {
                    row: self.item,
                }])
                .unwrap(),
            }))?
            .executed()?;
        branches.switch(MAIN)?;
        self.unrelated()?;
        branches.merge_branch(fork, None, None)?;
        assert_eq!(self.s.pin()?.row(self.bins[2])?.aisle, 99);
        Ok(())
    }

    fn gone(&self) -> Test {
        let pin = self.s.pin()?;
        assert!(pin.get_row(self.item)?.is_none());
        for bin in self.bins {
            assert!(!pin.edge::<Destination>(self.item, bin)?);
            assert!(pin.neighbors_in::<Destination>(bin, 2)?.steps().is_empty());
        }
        Ok(())
    }
}

#[test]
fn deleting_a_linked_source_merges_with_an_unrelated_edit() -> Test {
    let stock = Stock::new(true)?;
    stock.merge_delete()?;
    stock.gone()
}

#[test]
fn reverting_a_linked_insert_removes_the_source_and_its_incidence() -> Test {
    let stock = Stock::new(true)?;
    let birth = stock.s.pin()?.commit();
    stock.s.branches().revert_commit(birth)?;
    stock.gone()
}

#[test]
fn adopting_a_gesture_that_deletes_a_linked_source_removes_its_incidence() -> Test {
    let stock = Stock::new(true)?;
    let gesture = stock.s.begin_gesture()?;
    gesture
        .act(Run::fresh(Move {
            ops: worth_query_decl::BoundedVec::new(vec![MoveOp::DeleteMovement {
                row: stock.item,
            }])
            .unwrap(),
        }))?
        .executed()?;
    stock.unrelated()?;
    gesture.adopt(None)?;
    stock.gone()
}

#[test]
fn clearing_a_link_and_deleting_its_target_land_together() -> Test {
    let stock = Stock::new(true)?;
    let branches = stock.s.branches();
    let fork = branches.create("clear")?;
    branches.switch(fork)?;
    stock
        .s
        .act(Run::fresh(Move {
            ops: worth_query_decl::BoundedVec::new(vec![
                MoveOp::SetMovementBin {
                    row: stock.item,
                    bin: None,
                },
                MoveOp::DeleteBin { row: stock.bins[0] },
            ])
            .unwrap(),
        }))?
        .executed()?;
    branches.switch(MAIN)?;
    stock.unrelated()?;
    branches.merge_branch(fork, None, None)?;
    let pin = stock.s.pin()?;
    assert!(pin.get_row(stock.bins[0])?.is_none());
    assert_eq!(pin.row(stock.item)?.bin, None);
    assert!(pin
        .neighbors::<Destination>(stock.item, 2)?
        .steps()
        .is_empty());
    Ok(())
}

#[test]
fn a_concurrent_target_delete_is_reviewed_once_on_the_source_field() -> Test {
    for linking in [Side::Target, Side::Source] {
        for keep in [Side::Target, Side::Source] {
            let Stock { s, bins, item } = Stock::new(false)?;
            let branches = s.branches();
            let fork = branches.create("diverge")?;
            for (branch, side) in [(fork, Side::Source), (MAIN, Side::Target)] {
                branches.switch(branch)?;
                let op = if linking == side {
                    MoveOp::SetMovementBin {
                        row: item,
                        bin: Some(bins[0]),
                    }
                } else {
                    MoveOp::DeleteBin { row: bins[0] }
                };
                s.act(Run::fresh(Move {
                    ops: worth_query_decl::BoundedVec::new(vec![op]).unwrap(),
                }))?
                .executed()?;
            }
            let mut review = branches.review(worth_query_host::ReviewTarget::Merge(fork))?;
            assert_eq!(
                review
                    .conflicts()
                    .iter()
                    .filter(|c| matches!(
                        c,
                        worth_query_host::Conflict::Relation { .. }
                            | worth_query_host::Conflict::Name { .. }
                            | worth_query_host::Conflict::Unique { .. }
                    ))
                    .count(),
                0
            );
            let [conflict] = review.conflicts() else {
                return Err("expected a reference conflict".into());
            };
            assert_eq!(conflict.matches_field(Movement::BIN), Some(item));
            let conflict = conflict.clone();
            review.resolve(&conflict, keep)?;
            assert!(matches!(
                review.commit(None, None)?,
                LandingOutcome::Landed { .. }
            ));
            if keep == linking {
                check(&s, item, bins, Some(bins[0]))?;
                assert_eq!(s.pin()?.row(bins[0])?.aisle, 1);
            } else {
                let pin = s.pin()?;
                assert!(pin.get_row(bins[0])?.is_none());
                assert_eq!(pin.row(item)?.bin, None);
                assert!(pin.neighbors::<Destination>(item, 2)?.steps().is_empty());
            }
        }
    }
    Ok(())
}

mod admission;
