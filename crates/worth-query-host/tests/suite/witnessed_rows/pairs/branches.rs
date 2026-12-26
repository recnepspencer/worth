//! A merge settles the pairs of the merged blocks, not the merged pairs.
use super::*;

/// Pairs by the order their blocks were inserted in.
fn by_place(shop: &Shop, ids: &[EntityRef<Block>]) -> BTreeSet<(usize, usize, i64)> {
    let pin = shop.author.pin().unwrap();
    let place = |id| ids.iter().position(|block| block.id() == id).unwrap();
    let mut pairs = BTreeSet::new();
    for &block in ids {
        let (rows, gaps) = near(&pin, block);
        assert_eq!(gaps, []);
        for ((left, right), (_, load, _)) in rows {
            let (left, right) = (place(left), place(right));
            pairs.insert((left.min(right), left.max(right), load));
        }
    }
    pairs
}

#[test]
fn a_merge_of_two_moves_settles_what_a_fresh_home_settles() {
    let shop = Shop::new();
    let mut scatter = Scatter(9);
    let mut blocks: Vec<_> = (0..40).map(|at| (OWNERS[at % 3], scatter.cube())).collect();
    let ids = shop.insert(&blocks);
    let fork = shop.author.branches().create("fork").unwrap();
    let owner = ("on fork", shop.author.principal());
    grant(&shop.home, owner, OWNER, GrantTarget::Branch(fork));
    // The two moves meet only once both are on one branch.
    let apart = [cube([40.0; 3], 1.0), cube([41.0; 3], 1.0)];
    let main = by_place(&shop, &ids);
    shop.author.branches().switch(fork).unwrap();
    shop.place(ids[3], apart[0]);
    let forked = by_place(&shop, &ids);
    shop.author.branches().switch(MAIN).unwrap();
    assert_eq!(by_place(&shop, &ids), main, "a fork settles apart");
    shop.place(ids[17], apart[1]);
    let merged = shop.author.branches().merge_branch(fork, None, None, None);
    merged.unwrap();
    (blocks[3].1, blocks[17].1) = (apart[0], apart[1]);
    let fresh = Shop::new();
    let rebuilt = fresh.insert(&blocks);
    let pairs = by_place(&shop, &ids);
    assert_eq!(pairs, by_place(&fresh, &rebuilt));
    let joint = |pairs: &BTreeSet<_>| pairs.contains(&(3, 17, 2));
    assert!(joint(&pairs) && !joint(&main) && !joint(&forked));
}
