//! Deadlines are disclosed evidence. Only explicit reliance and the
//! unconditional gate make their expiry a reason to refuse publication.
use super::fixture::datums::{Datum, Face, Faces, Geometry, Model, NewDatum, Resolve};
use super::fixture::{clock, config_at, entrant, principal, rights_on, OWNER, SCOPE, VIEWER};
use super::live_frames::{offered, vector};
use crate::suite::one_job::{DemandOnce, PersistOnce};
use std::sync::Arc;
use std::time::Duration;
use worth_query_decl::{
    worth_part, worth_program, BranchAuthorization, BranchGateDecl, BranchPolicyDecl, Disclosed,
    EntityRef, RebacPolicy, Timestamp, WorthAction, WorthBranch, WorthBranchPolicy, WorthProducer,
    WorthQuery, WorthSchema,
};
use worth_query_host::{
    Ability, Accepted, Acted, DisplayFrame, Error, Grant, GrantTarget, Home, ManualClock,
    PreparedPreview, RamDisk, RamMedia, Reading, Run, Session, SnapshotRead, MAIN,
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

#[derive(WorthSchema)]
#[worth(entity = "orders.note")]
pub struct Note {
    pub quantity: u64,
}

#[derive(WorthAction)]
#[worth(
    action = "orders.edit",
    writes(Quote, Term, Waiver, Note, Model, Face, Datum)
)]
pub struct Edit {}

#[derive(WorthQuery)]
#[worth(query = "orders.cheapest", from = Quote, public, order_by(price), select(price), limit = 1)]
pub struct Cheapest {}

#[derive(WorthProducer)]
#[worth(producer = "orders.price", evaluation = fresh, output = u64, memo(Quote::PRICE), reads(Quote::PRICE))]
pub struct Price;

#[derive(WorthProducer)]
#[worth(producer = "orders.quantity", evaluation = fresh, output = u64, reads(Note::QUANTITY))]
pub struct Quantity;

#[derive(WorthProducer)]
#[worth(producer = "orders.total", evaluation = fresh, output = u64, reads(Note::QUANTITY))]
pub struct Total;

const REFERENCES: BranchGateDecl = BranchGateDecl::reference::<Resolve>();
const CURRENT: BranchGateDecl = BranchGateDecl::current::<Term>();
pub struct Terms;
impl WorthBranchPolicy for Terms {
    const POLICY: BranchPolicyDecl =
        BranchPolicyDecl::new("orders.policy", &[REFERENCES, CURRENT], &[]);
}

#[derive(WorthBranch)]
#[worth(branch = "main", policy = Terms)]
pub struct Main;

worth_part! {
    pub struct Quotes;
    entities: [Quote],
}

worth_program! {
    pub struct Orders;
    name: "orders", parts: [Quotes, Geometry], entities: [Term, Waiver, Note], actions: [Edit], producers: [Price, Quantity, Total], queries: [Cheapest],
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
        // A part's reliance must still fence writes through the outer draft.
        d.part::<Quotes>().rely_on_valid(row)?;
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
    let prior = first.shown().as_of();
    let pin = first.shown().pin().clone();
    assert_eq!(pin.row(later).unwrap().price, 2);
    assert_eq!(pin.row(early).unwrap().price, 1);
    assert_eq!(display.accept(first).unwrap(), Accepted::Shown);
    assert_eq!(display.next_wake().unwrap(), Some(at(2)));
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
    time.advance(Duration::from_micros(2)).unwrap();
    let next = offered(&mut display);
    assert_eq!(*next.shown().head(), token);
    assert_ne!(next.shown().as_of(), prior);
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
    let (time, home, s) = world();
    let row = quote(&s, 8, None);
    let runs = std::cell::Cell::new(0);
    let price = |pin: &worth_query_host::PinnedSnapshot<Orders>| {
        pin.ask_once::<Price>(Reading::for_rows(b"", &[row.id()]), |r, _| {
            runs.set(runs.get() + 1);
            Ok(r.field(row, Quote::PRICE)?.present().unwrap())
        })
        .unwrap()
    };
    assert_eq!(price(&s.pin().unwrap()), 8);
    assert_eq!(runs.take(), 1);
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
    assert_eq!(runs.get(), 0);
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
    assert_eq!(runs.get(), 0);
}

#[test]
fn cold_display_replays_nested_deadline_rows_and_unrelated_durable_hits() {
    let disk = RamDisk::new();
    let time = clock();
    let open = || {
        Home::<Orders>::open(RamMedia::new(&disk), config_at(time.clone()))
            .unwrap()
            .0
    };
    let home = open();
    let who = principal(&home, "owner", OWNER);
    let s = home.session(who).unwrap();
    let early = quote(&s, 8, Some(at(1)));
    let later = quote(&s, 8, Some(at(4)));
    let note = insert_note(&s);
    let ids = [note.id()];
    let quantity = Reading::for_rows(b"note", &ids);
    let total = Reading::for_rows(b"total", &[]);
    {
        let mut d = s.live_display().unwrap();
        let offer = offered(&mut d);
        let pin = offer.shown().pin();
        assert_eq!(
            home.save::<Quantity>(pin, quantity, |r, _| Ok(r.row(note)?.quantity))
                .unwrap(),
            3
        );
        let computed = home
            .save::<Total>(pin, total, |parent, _| {
                let mut sum = 0;
                for (reading, row) in [
                    (Reading::for_rows(b"price", &[early.id()]), early),
                    (Reading::for_rows(b"later", &[]).with_dynamic_reads(), later),
                ] {
                    sum += parent.produce::<Price>(reading, |child, _| {
                        Ok(child.field(row, Quote::PRICE)?.present().unwrap())
                    })?;
                }
                Ok(sum)
            })
            .unwrap();
        assert_eq!(computed, 16);
        assert_eq!(d.accept(offer).unwrap(), Accepted::Shown);
        assert_eq!(d.next_wake().unwrap(), Some(at(1)));
    }
    drop(s);
    home.close().unwrap();
    drop(home);
    time.advance(Duration::from_micros(1)).unwrap();
    let home = open();
    let s = home.session(who).unwrap();
    // The dynamic child selected only the price. A cold hit must reuse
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
        assert_eq!(
            home.save::<Quantity>(pin, quantity, |_, _| panic!("recomputed note"))
                .unwrap(),
            3
        );
    }
    assert_eq!(d.accept(offer).unwrap(), Accepted::Shown);
    assert_eq!(d.next_wake().unwrap(), None);
    d.renew();
    let offer = offered(&mut d);
    assert_eq!(
        offer
            .shown()
            .pin()
            .ask_once::<Total>(total, |_, _| panic!("recomputed total"))
            .unwrap(),
        16
    );
    assert_eq!(d.accept(offer).unwrap(), Accepted::Shown);
    assert_eq!(d.next_wake().unwrap(), Some(at(6)));
    let stats = home.memo_stats().unwrap();
    assert_eq!((stats.hits, stats.misses), (4, 0));
}

fn insert_note(s: &Session<Orders>) -> EntityRef<Note> {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
        d.insert(Note { quantity: 3 })
    })
    .and_then(Acted::executed)
    .unwrap()
    .0
}

#[test]
fn ordered_display_demands_share_a_single_unrelated_computation() {
    use std::sync::atomic::{AtomicU64, Ordering};
    let (_, home, s) = world();
    let note = insert_note(&s);
    let ids = [note.id()];
    let mut d = s.live_display().unwrap();
    let offer = offered(&mut d);
    let runs = AtomicU64::new(0);
    let job = offer
        .shown()
        .pin()
        .compute_job(
            super::fixture::budget(100000, 1 << 24),
            worth_query_host::CancellationSource::new().token(),
        )
        .unwrap();
    let (answer, _) = job
        .run(|ctx| {
            Ok(
                ctx.produce::<Total>(Reading::for_rows(b"batch", &[]), |parent, _| {
                    let values = parent.produce_ordered::<Quantity, _>(
                        ctx.work(),
                        &[(); 8],
                        |_| Reading::for_rows(b"same", &ids),
                        |child, _, _| {
                            runs.fetch_add(1, Ordering::SeqCst);
                            Ok(child.row(note)?.quantity)
                        },
                    )?;
                    Ok(values.iter().sum())
                })?,
            )
        })
        .unwrap();
    assert_eq!((answer, runs.into_inner()), (24, 1));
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

fn rollback() -> bool {
    let disk = RamDisk::new();
    let time = clock();
    let home = Home::<Orders>::open(RamMedia::new(&disk), config_at(time.clone()))
        .unwrap()
        .0;
    let who = principal(&home, "owner", OWNER);
    let s = home.session(who).unwrap();
    let row = quote(&s, 1, Some(at(2)));
    let old = quote(&s, 2, Some(at(1)));
    let note = insert_note(&s);
    let target = GrantTarget::Scope(SCOPE);
    let branch = GrantTarget::Branch(MAIN);
    let temporary = entrant(&home, "temporary steward");
    let permanent = entrant(&home, "permanent steward");
    for (who, label) in [(temporary, "temporary"), (permanent, "permanent")] {
        let grant = Grant::allow(
            home.governance().grant_id(label.as_bytes()),
            who,
            rights_on(branch, &[Ability::Protect]),
            branch,
        );
        let grant = if who == temporary {
            grant.expiring_at(at(5))
        } else {
            grant
        };
        home.governance().grant(&grant).unwrap();
    }
    let grant = home.governance().grant_id(b"revocable");
    let reader = entrant(&home, "reader");
    home.governance()
        .grant(&Grant::allow(
            grant,
            reader,
            rights_on(target, VIEWER),
            target,
        ))
        .unwrap();
    time.advance(Duration::from_micros(1)).unwrap();
    rely(&s, row, || {}).unwrap();
    let head = s.branch_head().unwrap();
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
    assert_eq!(s.branch_head().unwrap().head(), head.head());
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(note, Note::QUANTITY, 4))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(s.pin().unwrap().row(note).unwrap().quantity, 4);
    assert_eq!(s.pin().unwrap().row(old).unwrap().until, Some(at(1)));
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(old, Quote::UNTIL, Some(at(6)))
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(s.pin().unwrap().row(old).unwrap().until, Some(at(6)));
    assert!(home.governance().grant_stands(target, grant, None).unwrap());
    home.governance().revoke(target, grant).unwrap();
    assert!(!home.governance().grant_stands(target, grant, None).unwrap());
    let gated = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.insert(Term { until: Some(at(5)) })
    });
    assert!(
        matches!(&gated, Err(Error::Relational(e)) if matches!(**e, worth_relational::Error::TimeUnavailable)),
        "{gated:?}"
    );
    // The covered floor is still inside the grant window. Clamping the
    // authority sample alone would let a temporary steward change policy.
    let temporary = home.session(temporary).unwrap();
    let permanent = home.session(permanent).unwrap();
    let original = home.governance().protection(MAIN).unwrap();
    let locked = original.forbid_direct_writes();
    assert_ne!(original, locked);
    let change = temporary.branches().protect(MAIN, locked);
    assert!(
        matches!(&change, Err(Error::Relational(e)) if matches!(**e, worth_relational::Error::TimeUnavailable)),
        "{change:?}"
    );
    assert_eq!(home.governance().protection(MAIN).unwrap(), original);
    permanent.branches().protect(MAIN, locked).unwrap();
    assert_eq!(home.governance().protection(MAIN).unwrap(), locked);
    wall.advance(Duration::from_micros(1)).unwrap();
    temporary.branches().protect(MAIN, original).unwrap();
    assert_eq!(home.governance().protection(MAIN).unwrap(), original);
    rely(&s, row, || {}).unwrap();
    refused.is_ok()
}

impl worth_query_host::DisplayProducer for Price {
    type Program = Orders;
    type Subject = Quote;
    type Answer = u64;

    fn read(reads: &worth_query_host::Confined<'_, Orders>, row: Row) -> Result<u64, Error> {
        Ok(reads.field(row, Quote::PRICE)?.present().unwrap())
    }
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
