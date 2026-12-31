use super::*;
use worth_query_ops::OpsDraftAdvancedExt;

#[test]
fn a_reference_gate_and_a_deadline_gate_each_guard_the_same_branch() {
    let (time, _home, s) = world();
    let (face, datum) = s
        .act(Run::fresh(s.principal(), Edit {}), |d, _| {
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
        .act(Run::fresh(s.principal(), Edit {}), |d, _| d.delete(face))
        .unwrap_err();
    assert_eq!(broken.gate().map(|g| g.gate()), Some(REFERENCES.id()));
    assert_eq!(broken.spec().gate_subject, Some(datum.id()));
    time.advance(Duration::from_micros(1)).unwrap();
    let expired = s
        .act(Run::fresh(s.principal(), Edit {}), |d, _| {
            d.set(face, Face::AREA, 2)
        })
        .unwrap_err();
    assert_eq!(expired.gate().map(|g| g.gate()), Some(CURRENT.id()));
    assert_eq!(expired.spec().gate_reason, Some("expired"));
    assert_eq!(s.branch_head().unwrap(), before);
}

#[test]
fn indexed_current_gate_checks_unchanged_rows_on_the_actual_candidate_at_publication() {
    let (time, home, s) = world();
    let term = s
        .act(Run::fresh(s.principal(), Edit {}), |d, _| {
            d.insert(Term { until: Some(at(1)) })
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let other = quote(&s, 0, None);
    let writer = home
        .session(principal(&home, "writer", &[Ability::Read, Ability::Write]))
        .unwrap();
    let denied = writer.act(Run::fresh(writer.principal(), Edit {}), |d, _| {
        d.rely_on_valid(term)
    });
    assert!(matches!(denied, Err(ref e) if e.code() == "HOST_WITHHELD"));
    let before = s.branch_head().unwrap();
    let ((), staged) = s
        .prepare_preview::<_, _, _>(
            Run::fresh(s.principal(), Edit {}),
            |d, _| d.set(other, Quote::PRICE, 1),
            |(), _| Ok(()),
        )
        .and_then(PreparedPreview::settled)
        .unwrap();
    time.advance(Duration::from_micros(1)).unwrap();
    let error = s.publish_preview(staged).unwrap_err();
    assert_eq!(
        error.gate().map(|g| g.gate()),
        Some(CURRENT.id()),
        "{error:?}"
    );
    assert_eq!(error.spec().gate_reason, Some("expired"));
    let hidden = rely(&writer, other, || {}).unwrap_err();
    assert!(
        matches!(&hidden, __e if __e.code() == "AUTHZ_ROWS_OUT_OF_REACH"),
        "{hidden:?}"
    );
    assert_eq!(hidden.spec().gate_reason, None);
    assert_eq!(s.branch_head().unwrap(), before);
    time.advance(Duration::from_micros(1)).unwrap();
    assert_eq!(
        rely(&s, other, || {}).unwrap_err().gate().map(|g| g.gate()),
        Some(CURRENT.id())
    );
    s.act(Run::fresh(s.principal(), Edit {}), |d, _| {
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
            let _ = o.shown().pin().get_row(row).unwrap();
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
    assert!(
        matches!(late, Err(ref e) if e.code() == "REL_LEASE_CHANGED"),
        "{late:?}"
    );
    let equal = rely(&s, early, || panic!("expired draft"));
    let after_wake = next(&mut d, &[early]);
    time.advance(Duration::from_micros(1)).unwrap();
    let after = rely(&s, early, || panic!("expired draft"));
    assert!(matches!(equal, Err(ref e) if e.code() == "REL_LEASE_CHANGED"));
    assert!(matches!(after, Err(ref e) if e.code() == "REL_LEASE_CHANGED"));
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
    let mut q = DisplayQuestion::<Orders, Price>::new();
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
    let mut held = DisplayQuestion::<Orders, Price>::new();
    let mut late = DisplayQuestion::<Orders, Price>::new();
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
