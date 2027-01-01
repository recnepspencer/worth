//! The clearance is met at exactly the pad and never beyond it, whichever
//! block grows.
use super::*;

/// The gap left between two unit blocks along the first axis, with the other
/// block above or below the first inserted one.
fn meets(at: f64, above: bool) -> bool {
    let shop = Shop::new();
    let far = match above {
        true => SpatialBox::new([at, 0.0, 0.0], [at + 1.0, 1.0, 1.0]),
        false => SpatialBox::new([-at - 1.0, 0.0, 0.0], [-at, 1.0, 1.0]),
    };
    let near = cube([0.0; 3], 1.0);
    let ids = shop.insert(&[(OWNERS[0], near), (OWNERS[1], far.unwrap())]);
    !all_near(&shop.author, &ids).is_empty()
}

#[test]
fn a_gap_of_exactly_the_pad_meets_and_one_float_step_more_does_not() {
    let above = 1.0 + PAD;
    assert!(meets(above.next_down(), true) && meets(above, true));
    assert!(!meets(above.next_up(), true));
    assert!(meets(PAD.next_down(), false) && meets(PAD, false));
    assert!(!meets(PAD.next_up(), false));
}

#[test]
fn a_sum_no_float_holds_never_loses_a_pair_within_the_pad() {
    // A tenth and a half sum to just above the float they round to, so blocks
    // this far apart are within the pad. Which one grows follows identities,
    // so there are enough of them for either to.
    let (side, reach) = (0.1, 0.1 + PAD);
    for sign in [1.0, -1.0] {
        let blocks = (0..32_u8).flat_map(|at| {
            let row = f64::from(at) * 10.0;
            let block = |from: f64, to: f64| {
                let (from, to) = (from * sign, to * sign);
                let (min, max) = (from.min(to), from.max(to));
                SpatialBox::new([min, row, 0.0], [max, row + 1.0, 1.0]).unwrap()
            };
            [block(-1.0, side), block(reach, 2.0)]
        });
        let blocks: Vec<_> = blocks.map(|area| (OWNERS[0], area)).collect();
        let shop = Shop::new();
        let ids = shop.insert(&blocks);
        assert_eq!(all_near(&shop.author, &ids).len(), 32, "towards {sign}");
    }
}

#[test]
fn a_smaller_clearance_filters_and_a_larger_one_is_refused() {
    let shop = Shop::new();
    let gap = |gap: f64| cube([1.0 + gap, 0.0, 0.0], 1.0);
    let blocks = [cube([0.0; 3], 1.0), gap(0.25), cube([-1.5, 0.0, 0.0], 1.0)];
    let ids = shop.insert(&blocks.map(|area| (OWNERS[0], area)));
    let pin = shop.author.pin().unwrap();
    let within = |clearance| {
        pin.pairs::<FindNear>(worth_query_host::PairQuery::Within {
            end: ids[0],
            clearance,
        })
    };
    let found = |clearance| shown(within(clearance).unwrap()).0.len();
    assert_eq!([found(0.0), found(1.25_f64.next_down() - 1.0)], [0, 0]);
    assert_eq!([found(0.25), found(PAD.next_down()), found(PAD)], [1, 1, 2]);
    assert_eq!(shown(within(PAD).unwrap()), near(&pin, ids[0]));
    for refused in [PAD.next_up(), f64::INFINITY, f64::NAN, -0.25] {
        assert!(matches!(within(refused), Err(ref e) if e.code() == "HOST_DECLARATION"));
    }
}
