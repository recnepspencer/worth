//! Two branches can come to one input on their own, at different times. The
//! merge stamps it again just as the target holds it. The target's last
//! answer rests on the rows that commit found, not on those it left, so it
//! is no answer now.
use super::*;
use worth_query_ops::OpsConflictReviewExt;

/// The price of the shipment standing, and `Pack`'s answer: the price of the
/// one it replaced.
fn prices(
    w: &World,
    v: &impl worth_query_host::ReadSource<Shipping>,
) -> Result<(u64, Option<u64>), Error> {
    let standing = v.as_view().query(Packages)?.rows()[0].id().unwrap();
    Ok((
        v.as_view().row(standing)?.price,
        v.as_view().output::<Pack>(w.order)?,
    ))
}

#[test]
fn a_merge_answers_a_restamped_input_from_the_rows_the_target_holds() {
    let w = start_with(terminal(&RamDisk::new()), 1);
    w.price(1);
    let source = w.fork();
    // Two edits, so the source's equal price stands at a later clock.
    w.price(3);
    w.price(7);
    w.s.branches().switch(MAIN).unwrap();
    w.price(7);
    assert_eq!(prices(&w, &w.s.pin().unwrap()).unwrap(), (7, Some(1)));

    let b = w.s.branches();
    let review = b
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    assert!(!review.fast_forward());
    let shown = review.with_candidate(|v| prices(&w, v)).unwrap();
    b.ref_transaction().unwrap().land(review, None).unwrap();
    let landed = prices(&w, &w.s.pin().unwrap()).unwrap();
    assert_eq!((shown, landed), ((7, Some(7)), (7, Some(7))));
}
