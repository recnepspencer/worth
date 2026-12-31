use super::*;

#[test]
fn page_binds_only_the_selected_row_even_when_the_deadline_is_unprojected() {
    let (time, _home, s) = world();
    let loser = quote(&s, 10, Some(at(1)));
    let winner = quote(&s, 9, Some(at(3)));
    let mut display = s.live_display().unwrap();
    let abandoned = offered(&mut display);
    assert_eq!(abandoned.shown().pin().row(loser).unwrap().price, 10);
    drop(abandoned);
    let offer = offered(&mut display);
    let page = offer.shown().pin().query(Cheapest {}).unwrap();
    assert_eq!(page.rows().len(), 1);
    assert_eq!(page.rows()[0].id().unwrap(), winner);
    assert_eq!(display.accept(offer).unwrap(), Accepted::Shown);
    assert_eq!(display.next_wake().unwrap(), Some(at(3)));
    time.advance(Duration::from_micros(1)).unwrap();
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
    time.advance(Duration::from_micros(2)).unwrap();
    let update = offered(&mut display);
    assert_eq!(
        update
            .shown()
            .pin()
            .query(Cheapest {})
            .unwrap()
            .rows()
            .len(),
        1
    );
    assert_eq!(display.accept(update).unwrap(), Accepted::Shown);
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
}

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
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
        assert_eq!(d.row(older)?.until, Some(at(1)));
        d.rely_on_valid(newer)?;
        d.set(older, Quote::PRICE, 8)
    })
    .unwrap();
    let equal = offered(&mut display);
    assert_eq!(select(equal.shown()), Some(newer));
    assert_eq!(display.accept(equal).unwrap(), Accepted::Shown);
    assert_eq!(display.next_wake().unwrap(), Some(at(3)));
    time.advance(Duration::from_micros(2)).unwrap();
    let expired = offered(&mut display);
    assert_eq!(select(expired.shown()), None);
    assert_eq!(display.accept(expired).unwrap(), Accepted::Shown);
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
    assert!(matches!(rely(&s, newer, || {}), Err(Error::LeaseChanged)));
}

#[test]
fn latest_applicable_waiver_replaces_the_old_arm_and_alone_binds_publication() {
    let (time, _home, s) = world();
    let insert = |revision, until| {
        s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
            d.insert(Waiver { revision, until })
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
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
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
        assert_eq!(d.row(first)?.until, at(1));
        d.rely_on_valid(second)?;
        d.insert(Quote {
            price: 1,
            until: None,
        })
    })
    .and_then(Acted::executed)
    .unwrap();
}
