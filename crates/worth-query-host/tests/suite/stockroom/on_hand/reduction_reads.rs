use super::*;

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
            s.act::<Post, _>(Run::Fresh, s.principal(), None, |d| {
                d.set(entry, Movement::UNTIL, until)
            })?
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
        s.act::<Post, _>(Run::Fresh, s.principal(), None, |d| {
            d.set(entry, Movement::UNTIL, until)
        })?
        .executed()?;
        let offer = offered(&mut display);
        assert_eq!(
            offer.shown().pin().produced::<BelowReorder>(owner)?,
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
        offer.shown().pin().produced::<OrderNeeded>(owner)?,
        Some(true)
    );
    assert_eq!(display.accept(offer)?, Accepted::Shown);
    assert_eq!(
        display.next_wake()?,
        Some(Timestamp::from_unix_micros(1_000_002))
    );
    Ok(())
}

#[test]
fn draft_hides_restricted_sums_even_for_an_empty_bucket() -> Result<(), Error> {
    use worth_query_decl::Ability;
    let home = open(&RamDisk::new(), 2)?;
    let (owner, warehouse) = setup(&home)?;
    let clerk = home.session(principal(&home, "clerk", &[Ability::Read, Ability::Commit]))?;
    let auditor = home.session(principal(
        &home,
        "auditor",
        &[Ability::Read, Ability::Commit, StockRights::Audit.ability()],
    ))?;
    let read = |actor: &Session<Inventory>, adjustment: bool| {
        actor
            .act::<Post, _>(Run::Fresh, actor.principal(), None, |draft| {
                let at = worth_query_decl::GroupRef::<ByBin>::new(warehouse, (7,));
                if adjustment {
                    draft.reduced::<Adjustments>(&at)
                } else {
                    draft.reduced::<StockValue>(&at)
                }
            })?
            .executed()
            .map(|(total, _)| total)
    };
    let check = |count, cost, adjustment| -> Result<(), Error> {
        for observed in [
            read(&clerk, false),
            read(&clerk, true),
            read(&owner, true),
            read(&auditor, false),
        ] {
            assert!(
                matches!(observed, Err(Error::Withheld { .. })),
                "{observed:?}"
            );
        }
        assert_eq!(read(&owner, false)?, (count, cost));
        assert_eq!(read(&auditor, true)?, (count, adjustment));
        Ok(())
    };
    check(0, 0, 0)?;
    let entry = insert(&owner, warehouse, 1, 1)?;
    check(1, 50, -3)?;
    // Reverse both signs without changing any field the clerk can see.
    owner
        .act::<Post, _>(Run::Fresh, owner.principal(), None, |draft| {
            draft.set(entry, Movement::UNIT_COST_CENTS, -50)?;
            draft.set(entry, Movement::ADJUSTMENT, 3)
        })?
        .executed()?;
    check(1, -50, 3)
}

#[test]
fn a_carried_badge_tracks_entering_and_departing_deadlines() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::{Accepted, DisplayQuestion};
    let home = open(&RamDisk::new(), 1)?;
    let (s, owner) = setup(&home)?;
    receipt(&s, owner, 1_000_004)?;
    let mut display = s.live_display()?;
    let mut question = DisplayQuestion::<ReorderBadge>::new();
    let mut starts = 0;
    let mut show = |end| -> Result<(), Error> {
        let offer = offered(&mut display);
        question.want(offer.shown(), owner, |_, value, _| {
            assert!(value);
            starts += 1;
            Ok(())
        })?;
        assert_eq!(display.accept(offer)?, Accepted::Shown);
        assert_eq!(display.next_wake()?, Some(Timestamp::from_unix_micros(end)));
        Ok(())
    };
    show(1_000_004)?;
    let earlier = insert(&s, owner, 2, 0)?;
    s.act::<Post, _>(Run::Fresh, s.principal(), None, |d| {
        d.set(
            earlier,
            Movement::UNTIL,
            Some(Timestamp::from_unix_micros(1_000_002)),
        )
    })?
    .executed()?;
    show(1_000_002)?;
    s.act::<Post, _>(Run::Fresh, s.principal(), None, |d| {
        d.set(earlier, Movement::BIN, 8)
    })?
    .executed()?;
    show(1_000_004)?;
    assert_eq!(starts, 3);
    Ok(())
}

#[test]
fn large_groups_keep_complete_evidence_for_display_memo_and_draft() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::{Accepted, DisplayQuestion};
    let home = open(&RamDisk::new(), 2)?;
    let (s, warehouse) = setup(&home)?;
    let end = Timestamp::from_unix_micros(1_000_009);
    s.act::<Post, _>(Run::Fresh, s.principal(), None, |d| {
        for posted in 0..5000 {
            d.insert(Movement {
                warehouse,
                bin: 7,
                posted,
                delta: 1,
                until: Some(end),
                unit_cost_cents: 10,
                adjustment: -3,
            })?;
        }
        Ok(())
    })?
    .executed()?;
    let mut display = s.live_display()?;
    let mut question = DisplayQuestion::<ReorderBadge>::new();
    let offer = offered(&mut display);
    question.want(offer.shown(), warehouse, |_, below, _| {
        assert!(!below);
        Ok(())
    })?;
    assert_eq!(display.accept(offer)?, Accepted::Shown);
    assert_eq!(display.next_wake()?, Some(end));
    let pin = s.pin()?;
    let (answer, ran) =
        runs::<_, ReorderBadge, _>(&home, &pin, || pin.once::<ReorderBadge>(warehouse));
    assert_eq!((answer?, ran), (false, 0));
    s.act::<Post, _>(Run::Fresh, warehouse.id(), None, |d| {
        d.ask::<Decision>(warehouse).map(drop)
    })?
    .executed()?;
    Ok(())
}

#[test]
fn undisclosed_cost_members_cannot_change_a_clerks_wake() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::Accepted;
    let home = open(&RamDisk::new(), 1)?;
    let (s, owner) = setup(&home)?;
    let clerk = home.session(principal(&home, "clerk", VIEWER))?;
    for end in [1_000_008, 1_000_002] {
        receipt(&s, owner, end)?;
        for (viewer, visible) in [(&clerk, false), (&s, true)] {
            let mut display = viewer.live_display()?;
            let offer = offered(&mut display);
            let value = offer.shown().pin().once::<CostReading>(owner)?;
            assert_eq!(matches!(value, Reduced::Complete(_)), visible);
            assert_eq!(display.accept(offer)?, Accepted::Shown);
            assert_eq!(
                display.next_wake()?,
                visible.then_some(Timestamp::from_unix_micros(end))
            );
        }
    }
    Ok(())
}

#[test]
fn a_public_reduction_keeps_sensitive_member_deadlines_private() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::Accepted;

    let twin = |micros| -> Result<Vec<u8>, Error> {
        let home = open(&RamDisk::new(), 1)?;
        let (owner, warehouse) = setup(&home)?;
        let clerk = home.session(principal(&home, "clerk", VIEWER))?;
        let until = Timestamp::from_unix_micros(micros);
        owner
            .act::<Post, _>(Run::Fresh, owner.principal(), None, |d| {
                d.insert(Reservation {
                    warehouse,
                    bin: 7,
                    quantity: 3,
                    until,
                })
            })?
            .executed()?;
        let at = worth_query_decl::GroupRef::<Reservations>::new(warehouse, (7,));
        let observe = |viewer: &Session<Inventory>, wake| -> Result<Vec<u8>, Error> {
            let mut display = viewer.live_display()?;
            let offer = offered(&mut display);
            let total = offer.shown().pin().reduced::<Reserved>(&at)?;
            assert_eq!(total, Reduced::Complete(ExactSum::of(3)));
            assert_eq!(display.accept(offer)?, Accepted::Shown);
            let next = display.next_wake()?;
            assert_eq!(next, wake);
            Ok(encode_column(&(total, next))?.into_vec())
        };
        observe(&owner, Some(until))?;
        observe(&clerk, None)
    };
    assert_eq!(twin(1_000_002)?, twin(1_000_008)?);
    Ok(())
}

#[test]
fn a_cold_group_skips_expired_deadlines_and_drops_departed_members() -> Result<(), Error> {
    use crate::suite::live_frames::offered;
    use worth_query_decl::Timestamp;
    use worth_query_host::Accepted;
    let disk = RamDisk::new();
    let home = open(&disk, 1)?;
    let (s, owner) = setup(&home)?;
    let who = s.principal();
    receipt(&s, owner, 1_000_000)?;
    receipt(&s, owner, 1_000_009)?;
    let early = insert(&s, owner, 2, 0)?;
    s.act::<Post, _>(Run::Fresh, who, None, |d| {
        d.set(
            early,
            Movement::UNTIL,
            Some(Timestamp::from_unix_micros(1_000_004)),
        )
    })?
    .executed()?;
    home.checkpoint()?;
    drop(s);
    drop(home);
    let home = open(&disk, 1)?;
    let s = home.session(who)?;
    let mut display = s.live_display()?;
    for end in [1_000_004, 1_000_009] {
        if end == 1_000_009 {
            s.act::<Post, _>(Run::Fresh, who, None, |d| d.set(early, Movement::BIN, 9))?
                .executed()?;
        }
        let offer = offered(&mut display);
        assert!(offer.shown().pin().once::<ReorderBadge>(owner)?);
        assert_eq!(display.accept(offer)?, Accepted::Shown);
        assert_eq!(display.next_wake()?, Some(Timestamp::from_unix_micros(end)));
    }
    Ok(())
}

#[test]
fn a_draft_reads_the_entire_tuple_before_and_after_a_move() -> Result<(), Error> {
    let home = open(&RamDisk::new(), 1)?;
    let (s, owner) = setup(&home)?;
    let row = insert(&s, owner, 9, 5)?;
    insert(&s, owner, 10, 11)?;
    let from = worth_query_decl::GroupRef::<Receipts>::new(owner, (7, 9));
    let to = worth_query_decl::GroupRef::<Receipts>::new(owner, (7, 10));
    s.act::<Post, _>(Run::Fresh, s.principal(), None, |d| {
        assert_eq!(d.reduced::<ByReceipt>(&from)?, (1, 5));
        d.set(row, Movement::POSTED, 10)?;
        assert_eq!(d.reduced::<ByReceipt>(&from)?, (0, 0));
        assert_eq!(d.reduced::<ByReceipt>(&to)?, (2, 16));
        Ok(())
    })?
    .executed()?;
    let Reduced::Complete(summary) = s.pin()?.reduced::<ByReceipt>(&to)? else {
        panic!("owner lost the group")
    };
    assert_eq!(summary.total(), Some((2, 16)));
    Ok(())
}
