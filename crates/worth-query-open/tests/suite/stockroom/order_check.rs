//! A check that cannot finish its walk has no verdict, and says so to those
//! who may read it. An unfinished walk is the platform's stop and an unpaid
//! pick the check's own refusal. Whoever may read neither cannot tell which
//! of the two kept a commit from landing.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use worth_query_ops::TraversalLimit;

use super::pick_order::Wave;
use crate::suite::fixture::{config, principal, OWNER};
use worth_query_decl::lowering::{CheckVerdict, Footprint};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, ProducerRefusal, RebacPolicy, Verdict,
    WorthEntity, WorthProducer, WorthReach,
};
use worth_query_host::{Draft, Error, Session, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "stock.pick", disclosed_with = Wave)]
pub struct Pick {
    pub wave: EntityRef<Wave>,
    #[worth(rank(group = InWave, along(Before)))]
    pub rank: u64,
    #[worth(weak_ref = "the first pick may have been cancelled")]
    pub first: Option<EntityRef<Pick>>,
    #[worth(sensitive)]
    pub bonus: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.pick_wave", from = Pick, to = Wave)]
pub struct InWave;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.before", from = Pick, to = Pick)]
pub struct Before;

#[derive(WorthReach)]
#[worth(name = "stock.next", over = Pick, along(Before), rows = 2, edges = 1)]
pub struct Next;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "stock.order_reason")]
pub enum OrderReason {
    #[worth(say = "the first pick does not lead here")]
    Unreached,
    #[worth(say = "a bonus of {bonus} pays nobody")]
    Unpaid { bonus: i64 },
}

#[derive(WorthProducer)]
#[worth(
    name = "stock.check_order", subject = Pick, rank = Pick::RANK, owner = Pick::WAVE,
    check(pass = i64, fail = OrderReason), reads(Pick::{FIRST, BONUS}), reaches(Next)
)]
pub struct CheckOrder;

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "stock.reorder_op")]
#[repr(u8)]
pub enum ReorderOp {
    SeedWavePicks = 1,
    LinkAndSetFirst {
        from: EntityRef<Pick>,
        to: EntityRef<Pick>,
        first: EntityRef<Pick>,
    } = 2,
    SetBonus {
        pick: EntityRef<Pick>,
        bonus: i64,
    } = 3,
}

pub type Reorder = ReorderAction;
#[worth_query_host::action(name = "stock.reorder", writes(Wave, Pick, InWave, Before))]
pub fn reorder_action(
    d: &mut Draft<'_, Picking, Reorder>,
    ops: worth_query_decl::BoundedVec<ReorderOp, 4096>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Pick>, 65536>, Error> {
    let mut picks = Vec::new();
    for op in ops.as_slice().iter().cloned() {
        match op {
            ReorderOp::SeedWavePicks => {
                let wave = d.insert(Wave { number: 1 })?;
                for rank in 0..3 {
                    let pick = d.insert(Pick {
                        wave,
                        rank,
                        first: None,
                        bonus: 3,
                    })?;
                    d.relate::<InWave>(pick, wave)?;
                    picks.push(pick);
                }
            }
            ReorderOp::LinkAndSetFirst { from, to, first } => {
                d.relate::<Before>(from, to)?;
                d.set(to, Pick::FIRST, Some(first))?;
            }
            ReorderOp::SetBonus { pick, bonus } => {
                d.set(pick, Pick::BONUS, bonus)?;
            }
        }
    }
    Ok(worth_query_decl::BoundedVec::new(picks)?)
}

worth_program! {
    pub struct Picking;
    name: "stock.picking",
    declare: [Next, Wave, Pick, CheckOrder, Reorder, InWave, Before],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn reorder(
    session: &Session<Picking>,
    ops: impl Into<Vec<ReorderOp>>,
) -> Result<Vec<EntityRef<Pick>>, Error> {
    session
        .act(Reorder {
            ops: worth_query_decl::BoundedVec::new(ops.into()).unwrap(),
        })
        .map(|ids| ids.to_vec())
        .map_err(worth_query_host::Error::from)
}

#[test]
fn an_unfinished_walk_keeps_the_last_verdict_and_tells_only_its_readers_why() {
    let swallows = Arc::new(AtomicBool::new(false));
    let told = swallows.clone();
    let home =
        worth_query_open::HomeBuilder::<Picking>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Pick::RANK, 1, |rank| Footprint::Keys(vec![rank]))
            .bind_producer::<CheckOrder>(move |reads, pick| {
                let bonus = reads.read_field(pick, Pick::BONUS)?;
                let Some(first) = reads.read_field(pick, Pick::FIRST)? else {
                    return Ok(Verdict::NotApplicable);
                };
                let reached = match reads.reaches::<Next>(first, pick) {
                    Err(_) if told.load(Ordering::SeqCst) => return Ok(Verdict::Proved(bonus)),
                    reached => reached?,
                };
                match reached {
                    _ if bonus < 0 => Err(OrderReason::Unpaid { bonus }.into()),
                    true => Ok(Verdict::Proved(bonus)),
                    false => Ok(Verdict::Refuted(OrderReason::Unreached)),
                }
            })
            .open()
            .unwrap()
            .0;
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    let plain = [Ability::Read, Ability::Write];
    let picker = home.session(principal(&home, "picker", &plain)).unwrap();
    let seeded = reorder(&owner, [ReorderOp::SeedWavePicks]).unwrap();
    let [first, middle, last] = [seeded[0], seeded[1], seeded[2]];
    reorder(
        &owner,
        [ReorderOp::LinkAndSetFirst {
            from: first,
            to: middle,
            first,
        }],
    )
    .unwrap();
    let verdict = |session: &Session<Picking>, pick| {
        session.pin().unwrap().check::<CheckOrder>(pick).unwrap()
    };
    assert_eq!(verdict(&owner, middle), CheckVerdict::Pass);
    assert_eq!(verdict(&picker, middle), CheckVerdict::NotRun);
    let head = owner.pin().unwrap().commit();
    let too_far = |session: &Session<Picking>| {
        reorder(
            session,
            [ReorderOp::LinkAndSetFirst {
                from: middle,
                to: last,
                first,
            }],
        )
        .unwrap_err()
    };
    let unpaid = |session: &Session<Picking>| {
        reorder(
            session,
            [ReorderOp::SetBonus {
                pick: middle,
                bonus: -4,
            }],
        )
        .unwrap_err()
    };
    for swallowed in [false, true] {
        swallows.store(swallowed, Ordering::SeqCst);
        let unfinished = too_far(&owner);
        assert!(
            matches!(
                worth_query_runtime::error_inner(&unfinished),
                worth_query_runtime::ErrorInner::ReachIncomplete {
                    reach: "stock.next",
                    limit: TraversalLimit::Rows | TraversalLimit::Edges,
                }
            ),
            "{unfinished:?}"
        );
        assert_eq!(unfinished.interruption(), None, "the request went on");
        let refused = unpaid(&owner);
        assert!(
            matches!(&refused, __e if __e.producer_refusal::<CheckOrder>() == Some(OrderReason::Unpaid { bonus: -4 })),
            "{refused:?}"
        );
        for hidden in [too_far(&picker), unpaid(&picker)] {
            assert!(
                matches!(hidden, ref e if e.code() == "HOST_RELEASE_UNAVAILABLE"),
                "{hidden:?}"
            );
        }
        assert_eq!(owner.pin().unwrap().commit(), head);
        assert_eq!(verdict(&owner, middle), CheckVerdict::Pass);
        assert_eq!(verdict(&owner, last), CheckVerdict::NotApplicable);
    }
}
