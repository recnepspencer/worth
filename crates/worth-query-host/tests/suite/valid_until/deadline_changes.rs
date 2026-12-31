use super::*;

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
    let hits = home.memo_stats().unwrap().hits;
    let mut d = s.live_display().unwrap();
    for end in [0, 4, 2] {
        if end != 0 {
            s.act::<Edit, _>(Run::Fresh, s.principal(), None, |draft| {
                draft.set(row, Quote::UNTIL, Some(at(end)))
            })
            .unwrap();
        }
        let offer = offered(&mut d);
        assert_eq!(price(offer.shown().pin()), 8);
        assert_eq!(d.accept(offer).unwrap(), Accepted::Shown);
        assert_eq!(d.next_wake().unwrap(), (end != 0).then(|| at(end)));
    }
    assert_eq!(ran.get(), 0);
    assert_eq!(home.memo_stats().unwrap().hits, hits + 3);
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
    let note = insert_note(&s);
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
    s.act::<Edit, _>(Run::Fresh, who, None, |draft| {
        draft.set(later, Quote::UNTIL, Some(at(6)))
    })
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
    let stats = home.memo_stats().unwrap();
    // Three of the note, then the total and each price it was given.
    assert_eq!((stats.hits, stats.misses), (6, 0));
}

#[test]
fn ordered_display_demands_share_a_single_unrelated_computation() {
    let (_, home, s) = world();
    let note = insert_note(&s);
    let mut d = s.live_display().unwrap();
    let offer = offered(&mut d);
    let pin = offer.shown().pin();
    let ask = || on_pin(pin, |job| job.ask::<Total>(&Totalling::Repeated(note, 8))).unwrap();
    let (answer, ran) = runs::<_, Quantity, _>(&home, pin, ask);
    assert_eq!((taken(answer), ran), (24, 1));
    assert_eq!(home.memo_stats().unwrap().hits, 7);
    assert_eq!(d.accept(offer).unwrap(), Accepted::Shown);
    assert_eq!(d.next_wake().unwrap(), None);
}

#[test]
fn a_reference_gate_and_a_deadline_gate_each_guard_the_same_branch() {
    let (time, _home, s) = world();
    let (face, datum) = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
            let model = d.insert(Model { revision: 0 })?;
            let face = d.insert(Face { model, area: 1 })?;
            d.name_entity(face, "pick.faces", b"original")?;
            let target = d.named::<Faces>(face)?;
            let datum = d.insert(NewDatum { model, target }.build()?)?;
            d.insert(Term { until: Some(at(1)) })?;
            Ok((face, datum))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let before = s.branch_head().unwrap();
    let broken = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |d| d.delete(face))
        .unwrap_err();
    assert_eq!(broken.gate(), Some(REFERENCES.id()));
    assert_eq!(broken.spec().gate_subject, Some(datum.id()));
    time.advance(Duration::from_micros(1)).unwrap();
    let expired = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
            d.set(face, Face::AREA, 2)
        })
        .unwrap_err();
    assert_eq!(expired.gate(), Some(CURRENT.id()));
    assert_eq!(expired.spec().gate_reason, Some("expired"));
    assert_eq!(s.branch_head().unwrap(), before);
}

#[test]
fn indexed_current_gate_checks_unchanged_rows_on_the_actual_candidate_at_publication() {
    let (time, home, s) = world();
    let term = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
            d.insert(Term { until: Some(at(1)) })
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let other = quote(&s, 0, None);
    let writer = home
        .session(principal(&home, "writer", &[Ability::Read, Ability::Write]))
        .unwrap();
    let denied = writer.act::<Edit, _>(Run::Fresh, writer.principal(), None, |d| {
        d.rely_on_valid(term)
    });
    assert!(matches!(denied, Err(Error::Withheld { .. })));
    let before = s.branch_head().unwrap();
    let ((), staged) = s
        .prepare_preview::<Edit, _, _>(
            Run::Fresh,
            s.principal(),
            None,
            |d| d.set(other, Quote::PRICE, 1),
            |(), _| Ok(()),
        )
        .and_then(PreparedPreview::settled)
        .unwrap();
    time.advance(Duration::from_micros(1)).unwrap();
    let error = s.publish_preview(staged).unwrap_err();
    assert_eq!(error.gate(), Some(CURRENT.id()), "{error:?}");
    assert_eq!(error.spec().gate_reason, Some("expired"));
    let hidden = rely(&writer, other, || {}).unwrap_err();
    assert!(
        matches!(&hidden, Error::Authz(e) if matches!(**e, worth_authz::Error::RowsOutOfReach { .. })),
        "{hidden:?}"
    );
    assert_eq!(hidden.spec().gate_reason, None);
    assert_eq!(s.branch_head().unwrap(), before);
    time.advance(Duration::from_micros(1)).unwrap();
    assert_eq!(
        rely(&s, other, || {}).unwrap_err().gate(),
        Some(CURRENT.id())
    );
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
        d.set(term, Term::UNTIL, None)
    })
    .unwrap();
    rely(&s, other, || {}).unwrap();
}

#[test]
fn hidden_rows_and_withheld_fields_leave_identical_transcripts() {
    assert_eq!(hidden_transcript(3), hidden_transcript(4));
}

#[test]
fn deadline_trace_matches_disclosure_and_both_seal_samples_even_after_recovery() {
    let (time, home, s) = world();
    let early = quote(&s, 1, Some(at(2)));
    let later = quote(&s, 2, Some(at(4)));
    let mut d = s.live_display().unwrap();
    let next = |display: &mut worth_query_host::LiveDisplay<Orders>, rows: &[Row]| {
        let o = offered(display);
        for &row in rows {
            let _ = o.shown().pin().get(row).unwrap();
        }
        assert_eq!(display.accept(o).unwrap(), Accepted::Shown);
        display
            .next_wake()
            .unwrap()
            .map_or(0, |t| (t.unix_micros() - 1_000_000) as u64)
    };
    let first = next(&mut d, &[later, early]);
    let mut hidden = home
        .session(entrant(&home, "supplier"))
        .unwrap()
        .live_display()
        .unwrap();
    let quiet = next(&mut hidden, &[early]);
    time.advance(Duration::from_micros(1)).unwrap();
    let before = rely(&s, early, || {}).is_ok();
    let head = s.branch_head().unwrap();
    let late = rely(&s, early, || {
        time.advance(Duration::from_micros(1)).unwrap()
    });
    assert!(matches!(late, Err(Error::LeaseChanged)), "{late:?}");
    let equal = rely(&s, early, || panic!("expired draft"));
    let after_wake = next(&mut d, &[early]);
    time.advance(Duration::from_micros(1)).unwrap();
    let after = rely(&s, early, || panic!("expired draft"));
    assert!(matches!(equal, Err(Error::LeaseChanged)));
    assert!(matches!(after, Err(Error::LeaseChanged)));
    assert_eq!(s.branch_head().unwrap(), head);
    let rolled_back = rollback();
    assert_eq!(
        vec![
            first,
            after_wake,
            quiet,
            u64::from(before),
            u64::from(equal.is_ok()),
            u64::from(after.is_ok()),
            u64::from(late.is_ok()),
            u64::from(rolled_back)
        ],
        vector("deadlineVector")
    );
}

#[test]
fn display_question_rearms_a_carried_deadline_and_expires_once() {
    use worth_query_host::{DisplayQuestion, JobEnd, JobStanding};
    let (time, _home, s) = world();
    let row = quote(&s, 8, Some(at(2)));
    let mut d = s.live_display().unwrap();
    let mut q = DisplayQuestion::<Price>::new();
    let first = offered(&mut d);
    let mut launched = None;
    q.want(first.shown(), row, |ticket, price, stop| {
        launched = Some((ticket, price, stop));
        Ok(())
    })
    .unwrap();
    let (ticket, price, stop) = launched.unwrap();
    q.finish(ticket, JobEnd::Answered(price)).unwrap();
    assert_eq!(d.accept(first).unwrap(), Accepted::Shown);
    quote(&s, 9, Some(at(1)));
    let next = offered(&mut d);
    q.want(next.shown(), row, |_, _, _| panic!("restarted"))
        .unwrap();
    assert_eq!(d.accept(next).unwrap(), Accepted::Shown);
    assert_eq!(d.next_wake().unwrap(), Some(at(2)));
    assert_eq!(
        q.standing(d.shown().unwrap()).unwrap(),
        Some(JobStanding::Answered(&8))
    );
    time.advance(Duration::from_micros(2)).unwrap();
    assert_eq!(q.standing(d.shown().unwrap()).unwrap(), None);
    let expired = offered(&mut d);
    q.want(expired.shown(), row, |_, _, _| Ok(())).unwrap();
    assert!(stop.is_cancelled());
    assert_eq!(
        q.standing(expired.shown()).unwrap(),
        Some(JobStanding::Running)
    );
    assert_eq!(d.accept(expired).unwrap(), Accepted::Shown);
    assert!(matches!(d.poll().unwrap(), DisplayFrame::Quiet));
}

#[test]
fn a_display_question_on_an_expired_offer_lets_the_display_renew() {
    use worth_query_host::{DisplayQuestion, JobStanding};
    let (time, _home, s) = world();
    let row = quote(&s, 8, Some(at(2)));
    let mut d = s.live_display().unwrap();
    let mut held = DisplayQuestion::<Price>::new();
    let mut late = DisplayQuestion::<Price>::new();
    let first = offered(&mut d);
    let mut launched = None;
    held.want(first.shown(), row, |ticket, _, stop| {
        launched = Some((ticket, stop));
        Ok(())
    })
    .unwrap();
    let (_ticket, stop) = launched.unwrap();
    drop(first);
    time.advance(Duration::from_micros(2)).unwrap();
    // Nothing was accepted, so the retry keeps the sample taken before expiry.
    let retry = offered(&mut d);
    assert!(retry.shown().as_of() < at(2));
    held.want(retry.shown(), row, |_, _, _| panic!("restarted"))
        .unwrap();
    late.want(retry.shown(), row, |_, _, _| Ok(())).unwrap();
    assert!(!stop.is_cancelled());
    for q in [&held, &late] {
        assert_eq!(q.standing(retry.shown()).unwrap(), None);
    }
    assert_eq!(d.accept(retry).unwrap(), Accepted::Superseded);
    let renewed = offered(&mut d);
    assert_eq!(renewed.shown().as_of(), at(2));
    let mut fresh = 0;
    held.want(renewed.shown(), row, |_, price, _| {
        fresh += 1;
        assert_eq!(price, 8);
        Ok(())
    })
    .unwrap();
    assert_eq!(fresh, 1);
    assert!(stop.is_cancelled());
    assert_eq!(d.accept(renewed).unwrap(), Accepted::Shown);
    assert_eq!(
        held.standing(d.shown().unwrap()).unwrap(),
        Some(JobStanding::Running)
    );
    assert!(matches!(d.poll().unwrap(), DisplayFrame::Quiet));
}
