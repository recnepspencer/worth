//! Which parts an edit refreshes, in which order, and what a refusal leaves.
use worth_query_host::facade::workspace::WorthQueryFeatureRefreshDenial as Denial;

use super::family::{PartShape, Parts};
use super::invariant::{LARGEST, TOO_LARGE};
use super::schema::Verb;
use super::{edit, Shop};

/// `1 <- 2 <- 3`.
const CHAIN: [(u64, u64); 2] = [(2, 1), (3, 2)];
/// `1 <- 2`, `1 <- 3`, and 4 built from both.
const DIAMOND: [(u64, u64); 4] = [(2, 1), (3, 1), (4, 2), (4, 3)];

impl Shop {
    /// Runs one edit of `edited` and adopts it with its refresh. Answers the
    /// parts the refresh reports.
    fn refresh(&self, edited: &[u64], part: u64, verb: Verb) -> Vec<u64> {
        let session = self.session();
        let gesture = session.workspace().begin_gesture("edit").unwrap();
        let refreshed = gesture
            .run_refreshing::<Parts, _>(edited, edit(part, verb))
            .expect("the edit and its refresh are admitted");
        let order = refreshed.refreshed().to_vec();
        let preview = refreshed.into_permit().complete();
        self.home.branches().adopt_preview(preview).unwrap();
        order
    }
}

#[test]
fn a_chain_refreshes_in_order_and_an_unrelated_part_is_not_rebuilt() {
    let shop = Shop::open(4, &CHAIN, &[]);
    assert_eq!(shop.shapes(4), [1, 2, 3, 1]);

    assert_eq!(shop.refresh(&[1], 1, Verb::SetBase(10)), [2, 3]);
    assert_eq!(shop.rebuilt(), [2, 3]);
    assert_eq!(shop.shapes(4), [10, 11, 12, 1]);
}

#[test]
fn a_diamond_rebuilds_its_last_part_once_after_both_branches() {
    let shop = Shop::open(4, &DIAMOND, &[]);
    assert_eq!(shop.shapes(4), [1, 2, 2, 5]);

    assert_eq!(shop.refresh(&[1], 1, Verb::SetBase(10)), [2, 3, 4]);
    assert_eq!(shop.rebuilt(), [2, 3, 4]);
    // A rebuild of 4 that missed either branch would not reach 23.
    assert_eq!(shop.shapes(4), [10, 11, 11, 23]);
}

#[test]
fn the_order_follows_the_links_and_not_the_keys() {
    // 1 <- 5 <- 2, and 6 built from 1 and 2.
    let shop = Shop::open(6, &[(5, 1), (6, 1)], &[]);
    let session = shop.session();
    for (part, source) in [(2, 5), (6, 2)] {
        session.run(edit(part, Verb::BuildFrom(source))).unwrap();
    }

    assert_eq!(shop.refresh(&[1], 1, Verb::SetBase(10)), [5, 2, 6]);
    assert_eq!(shop.rebuilt(), [5, 2, 6]);
    assert_eq!(shop.shapes(6), [10, 12, 1, 1, 11, 23]);
}

#[test]
fn an_unchanged_output_refreshes_nothing_further_down() {
    // 2 is capped at what it already is, and 3 is built from it alone.
    let shop = Shop::open(4, &[(2, 1), (3, 2), (4, 1)], &[(2, 2)]);

    assert_eq!(shop.refresh(&[1], 1, Verb::SetBase(10)), [2, 4]);
    assert_eq!(shop.rebuilt(), [2, 4]);
    assert_eq!(shop.shapes(4), [10, 2, 3, 11]);

    // An edit leaving its own output as it was refreshes nothing at all.
    assert_eq!(shop.refresh(&[1], 1, Verb::SetBase(10)), [0; 0]);
    assert_eq!(shop.rebuilt(), [0; 0]);
}

#[test]
fn a_part_whose_links_changed_is_rebuilt_whichever_end_the_edit_names() {
    let shop = Shop::open(3, &[(3, 2)], &[]);
    assert_eq!(shop.refresh(&[1], 1, Verb::BuildFrom(3)), [1]);
    assert_eq!(shop.shapes(3), [3, 1, 2]);

    // Naming the source alone still reaches the consumer it lost.
    assert_eq!(shop.refresh(&[2], 3, Verb::StopBuildingFrom(2)), [3, 1]);
    assert_eq!(shop.rebuilt(), [1, 3, 1]);
    assert_eq!(shop.shapes(3), [2, 1, 1]);
}

#[test]
fn retiring_a_part_rebuilds_what_was_built_from_it() {
    let shop = Shop::open(3, &CHAIN, &[]);
    assert_eq!(shop.refresh(&[1], 1, Verb::Retire), [2, 3]);
    let session = shop.session();
    let shape = |part| session.read::<PartShape>(&part, &());
    assert!(shape(1).is_err(), "the part is gone");
    assert_eq!((*shape(2).unwrap(), *shape(3).unwrap()), (1, 2));
}

#[test]
fn edits_of_one_gesture_refresh_one_after_another() {
    let shop = Shop::open(3, &CHAIN, &[]);
    let session = shop.session();
    let gesture = session.workspace().begin_gesture("two edits").unwrap();
    let first = gesture
        .run_refreshing::<Parts, _>(&[1], edit(1, Verb::SetBase(10)))
        .unwrap();
    let second = first
        .into_permit()
        .run_refreshing::<Parts, _>(&[2], edit(2, Verb::SetBase(5)))
        .unwrap();
    assert_eq!(second.refreshed(), [3]);
    assert_eq!(shop.rebuilt(), [2, 3, 3]);

    // Nothing is visible outside the gesture until it is adopted.
    assert_eq!(shop.shapes(3), [1, 2, 3]);
    let preview = second.into_permit().complete();
    shop.home.branches().adopt_preview(preview).unwrap();
    assert_eq!(shop.shapes(3), [10, 15, 16]);
}

#[test]
fn a_link_closing_a_cycle_is_refused_at_its_commit() {
    let shop = Shop::open(3, &CHAIN, &[]);
    let session = shop.session();
    let refused = session.run(edit(1, Verb::BuildFrom(3))).unwrap_err();
    assert!(refused.relation_law().is_some(), "refused otherwise");

    let gesture = session.workspace().begin_gesture("cycle").unwrap();
    let refused = gesture
        .run_refreshing::<Parts, _>(&[1], edit(1, Verb::BuildFrom(3)))
        .err()
        .expect("the cycle is refused");
    let Denial::Edit(cause) = refused.denial() else {
        panic!("the edit itself is refused: {refused:?}");
    };
    assert!(cause.relation_law().is_some(), "refused otherwise");
    assert_eq!(shop.rebuilt(), [0; 0]);
    assert_eq!(shop.shapes(3), [1, 2, 3]);
}

#[test]
fn a_refused_refresh_discards_the_edit_and_every_earlier_refresh() {
    let shop = Shop::open(3, &CHAIN, &[]);
    let session = shop.session();
    let gesture = session.workspace().begin_gesture("too large").unwrap();
    // 2 becomes the largest allowed, so only 3 is refused.
    let refused = gesture
        .run_refreshing::<Parts, _>(&[1], edit(1, Verb::SetBase(LARGEST - 1)))
        .err()
        .expect("the last refresh is refused");
    let (denial, retained) = refused.into_parts();
    let Denial::Refresh { feature, cause } = denial else {
        panic!("a refresh is refused: {denial:?}");
    };
    let rule = cause.domain_refusal().expect("the rule refused");
    assert_eq!((feature, rule.code()), (3, TOO_LARGE));
    assert!(retained.is_none(), "the branch was discarded");
    assert_eq!(shop.shapes(3), [1, 2, 3]);
}

#[test]
fn an_edited_feature_that_never_exists_is_refused_by_name() {
    let shop = Shop::open(1, &[], &[]);
    let session = shop.session();
    let gesture = session.workspace().begin_gesture("unknown").unwrap();
    let refused = gesture
        .run_refreshing::<Parts, _>(&[9], edit(1, Verb::SetBase(2)))
        .err()
        .expect("an unknown feature is refused");
    assert!(matches!(refused.denial(), Denial::UnknownFeature(9)));
    assert_eq!(shop.shapes(1), [1]);
}

#[test]
fn a_touch_outside_the_supplied_cone_discards_the_gesture() {
    let shop = Shop::open(3, &[(2, 1)], &[]);
    let session = shop.session();
    let gesture = session.workspace().begin_gesture("omitted-change").unwrap();
    let refused = gesture
        .run_refreshing::<Parts, _>(&[3], edit(1, Verb::SetBase(2)))
        .err()
        .expect("the edit touched a part outside the supplied cone");
    assert!(matches!(refused.denial(), Denial::IncompleteTouchCoverage));
    assert_eq!(shop.shapes(3), [1, 2, 1]);
}
