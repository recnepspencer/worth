//! A price that cannot be computed, and the price itself, are told only to
//! who may read prices.
use super::*;
use worth_query_host::{Disclosed, UndecidedReason};

/// A shop with one pair, and readers of its owners with and without the
/// right to sensitive fields.
fn priced(cost: i64) -> (Shop, Vec<EntityRef<Block>>, [Session<Floor>; 2]) {
    let shop = Shop::new();
    let ids = shop.insert(&[OWNERS[0], OWNERS[1]].map(|owner| (owner, cube([0.0; 3], 1.0))));
    edit(&shop.author, |d| d.set(ids[0], Block::COST, cost));
    let buyer = [Ability::Read, Ability::ReadSensitive];
    let readers = [
        shop.reader("reader", &buyer[..1], &OWNERS),
        shop.reader("buyer", &buyer, &OWNERS),
    ];
    (shop, ids, readers)
}

fn price(session: &Session<Floor>, block: EntityRef<Block>) -> Disclosed<Detailed<i64>> {
    let page = session.pin().unwrap().pairs_of::<FindNear>(block).unwrap();
    let rows = page.complete().unwrap();
    rows[0].value(Near::PRICE).unwrap()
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
    let failed = Detailed::Failed("no price".into());
    assert_eq!(of(&unpaid), Disclosed::Present(failed));
}

#[test]
fn a_new_cost_prices_the_pair_again_without_deciding_it_again() {
    let (shop, ids, [_, buyer]) = priced(5);
    shop.runs.take();
    edit(&shop.author, |d| d.set(ids[1], Block::COST, 3));
    let (decided, priced) = shop.runs.take();
    assert_eq!((decided.len(), priced.len()), (0, 1));
    let new = Disclosed::Present(Detailed::Computed(16));
    assert_eq!(price(&buyer, ids[0]), new);
}

#[test]
fn a_pair_that_cannot_be_decided_is_a_gap_and_its_commit_lands() {
    let (shop, ids, [reader, _]) = priced(5);
    edit(&shop.author, |d| d.set(ids[0], Block::LOAD, -1));
    for block in &ids {
        let (rows, gaps) = near(&reader.pin().unwrap(), *block);
        assert!(rows.is_empty());
        let [gap] = gaps.as_slice() else {
            panic!("{gaps:?}")
        };
        assert_eq!(gap.producer, FindNear::NAME);
        assert_eq!(gap.reason, UndecidedReason::Refused("no load".into()));
    }
    edit(&shop.author, |d| d.set(ids[0], Block::LOAD, 4));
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
            edit(&shop.author, |d| d.set(ids[0], Block::LOAD, -1));
        }
        let scopes = (0..2).filter(|at| world[0] & (1 << at) != 0);
        let scopes: Vec<_> = scopes.map(|at| OWNERS[at]).collect();
        let rights = match world[1] {
            1 => &[Ability::Read, Ability::ReadSensitive][..],
            _ => &[Ability::Read],
        };
        let reader = shop.reader("asked", rights, &scopes);
        let page = reader.pin().unwrap().pairs_of::<FindNear>(ids[0]).unwrap();
        let (rows, gaps) = page.into_parts();
        let payload = rows
            .first()
            .map_or(0, |row| match row.value(Near::PRICE).unwrap() {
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
