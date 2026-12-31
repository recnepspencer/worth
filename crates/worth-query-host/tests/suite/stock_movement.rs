//! The field owns one merge choice, including both halves of the selected edge.
mod settlement;
use super::fixture::{config, grant, principal, EDITOR, OWNER};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, Disclosed, EntityRef, RebacPolicy, WorthAction,
    WorthSchema,
};
use worth_query_host::{
    Acted, Error, GrantTarget, Home, LandingOutcome, RamDisk, RamMedia, Run, Session, Side,
    SnapshotRead, MAIN,
};

#[derive(WorthSchema)]
#[worth(entity = "stock.bin")]
pub struct Bin {
    pub aisle: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "stock.movement")]
pub struct Movement {
    #[worth(link=Destination)]
    pub bin: Option<EntityRef<Bin>>,
}

#[derive(WorthSchema)]
#[worth(relation="stock.destination",from=Movement,to=Bin,max_out=1,on_delete=block)]
pub struct Destination;

#[derive(WorthSchema)]
#[worth(entity = "stock.private_movement")]
pub struct PrivateMovement {
    #[worth(link = PrivateDestination, sensitive)]
    pub bin: Option<EntityRef<Bin>>,
}

#[derive(WorthSchema)]
#[worth(relation="stock.private_destination",from=PrivateMovement,to=Bin,max_out=1,on_delete=block)]
pub struct PrivateDestination;

#[derive(WorthAction)]
#[worth(action = "stock.move", writes(Movement, PrivateMovement, Bin))]
pub struct Move {}

worth_program! {
    pub struct Stockroom;
    name:"stock.room",
    entities:[Movement,PrivateMovement,Bin],
    relations:[Destination, PrivateDestination],
    actions:[Move],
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
    let (home, _) = Home::<Stockroom>::open(RamMedia::new(&RamDisk::new()), config())?;
    let who = principal(&home, "manager", OWNER);
    let s = home.session(who)?;
    let ((item, bins), _) = s
        .act::<Move, _>(Run::Fresh, who, None, |d| {
            let bins = [
                d.insert(Bin { aisle: 1 })?,
                d.insert(Bin { aisle: 2 })?,
                d.insert(Bin { aisle: 3 })?,
            ];
            Ok((d.insert(Movement { bin: Some(bins[0]) })?, bins))
        })?
        .executed()?;
    let change = |target| {
        s.act::<Move, _>(Run::Fresh, who, None, |d| {
            d.set(item, Movement::BIN, target)
        })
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
    let mut review = branches.review(fork)?;
    assert_eq!(review.edge_conflicts().count(), 0);
    let [conflict] = review.field_conflicts() else {
        return Err("expected a single field conflict".into());
    };
    assert_eq!(conflict.is(Movement::BIN), Some(item));
    let conflict = conflict.clone();
    review.choose(&conflict, Side::Source)?;
    assert!(matches!(
        branches.land(review, None)?,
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
    assert!(limited.pin()?.get(item)?.is_some());
    assert!(limited.pin()?.get(bins[1])?.is_none());
    let before = s.pin()?.commit();
    assert!(limited
        .act::<Move, _>(Run::Fresh, clerk, None, |d| d.set(
            item,
            Movement::BIN,
            None
        ))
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
        let (home, _) = Home::<Stockroom>::open(RamMedia::new(&RamDisk::new()), config())?;
        let who = principal(&home, "manager", OWNER);
        let s = home.session(who)?;
        let ((item, bin), _) = s
            .act::<Move, _>(Run::Fresh, who, None, |d| {
                let bin = d.insert(Bin { aisle: 1 })?;
                Ok((
                    d.insert(PrivateMovement {
                        bin: filled.then_some(bin),
                    })?,
                    bin,
                ))
            })?
            .executed()?;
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
        assert!(limited.pin()?.get(bin)?.is_none());
        let before = s.pin()?.commit();
        let error = limited
            .act::<Move, _>(Run::Fresh, clerk, None, |d| {
                d.set(item, PrivateMovement::BIN, None)
            })
            .and_then(Acted::executed)
            .err()
            .ok_or("withheld link cleared")?;
        assert!(
            matches!(error, Error::NotFound(id) if id == item.id()),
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
        let (home, _) = Home::<Stockroom>::open(RamMedia::new(&RamDisk::new()), config())?;
        let who = principal(&home, "manager", OWNER);
        let s = home.session(who)?;
        let (bins, _) = s
            .act::<Move, _>(Run::Fresh, who, None, |d| {
                Ok([
                    d.insert(Bin { aisle: 1 })?,
                    d.insert(Bin { aisle: 2 })?,
                    d.insert(Bin { aisle: 3 })?,
                ])
            })?
            .executed()?;
        let (item, _) = s
            .act::<Move, _>(Run::Fresh, who, None, |d| {
                d.insert(Movement {
                    bin: linked.then_some(bins[0]),
                })
            })?
            .executed()?;
        Ok(Self { s, bins, item })
    }

    fn unrelated(&self) -> Test {
        self.s
            .act::<Move, _>(Run::Fresh, self.s.principal(), None, |d| {
                d.set(self.bins[2], Bin::AISLE, 99)
            })?
            .executed()?;
        Ok(())
    }

    fn merge_delete(&self) -> Test {
        let branches = self.s.branches();
        let fork = branches.create("remove")?;
        branches.switch(fork)?;
        self.s
            .act::<Move, _>(Run::Fresh, self.s.principal(), None, |d| {
                d.delete(self.item)
            })?
            .executed()?;
        branches.switch(MAIN)?;
        self.unrelated()?;
        branches.merge_branch(fork, None, None)?;
        assert_eq!(self.s.pin()?.row(self.bins[2])?.aisle, 99);
        Ok(())
    }

    fn gone(&self) -> Test {
        let pin = self.s.pin()?;
        assert!(pin.get(self.item)?.is_none());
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
        .act::<Move, _>(Run::Fresh, gesture.principal(), None, |d| {
            d.delete(stock.item)
        })?
        .executed()?;
    stock.unrelated()?;
    gesture.adopt()?;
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
        .act::<Move, _>(Run::Fresh, stock.s.principal(), None, |d| {
            d.set(stock.item, Movement::BIN, None)?;
            d.delete(stock.bins[0])
        })?
        .executed()?;
    branches.switch(MAIN)?;
    stock.unrelated()?;
    branches.merge_branch(fork, None, None)?;
    let pin = stock.s.pin()?;
    assert!(pin.get(stock.bins[0])?.is_none());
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
                s.act::<Move, _>(Run::Fresh, s.principal(), None, |d| {
                    if linking == side {
                        d.set(item, Movement::BIN, Some(bins[0]))
                    } else {
                        d.delete(bins[0])
                    }
                })?
                .executed()?;
            }
            let mut review = branches.review(fork)?;
            assert_eq!(review.edge_conflicts().count(), 0);
            let [conflict] = review.field_conflicts() else {
                return Err("expected a reference conflict".into());
            };
            assert_eq!(conflict.is(Movement::BIN), Some(item));
            let conflict = conflict.clone();
            review.choose(&conflict, keep)?;
            assert!(matches!(
                branches.land(review, None)?,
                LandingOutcome::Landed { .. }
            ));
            if keep == linking {
                check(&s, item, bins, Some(bins[0]))?;
                assert_eq!(s.pin()?.row(bins[0])?.aisle, 1);
            } else {
                let pin = s.pin()?;
                assert!(pin.get(bins[0])?.is_none());
                assert_eq!(pin.row(item)?.bin, None);
                assert!(pin.neighbors::<Destination>(item, 2)?.steps().is_empty());
            }
        }
    }
    Ok(())
}

#[test]
fn edit_vector_matches_source_field_and_both_directions_through_deletion() -> Test {
    use super::lean_vectors::{definition, numbers};
    let lean = include_str!("../../../../proofs/lean/relational/ReferenceAdmission.lean");
    let stock = Stock::new(false)?;
    let [a, b, _] = stock.bins;
    let mut observed = Vec::new();
    for op in numbers(definition(lean, "editScript")) {
        if op == 3 {
            stock.merge_delete()?;
        } else {
            let next = match op {
                0 => None,
                1 => Some(a),
                2 => Some(b),
                _ => return Err("unknown edit".into()),
            };
            stock
                .s
                .act::<Move, _>(Run::Fresh, stock.s.principal(), None, |d| {
                    d.set(stock.item, Movement::BIN, next)
                })?
                .executed()?;
        }
        let pin = stock.s.pin()?;
        let row = pin.get(stock.item)?;
        let mut field = 0;
        let mut forward = 0;
        let mut reverse = 0;
        for (bit, bin) in [(1, a), (2, b)] {
            if row
                .as_ref()
                .is_some_and(|movement| movement.bin == Some(bin))
            {
                field = bit;
            }
            if pin.edge::<Destination>(stock.item, bin)? {
                forward |= bit;
            }
            let incoming = pin.neighbors_in::<Destination>(bin, 2)?;
            if !incoming.steps().is_empty() {
                assert_eq!(incoming.steps().len(), 1);
                assert_eq!(incoming.steps()[0].1.id()?, stock.item);
                reverse |= bit;
            }
        }
        observed.extend([u64::from(row.is_some()), field, forward, reverse]);
    }
    assert_eq!(observed, numbers(definition(lean, "editVector")));
    Ok(())
}
