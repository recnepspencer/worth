//! A price that cannot be computed, and the price itself, are told only to
//! who may read prices.
use super::*;
use worth_query_decl::lowering::Disclosed;
use worth_query_decl::lowering::WitnessedProducer;
use worth_query_ops::{OpsReadExt, OpsSessionExt, PinnedSnapshotOpsExt};

/// A shop with one pair, and readers of its owners with and without the
/// right to sensitive fields.
fn priced(cost: i64) -> (Shop, Vec<EntityRef<Block>>, [Session<Floor>; 2]) {
    let shop = Shop::new();
    let ids = shop.insert(&[OWNERS[0], OWNERS[1]].map(|owner| (owner, cube([0.0; 3], 1.0))));
    edit(
        &shop.author,
        vec![FloorOp::SetCost {
            block: ids[0],
            cost,
        }],
    );
    let buyer = [Ability::Read, Ability::ReadSensitive];
    let readers = [
        shop.reader("reader", &buyer[..1], &OWNERS),
        shop.reader("buyer", &buyer, &OWNERS),
    ];
    (shop, ids, readers)
}

fn price(session: &Session<Floor>, block: EntityRef<Block>) -> Disclosed<Detailed<i64, Unpriced>> {
    let page = session
        .pin()
        .unwrap()
        .pairs::<FindNear>(worth_query_ops::PairQuery::Left(block))
        .unwrap();
    let rows = page.complete().unwrap();
    rows[0].1.value(Near::PRICE).unwrap()
}

#[test]
fn a_reader_without_the_right_sees_one_row_whether_its_price_failed_or_not() {
    let (paid, unpaid) = (priced(5), priced(-1));
    let seen = |(_, ids, [reader, _]): &(Shop, Vec<_>, [Session<Floor>; 2])| {
        format!("{:?}", near(&reader.pin().unwrap(), ids[0]))
    };
    assert_eq!(seen(&paid), seen(&unpaid));
    assert_eq!(price(&paid.2[0], paid.1[0]), Disclosed::Withheld);
    let of = |shop: &(Shop, Vec<_>, [Session<Floor>; 2])| price(&shop.2[1], shop.1[0]);
    assert_eq!(of(&paid), Disclosed::Present(Detailed::Computed(14)));
    let failed = Detailed::Failed(Unpriced::NoPrice);
    assert_eq!(of(&unpaid), Disclosed::Present(failed));
}

#[test]
fn a_new_cost_prices_the_pair_again_without_deciding_it_again() {
    let (shop, ids, [_, buyer]) = priced(5);
    shop.runs.take();
    edit(
        &shop.author,
        vec![FloorOp::SetCost {
            block: ids[1],
            cost: 3,
        }],
    );
    let (decided, priced) = shop.runs.take();
    assert_eq!((decided.len(), priced.len()), (0, 1));
    let new = Disclosed::Present(Detailed::Computed(16));
    assert_eq!(price(&buyer, ids[0]), new);
}

#[test]
fn a_pair_that_cannot_be_decided_is_a_gap_and_its_commit_lands() {
    let (shop, ids, [reader, _]) = priced(5);
    edit(
        &shop.author,
        vec![FloorOp::SetLoad {
            block: ids[0],
            load: -1,
        }],
    );
    for block in &ids {
        let (rows, gaps) = near(&reader.pin().unwrap(), *block);
        assert!(rows.is_empty());
        let [gap] = gaps.as_slice() else {
            panic!("{gaps:?}")
        };
        assert_eq!(gap.producer, FindNear::NAME);
        assert_eq!(gap.refusal::<FindNear>().unwrap(), Some(Unloaded::NoLoad));
    }
    edit(
        &shop.author,
        vec![FloorOp::SetLoad {
            block: ids[0],
            load: 4,
        }],
    );
    let (rows, gaps) = near(&reader.pin().unwrap(), ids[1]);
    assert_eq!((rows.len(), gaps), (1, vec![]));
}

/// Replays the Lean vector: which partitions the reader holds, whether it
/// reads prices, and whether the first block lacks a load or a price.
#[test]
fn every_reader_is_told_exactly_what_lean_tells_it() {
    use crate::suite::lean_vectors::{definition, numbers};
    let lean = include_str!(
        "../../../../../../proofs/lean/composition/witnessed_settlement/SettledPairs.lean"
    );
    let worlds = numbers(definition(lean, "worldVector"));
    let told = numbers(definition(lean, "pairVector"));
    assert_eq!(worlds.len() / 4, told.len() / 3);
    for (world, told) in worlds.chunks(4).zip(told.chunks(3)) {
        let (shop, ids, _) = priced(if world[3] == 1 { -1 } else { 2 });
        if world[2] == 1 {
            edit(
                &shop.author,
                vec![FloorOp::SetLoad {
                    block: ids[0],
                    load: -1,
                }],
            );
        }
        let scopes = (0..2).filter(|at| world[0] & (1 << at) != 0);
        let scopes: Vec<_> = scopes.map(|at| OWNERS[at]).collect();
        let rights = match world[1] {
            1 => &[Ability::Read, Ability::ReadSensitive][..],
            _ => &[Ability::Read],
        };
        let reader = shop.reader("asked", rights, &scopes);
        let page = reader
            .pin()
            .unwrap()
            .pairs::<FindNear>(worth_query_ops::PairQuery::Left(ids[0]))
            .unwrap();
        let (rows, gaps) = page.into_parts();
        let payload = rows
            .first()
            .map_or(0, |row| match row.1.value(Near::PRICE).unwrap() {
                Disclosed::Withheld => 1,
                Disclosed::Present(Detailed::Failed(_)) => 2,
                Disclosed::Present(Detailed::Computed(_)) => 3,
                Disclosed::Absent => panic!("a decided pair has a price"),
            });
        assert_eq!(
            [rows.len() as u64, gaps.len() as u64, payload],
            told,
            "{world:?}"
        );
    }
}

/// What a reader without the right is told while the price of its one pair
/// goes through `costs`: every page and frame, each wake, and the work its
/// own reads are charged.
fn told_through(costs: [i64; 3]) -> (Vec<String>, usize) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use worth_query_ops::CancellationSource;
    let (shop, ids, [reader, buyer]) = priced(costs[0]);
    let mut changes = reader.changes().unwrap();
    let wakes = Arc::new(AtomicUsize::new(0));
    let woken = wakes.clone();
    changes
        .on_dirty(move || {
            woken.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
    let job = reader
        .pin()
        .unwrap()
        .compute_job(
            crate::suite::fixture::budget(1 << 20, 1 << 20),
            CancellationSource::new().token(),
        )
        .unwrap();
    let mut told = Vec::new();
    for cost in costs {
        edit(
            &shop.author,
            vec![FloorOp::SetCost {
                block: ids[0],
                cost,
            }],
        );
        let expected = match cost {
            cost if cost < 0 => Detailed::Failed(Unpriced::NoPrice),
            cost => Detailed::Computed((cost + 2) * 2),
        };
        assert_eq!(price(&buyer, ids[0]), Disclosed::Present(expected));
        let page = near(&reader.pin().unwrap(), ids[0]);
        assert_eq!((page.0.len(), page.1.len()), (1, 0));
        let (read, work) = job
            .run(|ctx| Ok(near(ctx.snapshot(), ids[0]).0.len()))
            .unwrap();
        told.push(format!(
            "{page:?} {:?} {read} {work:?}",
            changes.poll().unwrap()
        ));
    }
    (told, wakes.load(Ordering::Relaxed))
}

#[test]
fn a_hidden_refusal_says_nothing_beside_the_open_row_it_details() {
    let computed = told_through([5, 6, 7]);
    assert_eq!(told_through([-1, -2, -3]), computed);
    assert_eq!(told_through([5, -1, 7]), computed);
}
