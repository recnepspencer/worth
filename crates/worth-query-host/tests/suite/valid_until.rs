//! Deadlines are disclosed evidence. Only explicit reliance and the
//! unconditional gate make their expiry a reason to refuse publication.
use super::fixture::{clock, config_at, entrant, principal, rights_on, OWNER, SCOPE, VIEWER};
use super::live_frames::{offered, vector};
use std::sync::Arc;
use std::time::Duration;
use worth_query_decl::{
    worth_program, BranchAuthorization, BranchGateDecl, BranchPolicyDecl, Disclosed, EntityRef,
    RebacPolicy, Timestamp, WorthAction, WorthBranch, WorthBranchPolicy, WorthProducer, WorthQuery,
    WorthSchema,
};
use worth_query_host::{
    Ability, Accepted, Acted, DisplayFrame, Error, Grant, GrantTarget, Home, ManualClock,
    PreparedPreview, RamDisk, RamMedia, Reading, Run, Session, SnapshotRead,
};

#[derive(WorthSchema)]
#[worth(entity = "orders.quote")]
pub struct Quote {
    pub price: u64,
    #[worth(valid_until)]
    pub until: Option<Timestamp>,
}

#[derive(WorthSchema)]
#[worth(entity = "orders.term")]
pub struct Term {
    #[worth(sensitive, valid_until)]
    pub until: Option<Timestamp>,
}

#[derive(WorthSchema)]
#[worth(entity = "orders.waiver")]
pub struct Waiver {
    pub revision: u64,
    #[worth(index(ordered), valid_until)]
    pub until: Timestamp,
}

#[derive(WorthAction)]
#[worth(action = "orders.edit", writes(Quote, Term, Waiver))]
pub struct Edit {}

#[derive(WorthQuery)]
#[worth(query = "orders.cheapest", from = Quote, public, order_by(price), select(price), limit = 1)]
pub struct Cheapest {}

#[derive(WorthProducer)]
#[worth(producer = "orders.price", evaluation = fresh, output = u64, reads(Quote))]
pub struct Price;

const CURRENT: BranchGateDecl = BranchGateDecl::current::<Term>();
pub struct Terms;
impl WorthBranchPolicy for Terms {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("orders.policy", &[CURRENT], &[]);
}

#[derive(WorthBranch)]
#[worth(branch = "main", policy = Terms)]
pub struct Main;

worth_program! {
    pub struct Orders;
    name: "orders", entities: [Quote, Term, Waiver], actions: [Edit], producers: [Price], queries: [Cheapest],
    branches: [Main], policies: [Terms],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Row = EntityRef<Quote>;
fn at(offset: i64) -> Timestamp {
    Timestamp::from_unix_micros(1_000_000 + offset)
}

fn world() -> (Arc<ManualClock>, Home<Orders>, Session<Orders>) {
    let time = clock();
    let home = Home::<Orders>::open(RamMedia::new(&RamDisk::new()), config_at(time.clone()))
        .unwrap()
        .0;
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    (time, home, owner)
}

fn quote(s: &Session<Orders>, price: u64, until: Option<Timestamp>) -> Row {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
        d.insert(Quote { price, until })
    })
    .and_then(Acted::executed)
    .unwrap()
    .0
}

fn rely(s: &Session<Orders>, row: Row, advance: impl Fn()) -> Result<(), Error> {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
        d.rely_on_valid(row)?;
        advance();
        let price = d.row(row)?.price;
        d.set(row, Quote::PRICE, price + 1)
    })
    .and_then(Acted::executed)
    .map(drop)
}

#[test]
fn disclosed_meet_wakes_once_then_withdraws_at_the_grant_boundary() {
    let (time, home, s) = world();
    let early = quote(&s, 1, Some(at(2)));
    let later = quote(&s, 2, Some(at(4)));
    let reader = entrant(&home, "reader");
    let target = GrantTarget::Scope(SCOPE);
    let grant = Grant::allow(
        home.governance().grant_id(b"window"),
        reader,
        rights_on(target, VIEWER),
        target,
    );
    home.governance().grant(&grant.expiring_at(at(5))).unwrap();
    let mut display = home.session(reader).unwrap().live_display().unwrap();
    let first = offered(&mut display);
    let token = *first.shown().head();
    let key = first.shown().view().clone();
    let pin = first.shown().pin().clone();
    assert_eq!(pin.row(later).unwrap().price, 2);
    assert_eq!(pin.row(early).unwrap().price, 1);
    assert_eq!(display.accept(first).unwrap(), Accepted::Shown);
    assert_eq!(display.next_wake().unwrap(), Some(at(2)));
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
    time.advance(Duration::from_micros(2)).unwrap();
    let next = offered(&mut display);
    assert_eq!(*next.shown().head(), token);
    assert_ne!(next.shown().view(), &key);
    assert_eq!(next.shown().as_of(), at(2));
    assert_eq!(next.shown().pin().row(early).unwrap().price, 1);
    assert_eq!(display.accept(next).unwrap(), Accepted::Shown);
    assert_eq!(display.next_wake().unwrap(), Some(at(5)));
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
    time.advance(Duration::from_micros(3)).unwrap();
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Withdrawn));
    assert!(display.shown().is_none());
    assert!(offered(&mut display)
        .shown()
        .pin()
        .get(early)
        .unwrap()
        .is_none());
}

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

#[test]
fn equal_memo_output_cannot_hide_a_new_deadline_or_release_a_late_offer() {
    let (time, _home, s) = world();
    let row = quote(&s, 8, Some(at(4)));
    let price = |pin: &worth_query_host::PinnedSnapshot<Orders>| {
        pin.produce::<Price>(Reading::for_rows(b"", &[row.id()]), |r| {
            Ok(r.row(row)?.price)
        })
        .unwrap()
    };
    assert_eq!(price(&s.pin().unwrap()), 8);
    let mut d = s.live_display().unwrap();
    for end in [4, 2] {
        if end == 2 {
            s.act::<Edit, _>(Run::Fresh, s.principal(), None, |draft| {
                draft.set(row, Quote::UNTIL, Some(at(end)))
            })
            .unwrap();
        }
        let offer = offered(&mut d);
        assert_eq!(price(offer.shown().pin()), 8);
        assert_eq!(d.accept(offer).unwrap(), Accepted::Shown);
        assert_eq!(d.next_wake().unwrap(), Some(at(end)));
    }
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
    let before = s.expected_head().unwrap();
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
    assert_eq!(s.expected_head().unwrap(), before);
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

fn hidden_transcript(end: i64) -> Vec<u64> {
    let (time, home, s) = world();
    let quote = quote(&s, 1, Some(at(end)));
    let term = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
            d.insert(Term {
                until: Some(at(end)),
            })
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let mut transcript = Vec::new();
    let supplier = entrant(&home, "supplier");
    let limited = principal(&home, "limited", VIEWER);
    let mut displays =
        [supplier, limited].map(|who| home.session(who).unwrap().live_display().unwrap());
    for d in &mut displays {
        let offer = offered(d);
        let pin = offer.shown().pin();
        if pin.principal() == limited {
            assert!(pin.exists(term).unwrap());
            assert!(matches!(pin.view(term).unwrap().until, Disclosed::Withheld));
        } else {
            assert!(pin.get(quote).unwrap().is_none());
        }
        transcript.push(pin.rows_projected());
        assert_eq!(d.accept(offer).unwrap(), Accepted::Shown);
        assert_eq!(d.next_wake().unwrap(), None);
    }
    let mut owner = s.live_display().unwrap();
    let offer = offered(&mut owner);
    assert!(offer.shown().pin().exists(term).unwrap());
    assert_eq!(owner.accept(offer).unwrap(), Accepted::Shown);
    assert_eq!(owner.next_wake().unwrap(), Some(at(end)));
    for _ in 0..5 {
        time.advance(Duration::from_micros(1)).unwrap();
        for d in &mut displays {
            assert!(matches!(d.poll().unwrap(), DisplayFrame::Quiet));
            transcript.push(d.next_wake().unwrap().map_or(0, |_| 1));
        }
    }
    transcript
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
    let head = s.expected_head().unwrap();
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
    assert_eq!(s.expected_head().unwrap(), head);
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

fn rollback() -> bool {
    let disk = RamDisk::new();
    let time = clock();
    let home = Home::<Orders>::open(RamMedia::new(&disk), config_at(time.clone()))
        .unwrap()
        .0;
    let who = principal(&home, "owner", OWNER);
    let s = home.session(who).unwrap();
    let row = quote(&s, 1, Some(at(2)));
    time.advance(Duration::from_micros(1)).unwrap();
    rely(&s, row, || {}).unwrap();
    let head = s.expected_head().unwrap();
    drop((s, home));
    disk.crash();
    let wall = clock();
    let home = Home::<Orders>::open(RamMedia::new(&disk), config_at(wall.clone()))
        .unwrap()
        .0;
    assert_eq!(home.clock().unwrap(), at(1));
    let s = home.session(who).unwrap();
    assert_eq!(s.pin().unwrap().row(row).unwrap().until, Some(at(2)));
    let refused = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.rely_on_valid(row)?;
        d.set(row, Quote::PRICE, 7)
    });
    assert!(
        matches!(&refused, Err(Error::Relational(e)) if matches!(**e, worth_relational::Error::TimeUnavailable)),
        "{refused:?}"
    );
    assert_eq!(s.expected_head().unwrap().head(), head.head());
    wall.advance(Duration::from_micros(1)).unwrap();
    rely(&s, row, || {}).unwrap();
    refused.is_ok()
}
