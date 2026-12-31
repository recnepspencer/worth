use super::*;
use worth_query_ops::OpsDraftAdvancedExt;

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
            .act(Run::fresh(actor.principal(), Post {}), |draft, _| {
                let at = worth_query_decl::lowering::GroupRef::<ByBin>::new(warehouse, (7,));
                if adjustment {
                    draft.staged_total::<Adjustments>(&at)
                } else {
                    draft.staged_total::<StockValue>(&at)
                }
            })?
            .executed()
            .map(|(total, _)| (total.count(), total.sum()))
    };
    let check = |count, cost, adjustment| -> Result<(), Error> {
        for observed in [
            read(&clerk, false),
            read(&clerk, true),
            read(&owner, true),
            read(&auditor, false),
        ] {
            assert!(
                matches!(observed, Err(ref e) if e.code() == "HOST_WITHHELD"),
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
        .act(Run::fresh(owner.principal(), Post {}), |draft, _| {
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
    let mut question = DisplayQuestion::<Inventory, ReorderBadge>::new();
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
    s.act(Run::fresh(s.principal(), Post {}), |d, _| {
        d.set(
            earlier,
            Movement::UNTIL,
            Some(Timestamp::from_unix_micros(1_000_002)),
        )
    })?
    .executed()?;
    show(1_000_002)?;
    s.act(Run::fresh(s.principal(), Post {}), |d, _| {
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
    s.act(Run::fresh(s.principal(), Post {}), |d, _| {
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
    let mut question = DisplayQuestion::<Inventory, ReorderBadge>::new();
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
    s.act(Run::fresh(warehouse, Post {}), |d, _| {
        d.request_answer::<Decision>(warehouse).map(drop)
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
            .act(Run::fresh(owner.principal(), Post {}), |d, _| {
                d.insert(Reservation {
                    warehouse,
                    bin: 7,
                    quantity: 3,
                    until,
                })
            })?
            .executed()?;
        let at = worth_query_decl::lowering::GroupRef::<Reservations>::new(warehouse, (7,));
        let observe = |viewer: &Session<Inventory>, wake| -> Result<Vec<u8>, Error> {
            let mut display = viewer.live_display()?;
            let offer = offered(&mut display);
            let total = offer.shown().pin().reduction::<Reserved>(&at)?;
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
    s.act(Run::fresh(who, Post {}), |d, _| {
        d.set(
            early,
            Movement::UNTIL,
            Some(Timestamp::from_unix_micros(1_000_004)),
        )
    })?
    .executed()?;
    worth_query_ops::OpsHome::new(&home).checkpoint()?;
    drop(s);
    drop(home);
    let home = open(&disk, 1)?;
    let s = home.session(who)?;
    let mut display = s.live_display()?;
    for end in [1_000_004, 1_000_009] {
        if end == 1_000_009 {
            s.act(Run::fresh(who, Post {}), |d, _| {
                d.set(early, Movement::BIN, 9)
            })?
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
    let from = worth_query_decl::lowering::GroupRef::<Receipts>::new(owner, (7, 9));
    let to = worth_query_decl::lowering::GroupRef::<Receipts>::new(owner, (7, 10));
    s.act(Run::fresh(s.principal(), Post {}), |d, _| {
        let total = d.staged_total::<ByReceipt>(&from)?;
        assert_eq!((total.count(), total.sum()), (1, 5));
        d.set(row, Movement::POSTED, 10)?;
        let total = d.staged_total::<ByReceipt>(&from)?;
        assert_eq!((total.count(), total.sum()), (0, 0));
        let total = d.staged_total::<ByReceipt>(&to)?;
        assert_eq!((total.count(), total.sum()), (2, 16));
        Ok(())
    })?
    .executed()?;
    let Reduced::Complete(summary) = s.pin()?.reduction::<ByReceipt>(&to)? else {
        panic!("owner lost the group")
    };
    assert_eq!(summary.total(), Some((2, 16)));
    Ok(())
}
