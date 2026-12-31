use super::*;

#[test]
fn open_refuses_an_unlawful_summary() {
    assert!(matches!(
        worth_query_open::HomeBuilder::<Invalid>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .map_err(worth_query_runtime::error_into_inner),
        Err(worth_query_runtime::ErrorInner::UnlawfulSummary {
            reduction: "stock.unlawful",
            ..
        })
    ));
}

#[test]
fn exact_endpoints_reach_the_count_cap_then_overflow() {
    for delta in [i64::MIN, i64::MAX] {
        let leaf = ExactSum::<Units>::of(delta);
        let full = (0..64).fold(ExactSum::empty(), |n, _| n.combine(&n).combine(&leaf));
        assert_eq!(
            full.total(),
            Some((u64::MAX, i128::from(u64::MAX) * i128::from(delta)))
        );
        assert_eq!(full.combine(&leaf).total(), None);
    }
}

#[test]
fn equal_cost_replays_the_current_member_deadline_on_a_memo_hit() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::Accepted;
    let home = open(&RamDisk::new(), 1)?;
    let (s, owner) = setup(&home)?;
    let entry = insert(&s, owner, 1, 5)?;
    let mut display = s.live_display()?;
    let mut calls = 0;
    for end in [None, Some(1_000_004), Some(1_000_002)] {
        let until = end.map(Timestamp::from_unix_micros);
        if until.is_some() {
            s.act(Run::fresh(Post {
                ops: worth_query_decl::BoundedVec::new(vec![PostOp::SetMovementUntil {
                    movement: entry,
                    until,
                }])
                .unwrap(),
            }))?
            .executed()?;
        }
        let offer = offered(&mut display);
        let pin = offer.shown().pin();
        let ask = || pin.once::<CostReading>(owner);
        let (cost, ran) = runs::<_, CostReading, _>(&home, pin, ask);
        calls += ran;
        assert_eq!(cost?, Reduced::Complete(ExactSum::of(50)));
        assert_eq!(display.accept(offer)?, Accepted::Shown);
        assert_eq!(display.next_wake()?, until);
    }
    assert_eq!(calls, 1);
    Ok(())
}

#[test]
fn equal_required_output_inherits_the_current_reduction_deadline() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::Accepted;
    let home = open(&RamDisk::new(), 2)?;
    let (s, owner) = setup(&home)?;
    let entry = insert(&s, owner, 1, 5)?;
    let mut display = s.live_display()?;
    for end in [1_000_004, 1_000_002] {
        let until = Some(Timestamp::from_unix_micros(end));
        s.act(Run::fresh(Post {
            ops: worth_query_decl::BoundedVec::new(vec![PostOp::SetMovementUntil {
                movement: entry,
                until,
            }])
            .unwrap(),
        }))?
        .executed()?;
        let offer = offered(&mut display);
        assert_eq!(
            offer.shown().pin().output::<BelowReorder>(owner)?,
            Some(false)
        );
        assert_eq!(display.accept(offer)?, Accepted::Shown);
        assert_eq!(display.next_wake()?, until);
    }
    Ok(())
}

#[test]
fn memo_hit_resolves_new_members_of_an_equal_output() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::Accepted;
    let home = open(&RamDisk::new(), 1)?;
    let (s, owner) = setup(&home)?;
    let mut display = s.live_display()?;
    let mut calls = 0;
    for end in [1_000_004, 1_000_002] {
        receipt(&s, owner, end)?;
        let offer = offered(&mut display);
        let pin = offer.shown().pin();
        let ask = || pin.once::<ReorderBadge>(owner);
        let (below, ran) = runs::<_, ReorderBadge, _>(&home, pin, ask);
        assert!(below?);
        calls += ran;
        assert_eq!(calls, 1);
        assert_eq!(display.accept(offer)?, Accepted::Shown);
        assert_eq!(display.next_wake()?, Some(Timestamp::from_unix_micros(end)));
    }
    Ok(())
}

#[test]
fn chained_output_inherits_member_deadline_without_a_direct_reduction() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::Accepted;
    let home = open(&RamDisk::new(), 1)?;
    let (s, owner) = setup(&home)?;
    receipt(&s, owner, 1_000_002)?;
    let mut display = s.live_display()?;
    let offer = offered(&mut display);
    assert_eq!(
        offer.shown().pin().output::<OrderNeeded>(owner)?,
        Some(true)
    );
    assert_eq!(display.accept(offer)?, Accepted::Shown);
    assert_eq!(
        display.next_wake()?,
        Some(Timestamp::from_unix_micros(1_000_002))
    );
    Ok(())
}
