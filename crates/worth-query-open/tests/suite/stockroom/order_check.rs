//! A check that cannot finish its walk has no verdict, and says so to those
//! who may read it. An unfinished walk is the platform's stop and an unpaid
//! pick the check's own refusal. Whoever may read neither cannot tell which
//! of the two kept a commit from landing.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use worth_query_ops::TraversalLimit;

use super::pick_order::Wave;
use crate::suite::fixture::{config, principal, OWNER};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, CheckVerdict, EntityRef, Footprint,
    ProducerRefusal, RebacPolicy, TopologicalRank, Verdict, WorthAction, WorthEntity,
    WorthProducer, WorthReach, WorthRelation,
};
use worth_query_host::{Acted, Draft, Error, Run, Session, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "stock.pick", disclosed_with = Wave)]
pub struct Pick {
    pub wave: EntityRef<Wave>,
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

#[derive(WorthAction)]
#[worth(name = "stock.reorder", writes(Wave, Pick, InWave, Before))]
pub struct Reorder {}

worth_program! {
    pub struct Picking;
    name: "stock.picking", entities: [Wave, Pick], relations: [InWave, Before],
    topological_ranks: [TopologicalRank::new(Pick::RANK, &InWave::RELATION, &[Before::RELATION])],
    reaches: [Next], producers: [CheckOrder], actions: [Reorder],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn reorder<R>(
    session: &Session<Picking>,
    mut write: impl FnMut(&mut Draft<'_, Picking, Reorder>) -> Result<R, Error>,
) -> Result<R, Error> {
    session
        .act(Run::fresh(session.principal(), Reorder {}), |draft, _| {
            write(draft)
        })
        .and_then(Acted::executed)
        .map(|(answer, _)| answer)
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
    let [first, middle, last] = reorder(&owner, |d| {
        let wave = d.insert(Wave { number: 1 })?;
        let mut pick = |rank| {
            let row = Pick {
                wave,
                rank,
                first: None,
                bonus: 3,
            };
            let pick = d.insert(row)?;
            d.relate::<InWave>(pick, wave)?;
            Ok::<_, Error>(pick)
        };
        Ok([pick(0)?, pick(1)?, pick(2)?])
    })
    .unwrap();
    reorder(&owner, |d| {
        d.relate::<Before>(first, middle)?;
        d.set(middle, Pick::FIRST, Some(first))
    })
    .unwrap();
    let verdict = |session: &Session<Picking>, pick| {
        session.pin().unwrap().check::<CheckOrder>(pick).unwrap()
    };
    assert_eq!(verdict(&owner, middle), CheckVerdict::Pass);
    assert_eq!(verdict(&picker, middle), CheckVerdict::NotRun);
    let head = owner.pin().unwrap().commit();
    let too_far = |session: &Session<Picking>| {
        reorder(session, |d| {
            d.relate::<Before>(middle, last)?;
            d.set(last, Pick::FIRST, Some(first))
        })
        .unwrap_err()
    };
    let unpaid = |session: &Session<Picking>| {
        reorder(session, |d| d.set(middle, Pick::BONUS, -4)).unwrap_err()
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
