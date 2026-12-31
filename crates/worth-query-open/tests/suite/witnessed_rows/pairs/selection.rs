use super::*;
use crate::suite::one_job::{runs, AskOnce};
use worth_query_ops::PinnedSnapshotOpsExt;

#[test]
fn spatial_self_join_discloses_each_pair_once_with_fewer_projections() {
    let shop = Shop::new();
    let reader = shop.reader("reader", &[Ability::Read], &OWNERS);
    let here = cube([0.; 3], 1.);
    let mut blocks = vec![(OWNERS[0], here); 12];
    blocks.push((DENIED, here));
    let ids = shop.insert(&blocks);
    let probe = here;
    for (session, expected) in [(&shop.author, 78), (&reader, 66)] {
        let pin = session.pin().unwrap();
        let mut oracle = BTreeMap::new();
        for &id in &ids {
            let (pairs, gaps) = shown(
                pin.pairs::<FindNear>(worth_query_ops::PairQuery::Within {
                    end: id,
                    clearance: 0.,
                })
                .unwrap(),
            );
            assert!(gaps.is_empty());
            oracle.extend(pairs);
        }
        assert_eq!(oracle.len(), expected);
        let baseline = pin.rows_projected();
        let selected = || {
            pin.pairs::<FindNear>(worth_query_ops::PairQuery::Window {
                probe,
                clearance: 0.,
            })
            .unwrap()
        };
        let page = selected();
        let projected = pin.rows_projected() - baseline;
        assert!(
            projected * 2 < baseline,
            "{expected} pairs: individual={baseline} joined={projected}"
        );
        assert_eq!(shown(page), (oracle, vec![]));
        assert_eq!(selected().into_parts().0.len(), expected);
        assert!(pin
            .pairs::<FindNear>(worth_query_ops::PairQuery::Window {
                probe,
                clearance: PAD + 0.1
            })
            .is_err());
    }
}

#[test]
fn tracked_selection_follows_membership_clearance_and_gaps() {
    let shop = Shop::new();
    let at = |x| cube([x, 0., 0.], 1.);
    let ids = shop.insert(&[at(0.), at(6.), at(20.)].map(|area| (OWNERS[0], area)));
    let asked = Finding::within(cube([0.; 3], 2.), 0.25);
    let read = || {
        let pin = shop.author.pin().unwrap();
        runs::<_, Found, _>(&shop.home, &pin, || {
            pin.once::<Found>(asked.clone()).unwrap()
        })
    };
    assert_eq!(read(), (0, 1));
    edit(
        &shop.author,
        vec![FloorOp::SetCost {
            block: ids[0],
            cost: 9,
        }],
    );
    assert_eq!(read(), (0, 0));
    shop.place(ids[2], at(21.));
    assert_eq!(read(), (0, 0));
    shop.place(ids[1], at(1.25));
    assert_eq!(read(), (10, 1));
    shop.place(ids[1], at(1.4));
    assert_eq!(read(), (0, 1));
    edit(
        &shop.author,
        vec![FloorOp::SetLoad {
            block: ids[1],
            load: -1,
        }],
    );
    assert_eq!(read(), (1, 1));
    assert_eq!(read(), (1, 0));
}
