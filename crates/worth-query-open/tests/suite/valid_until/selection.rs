use super::*;

#[test]
fn selection_ignores_losing_quotes_and_replaces_an_expired_alternative() {
    let (time, _home, s) = world();
    let older = quote(&s, 10, Some(at(1)));
    let newer = quote(&s, 9, Some(at(3)));
    let mut display = s.live_display().unwrap();
    let select = |shown: &worth_query_host::Shown<Orders>| {
        shown
            .select(|pin, sample| {
                assert_eq!(sample, shown.as_of());
                let mut best = None;
                for id in [older, newer] {
                    let row = pin.row(id)?;
                    if row.until.is_none_or(|end| sample < end)
                        && best.is_none_or(|(p, _)| row.price < p)
                    {
                        best = Some((row.price, id));
                    }
                }
                Ok(best.map(|(_, id)| id))
            })
            .unwrap()
    };
    let first = offered(&mut display);
    assert_eq!(select(first.shown()), Some(newer));
    assert_eq!(display.accept(first).unwrap(), Accepted::Shown);
    assert_eq!(display.next_wake().unwrap(), Some(at(3)));
    time.advance(Duration::from_micros(1)).unwrap();
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
    let refused = s
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![OrdersOp::CheckOlderRelyNewerSetOlder {
                older,
                expected_older_until: at(1),
                newer,
                new_price: 8,
            }])
            .unwrap(),
        }))
        .unwrap_err();
    assert_eq!(refused.code(), "REL_LEASE_CHANGED");
    display.renew();
    let equal = offered(&mut display);
    assert_eq!(select(equal.shown()), Some(newer));
    assert_eq!(display.accept(equal).unwrap(), Accepted::Shown);
    assert_eq!(display.next_wake().unwrap(), Some(at(3)));
    time.advance(Duration::from_micros(2)).unwrap();
    let expired = offered(&mut display);
    assert_eq!(select(expired.shown()), None);
    assert_eq!(display.accept(expired).unwrap(), Accepted::Shown);
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
    assert!(matches!(rely(&s, newer), Err(ref e) if e.code() == "REL_LEASE_CHANGED"));
}

#[test]
fn display_selects_one_waiver_but_action_reads_bind_both() {
    let (time, _home, s) = world();
    let insert = |revision, until| {
        s.act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![OrdersOp::InsertWaiver {
                revision,
                until,
            }])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .waivers[0]
    };
    let first = insert(1, at(1));
    let mut display = s.live_display().unwrap();
    let offer = offered(&mut display);
    assert_eq!(offer.shown().pin().row(first).unwrap().revision, 1);
    assert_eq!(display.accept(offer).unwrap(), Accepted::Shown);
    assert_eq!(display.next_wake().unwrap(), Some(at(1)));

    let second = insert(2, at(3));
    let select = |display: &mut worth_query_host::LiveDisplay<Orders>| {
        let offer = offered(display);
        let winner = offer
            .shown()
            .select(|pin, now| {
                let mut latest = None;
                for id in [first, second] {
                    let waiver = pin.row(id)?;
                    if now < waiver.until
                        && latest.is_none_or(|(revision, _)| revision < waiver.revision)
                    {
                        latest = Some((waiver.revision, id));
                    }
                }
                Ok(latest.map(|(_, id)| id))
            })
            .unwrap();
        assert_eq!(winner, Some(second));
        assert_eq!(display.accept(offer).unwrap(), Accepted::Shown);
        assert_eq!(display.next_wake().unwrap(), Some(at(3)));
    };
    select(&mut display);
    time.advance(Duration::from_micros(1)).unwrap();
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
    display.renew();
    select(&mut display);
    let refused = s
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![
                OrdersOp::CheckFirstWaiverRelySecondInsertQuote {
                    first,
                    expected_first_until: at(1),
                    second,
                },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap_err();
    assert_eq!(refused.code(), "REL_LEASE_CHANGED");
}

#[test]
fn equal_memo_output_cannot_hide_a_new_deadline_or_release_a_late_offer() {
    let (time, home, s) = world();
    let row = quote(&s, 8, None);
    let ran = std::cell::Cell::new(0);
    let price = |pin: &worth_query_host::PinnedSnapshot<Orders>| {
        let ask = || pin.once::<Price>(row).unwrap();
        let (price, executions) = runs::<_, Price, _>(&home, pin, ask);
        ran.set(ran.get() + executions);
        price
    };
    assert_eq!(price(&s.pin().unwrap()), 8);
    assert_eq!(ran.take(), 1);
    let hits = worth_query_ops::OpsHome::new(&home)
        .memo_stats()
        .unwrap()
        .hits;
    let mut d = s.live_display().unwrap();
    for end in [0, 4, 2] {
        if end != 0 {
            s.act(Run::fresh(SetQuoteUntil {
                row,
                value: Some(at(end)),
            }))
            .unwrap();
        }
        let offer = offered(&mut d);
        assert_eq!(price(offer.shown().pin()), 8);
        assert_eq!(d.accept(offer).unwrap(), Accepted::Shown);
        assert_eq!(d.next_wake().unwrap(), (end != 0).then(|| at(end)));
    }
    assert_eq!(ran.get(), 0);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .hits,
        hits + 3
    );
    // This display has no prior arm that could mask a missing offer fence.
    let mut d = s.live_display().unwrap();
    let held = offered(&mut d);
    assert_eq!(price(held.shown().pin()), 8);
    time.advance(Duration::from_micros(2)).unwrap();
    assert_eq!(d.accept(held).unwrap(), Accepted::Superseded);
    let refreshed = offered(&mut d);
    assert_eq!(price(refreshed.shown().pin()), 8);
    assert_eq!(d.accept(refreshed).unwrap(), Accepted::Shown);
    assert_eq!(d.next_wake().unwrap(), None);
    assert!(matches!(d.poll().unwrap(), DisplayFrame::Quiet));
    assert_eq!(ran.get(), 0);
}

#[test]
fn cold_display_replays_nested_deadline_rows_and_unrelated_durable_hits() {
    let disk = RamDisk::new();
    let time = clock();
    let open = || open(&disk, time.clone());
    let home = open();
    let who = principal(&home, "owner", OWNER);
    let s = home.session(who).unwrap();
    let early = quote(&s, 8, Some(at(1)));
    let later = quote(&s, 8, Some(at(4)));
    let note = s
        .act(Run::fresh(InsertNote {
            scope: None,
            quantity: 3,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    {
        let mut d = s.live_display().unwrap();
        let offer = offered(&mut d);
        let pin = offer.shown().pin();
        assert_eq!(home.save::<Quantity>(pin, note).unwrap(), 3);
        let total = home.save::<Total>(pin, Totalling::Prices(vec![early, later]));
        assert_eq!(total.unwrap(), 16);
        assert_eq!(d.accept(offer).unwrap(), Accepted::Shown);
        assert_eq!(d.next_wake().unwrap(), Some(at(1)));
    }
    drop(s);
    home.close().unwrap();
    drop(home);
    time.advance(Duration::from_micros(1)).unwrap();
    let home = open();
    let s = home.session(who).unwrap();
    // The answer rests on the price alone. A cold hit must reuse
    // that selection and replay the row's newly disclosed deadline.
    s.act(Run::fresh(SetQuoteUntil {
        row: later,
        value: Some(at(6)),
    }))
    .and_then(Acted::executed)
    .unwrap();
    let mut d = s.live_display().unwrap();
    let offer = offered(&mut d);
    let pin = offer.shown().pin();
    for _ in 0..3 {
        let ask = || home.save::<Quantity>(pin, note).unwrap();
        assert_eq!(runs::<_, Quantity, _>(&home, pin, ask), (3, 0));
    }
    assert_eq!(d.accept(offer).unwrap(), Accepted::Shown);
    assert_eq!(d.next_wake().unwrap(), None);
    d.renew();
    let offer = offered(&mut d);
    let pin = offer.shown().pin();
    let ask = || {
        pin.once::<Total>(Totalling::Prices(vec![early, later]))
            .unwrap()
    };
    let ask = || runs::<_, Price, _>(&home, pin, ask);
    assert_eq!(runs::<_, Total, _>(&home, pin, ask), ((16, 0), 0));
    assert_eq!(d.accept(offer).unwrap(), Accepted::Shown);
    assert_eq!(d.next_wake().unwrap(), Some(at(6)));
    let stats = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    // Three of the note, then the total and each price it was given.
    assert_eq!((stats.hits, stats.misses), (6, 0));
}

#[test]
fn ordered_display_demands_share_a_single_unrelated_computation() {
    let (_, home, s) = world();
    let note = s
        .act(Run::fresh(InsertNote {
            scope: None,
            quantity: 3,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let mut d = s.live_display().unwrap();
    let offer = offered(&mut d);
    let pin = offer.shown().pin();
    let ask = || on_pin(pin, |job| job.ask::<Total>(&Totalling::Repeated(note, 8))).unwrap();
    let (answer, ran) = runs::<_, Quantity, _>(&home, pin, ask);
    assert_eq!((taken(answer), ran), (24, 1));
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .hits,
        7
    );
    assert_eq!(d.accept(offer).unwrap(), Accepted::Shown);
    assert_eq!(d.next_wake().unwrap(), None);
}
