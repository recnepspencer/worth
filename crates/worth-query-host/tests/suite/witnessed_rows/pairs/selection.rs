use super::*;
use crate::suite::one_job::DemandOnce;
use worth_query_host::{IndexProbe, Reading};

#[test]
fn spatial_self_join_discloses_each_pair_once_with_fewer_projections() {
    let shop = Shop::new();
    let reader = shop.reader("reader", &[Ability::Read], &OWNERS);
    let here = cube([0.; 3], 1.);
    let mut blocks = vec![(OWNERS[0], here); 12];
    blocks.push((DENIED, here));
    let ids = shop.insert(&blocks);
    let probe = IndexProbe::overlapping(here).unwrap();
    for (session, expected) in [(&shop.author, 78), (&reader, 66)] {
        let pin = session.pin().unwrap();
        let mut oracle = BTreeMap::new();
        for &id in &ids {
            let (pairs, gaps) = shown(pin.pairs_of_within::<FindNear>(id, 0.).unwrap());
            assert!(gaps.is_empty());
            oracle.extend(pairs);
        }
        assert_eq!(oracle.len(), expected);
        let baseline = pin.rows_projected();
        let selected = || pin.settled_pairs_in::<FindNear>(&probe, 0.).unwrap();
        let page = selected();
        let projected = pin.rows_projected() - baseline;
        assert!(
            projected * 2 < baseline,
            "{expected} pairs: individual={baseline} joined={projected}"
        );
        assert_eq!(shown(page), (oracle, vec![]));
        assert_eq!(selected().into_parts().0.len(), expected);
        assert!(pin.settled_pairs_in::<FindNear>(&probe, PAD + 0.1).is_err());
    }
}

#[test]
fn tracked_selection_follows_membership_clearance_and_gaps() {
    let shop = Shop::new();
    let at = |x| cube([x, 0., 0.], 1.);
    let ids = shop.insert(&[at(0.), at(6.), at(20.)].map(|area| (OWNERS[0], area)));
    let probe = IndexProbe::overlapping(cube([0.; 3], 2.)).unwrap();
    let calls = std::cell::Cell::new(0);
    let read = || {
        let pin = shop.author.pin().unwrap();
        let value = pin
            .ask_once::<Found>(
                Reading::for_rows(b"selected", &[]).with_queries(),
                |c, _| {
                    calls.set(calls.get() + 1);
                    let (pairs, gaps) = c.settled_pairs_in::<FindNear>(&probe, 0.25)?.into_parts();
                    Ok(10 * pairs.len() as u64 + gaps.len() as u64)
                },
            )
            .unwrap();
        (value, calls.get())
    };
    assert_eq!(read(), (0, 1));
    edit(&shop.author, |d| d.set(ids[0], Block::COST, 9));
    assert_eq!(read(), (0, 1));
    shop.place(ids[2], at(21.));
    assert_eq!(read(), (0, 1));
    shop.place(ids[1], at(1.25));
    assert_eq!(read(), (10, 2));
    shop.place(ids[1], at(1.4));
    assert_eq!(read(), (0, 3));
    edit(&shop.author, |d| d.set(ids[1], Block::LOAD, -1));
    assert_eq!(read(), (1, 4));
    assert_eq!(read(), (1, 4));
}
