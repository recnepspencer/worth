//! A payment provider posting signed webhooks to a home's durable inbox
//! while deliveries repeat ten times over, arrive out of order, are
//! tampered with by one bit, replayed from outside the ±300 s window in
//! either direction, signed across secret rotations, sent one byte past
//! the body limit or as junk, while the home's worker admits them in its
//! own time, `MAIN` is undone and the sender retries, the home crashes
//! and reopens, and an environment fork serves outbound notices.
//!
//! The oracle predicts every delivery's answer: refused for a signature
//! that is not the current or previous secret's over the exact bytes, for
//! a body past the limit, or a timestamp outside the window on the home
//! clock; otherwise appended once per event id and deduplicated after. It
//! admits every appended entry in append order, each invoice's sequence
//! only upward, so a stale one is superseded and junk is rejected. After
//! every step each entry's status and the payments on `MAIN` must be the
//! oracle's: one payment per admitted event, never one an undo took back,
//! however often its sender retries.
//!
//! A ledger's payments are staged: each admitted event waits on its own
//! intake, two open at most, a delivery past the cap staying accepted
//! until a landing or rejection frees a slot. `MAIN` holds a ledger
//! payment only once a lead landed its intake, and each open intake holds
//! its own ledger payment and no other.

mod world;

use std::sync::mpsc;

use dst_court::{Matrix, Rng, Trace};
use worth_jobs::{
    Error, InboxStatus, OutboundSigner, OutboundWebhooks, RejectReason, WorthWebhookIngress,
};
use worth_query_host::{
    BranchId, DriverOutcome, EffectPosture, RamDisk, RamMedia, Resolutions, Run,
};
use worth_sso::HybridSigningKey;

use super::matrix_run::run_matrix;
use world::{
    binding, config, headers, paid, secret, tag, Entry, Expect, Notice, Notify, World, FORK,
    INTAKE, INVOICES, LEDGER_INVOICES, LEDGER_SECRET, MAX_BODY, WINDOW,
};

pub const MATRIX: Matrix = Matrix::new("webhook_inbox_dst", 64, 60);

#[test]
fn webhook_inbox_dst() {
    let coverage = std::cell::RefCell::new(super::coverage::Coverage::default());
    run_matrix(&MATRIX, |seed, steps, trace| {
        coverage.borrow_mut().absorb(simulate(seed, steps, trace));
    });
    coverage.into_inner().covers(&[
        "delivery appended",
        "ten copies appended once",
        "duplicate deduplicated",
        "payment admitted",
        "stale delivery superseded",
        "5,3,4,6,2 landed in sequence order",
        "tampered body refused",
        "tampered signature refused",
        "tampered timestamp refused",
        "tampered event id refused",
        "replay refused: too old",
        "replay refused: from the future",
        "accepted under the previous secret",
        "retired secret refused",
        "body one byte past the limit refused",
        "body at the limit appended",
        "junk rejected as malformed",
        "admitted ahead of the worker",
        "undo took a payment back",
        "undone payment's retry deduplicated",
        "fork sent no notice",
        "ledger payment quarantined",
        "stale ledger delivery superseded",
        "ledger delivery waits at the cap",
        "waiting delivery admitted once a slot freed",
        "intake landed",
        "intake rejected",
        "home crashed and reopened",
    ]);
}

#[derive(Clone, Copy, Debug)]
enum Op {
    /// Sends invoice `.0`'s sequence `.1` `copies` times, `skew` seconds
    /// off the home clock, signed `back` rotations ago.
    Deliver(u64, u64, usize, i64, usize),
    /// Sends sequences 5, 3, 4, 6, 2 above `base`, draining after each.
    Ordered(u64, u64, bool),
    /// Flips one bit of part `.2` of a delivery, at `.3`.
    Tamper(u64, u64, u8, usize),
    Replay(u64, u64, i64),
    Oversize,
    Junk(usize, u64),
    Rotate,
    Drain,
    Admit(usize),
    Advance(i64),
    Undo,
    /// The sender retries an undone payment's delivery.
    Retry(usize),
    Fork,
    /// The ledger sends invoice `.0`'s sequence `.1`.
    Ledger(u64, u64),
    Land(usize),
    Reject(usize),
    Crash,
}

impl std::fmt::Display for Op {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

fn draw(rng: &mut Rng, w: &World, ordered: &mut u64) -> Op {
    let invoice = 1 + rng.below(INVOICES);
    let open = w.intakes().len() as u64;
    loop {
        return match rng.below(30) {
            0..=4 => {
                let copies = if rng.below(4) == 0 { 10 } else { 1 };
                let back = rng.below(w.generation.min(1) as u64 + 1) as usize;
                Op::Deliver(
                    invoice,
                    1 + rng.below(30),
                    copies,
                    rng.below(601) as i64 - 300,
                    back,
                )
            }
            5 => {
                *ordered += 10;
                Op::Ordered(invoice, 100 + *ordered, rng.below(2) == 0)
            }
            6 => Op::Tamper(
                invoice,
                1 + rng.below(30),
                rng.below(4) as u8,
                rng.next_u64() as usize,
            ),
            7 => {
                let by = 300 + rng.below(3_600) as i64;
                Op::Replay(
                    invoice,
                    1 + rng.below(30),
                    if rng.below(2) == 0 { by } else { -by },
                )
            }
            8 if rng.below(2) == 0 => Op::Oversize,
            9 => {
                let len = match rng.below(4) {
                    0 => MAX_BODY,
                    _ => 1 + rng.below(MAX_BODY as u64) as usize,
                };
                Op::Junk(len, rng.next_u64())
            }
            10 if rng.below(2) == 0 => Op::Rotate,
            11..=14 => Op::Drain,
            15 | 16 if !w.entries.is_empty() => {
                Op::Admit(rng.below(w.entries.len() as u64) as usize)
            }
            17 => Op::Advance(rng.below(120_000_001) as i64),
            // An undo rewinds `MAIN`, so an intake forked before it would
            // carry the undone rows back as its own: its review shows them.
            18 | 19 if !w.payments.is_empty() && open == 0 => Op::Undo,
            20 | 21 if !w.undone.is_empty() => Op::Retry(rng.below(w.undone.len() as u64) as usize),
            22 if rng.below(3) == 0 => Op::Fork,
            23..=25 => {
                let (first, last) = LEDGER_INVOICES.into_inner();
                Op::Ledger(first + rng.below(last - first + 1), 1 + rng.below(12))
            }
            26 if open > 0 => Op::Land(rng.below(open) as usize),
            27 if open > 0 && rng.below(2) == 0 => Op::Reject(rng.below(open) as usize),
            28 if rng.below(2) == 0 => Op::Crash,
            _ => continue,
        };
    }
}

fn simulate(seed: u64, steps: usize, trace: &mut Trace) -> super::coverage::Coverage {
    let mut rng = Rng::new(seed);
    let mut w = World::create();
    let mut ordered = 0;
    for step in 0..steps {
        let op = draw(&mut rng, &w, &mut ordered);
        trace.op(step, op);
        if let Op::Crash = op {
            w = w.crash();
            w.coverage.note("home crashed and reopened");
        } else {
            apply(&mut w, op, &mut rng);
        }
        trace.note(format!(
            "now {}, generation {}, entries {}, payments {:?}",
            w.now(),
            w.generation,
            w.entries.len(),
            w.payments
        ));
        check(&mut w);
    }
    w.coverage
}

fn apply(w: &mut World, op: Op, rng: &mut Rng) {
    match op {
        Op::Deliver(invoice, seq, copies, skew, back) => {
            let answers: Vec<_> = (0..copies)
                .map(|_| deliver(w, invoice, seq, skew, back))
                .collect();
            if copies == 10 && answers.iter().filter(|a| **a == Some(true)).count() <= 1 {
                w.coverage.note("ten copies appended once");
            }
            if back == 1 && answers.iter().any(Option::is_some) {
                w.coverage.note("accepted under the previous secret");
            }
        }
        Op::Ordered(invoice, base, drain_each) => {
            for seq in [5, 3, 4, 6, 2] {
                deliver(w, invoice, base + seq, 0, 0);
                if drain_each {
                    drain(w);
                }
            }
            drain(w);
            let landed: Vec<_> = w
                .payments
                .iter()
                .filter(|(i, s)| *i == invoice && *s > base && *s <= base + 6)
                .map(|(_, s)| s - base)
                .collect();
            assert_eq!(landed, [5, 6], "5,3,4,6,2 above {base} landed {landed:?}");
            w.coverage.note("5,3,4,6,2 landed in sequence order");
        }
        Op::Tamper(invoice, seq, part, at) => tamper(w, invoice, seq, part, at),
        Op::Replay(invoice, seq, skew) => {
            if deliver(w, invoice, seq, skew, 0).is_none() {
                w.coverage.note(if skew < 0 {
                    "replay refused: too old"
                } else {
                    "replay refused: from the future"
                });
            }
        }
        Op::Oversize => {
            let body = vec![7; MAX_BODY + 1];
            let seconds = w.now().div_euclid(1_000_000);
            let sent = headers(
                "big",
                seconds,
                &tag(&secret(w.generation), "big", seconds, &body),
            );
            let refused = w.mount.receive(&sent, &body);
            assert!(matches!(refused, Err(Error::BodyTooLarge)), "{refused:?}");
            w.coverage.note("body one byte past the limit refused");
        }
        Op::Junk(len, fill) => junk(w, len, fill, rng),
        Op::Rotate => w.rotate(),
        Op::Drain => drain(w),
        Op::Admit(i) => {
            let (was, waits) = (w.entries[i].expect, waits(w, i));
            let expect = settle(w, i);
            let key = w.entries[i].key;
            let status = match w.entries[i].staged {
                true => w.ledger.admit(key),
                false => w.mount.admit(key),
            };
            if waits {
                assert!(matches!(status, Err(Error::StagingFull)), "{status:?}");
                return;
            }
            let status = status.expect("an admission");
            assert!(
                stands(&status, expect),
                "entry {i}: {status:?}, not {expect:?}"
            );
            observe(w);
            if was == Expect::Accepted {
                w.coverage.note("admitted ahead of the worker");
            }
        }
        Op::Advance(by) => {
            w.clock
                .advance(std::time::Duration::from_micros(by as u64))
                .expect("a tick");
        }
        Op::Undo => undo(w),
        Op::Retry(i) => {
            let (invoice, seq) = *w.undone.iter().nth(i).expect("an undone payment");
            if LEDGER_INVOICES.contains(&invoice) {
                assert!(ledger(w, invoice, seq).is_none(), "a ledger retry appended");
            } else {
                assert_eq!(deliver(w, invoice, seq, 0, 0), Some(false), "a retry");
            }
            drain(w);
            assert!(
                !w.read_payments().contains(&(invoice, seq)),
                "a retry relanded"
            );
            w.coverage.note("undone payment's retry deduplicated");
        }
        Op::Fork => fork(w),
        Op::Ledger(invoice, seq) => drop(ledger(w, invoice, seq)),
        Op::Land(i) => {
            let intake = w.intakes()[i];
            let lead = w.home.session(w.people.lead).expect("a session");
            let none = Resolutions::new();
            let intakes = w.ingress.intakes();
            intakes
                .land(INTAKE, &lead, (intake, &none), None)
                .expect("a landing");
            let e = close(w, intake);
            w.payments.insert(e.expect("a ledger payment"));
            w.coverage.note("intake landed");
            unblock(w);
        }
        Op::Reject(i) => {
            let intake = w.intakes()[i];
            let lead = w.home.session(w.people.lead).expect("a session");
            let intakes = w.ingress.intakes();
            intakes.reject(INTAKE, &lead, intake).expect("a rejection");
            close(w, intake);
            w.coverage.note("intake rejected");
            unblock(w);
        }
        Op::Crash => unreachable!("the simulator crashes the world it owns"),
    }
}

/// The ledger sends one delivery, appended once per event id: the entry
/// it appended, or `None` for a duplicate.
fn ledger(w: &mut World, invoice: u64, seq: u64) -> Option<usize> {
    let id = format!("l{invoice}s{seq}");
    let body = paid(invoice, seq);
    let seconds = w.now().div_euclid(1_000_000);
    let sent = headers(&id, seconds, &tag(LEDGER_SECRET, &id, seconds, &body));
    let receipt = w.ledger.receive(&sent, &body).expect("a ledger delivery");
    if let Some(&i) = w.ids.get(&id) {
        assert_eq!(receipt.status, InboxStatus::Deduplicated, "{id} again");
        assert_eq!(receipt.key, w.entries[i].key, "{id}'s key");
        return None;
    }
    assert_eq!(receipt.status, InboxStatus::Accepted, "{id}");
    append(w, id, Some((invoice, seq)), receipt.key);
    let last = w.entries.last_mut().expect("the entry");
    last.staged = true;
    Some(w.entries.len() - 1)
}

/// Marks `intake` closed; the payment its entry quarantined.
fn close(w: &mut World, intake: BranchId) -> Option<(u64, u64)> {
    let e = w.entries.iter_mut().find(|e| e.intake == Some(intake));
    let e = e.expect("the intake's entry");
    e.closed = true;
    e.paid
}

/// Whether ledger entry `i`, still accepted, waits for a slot.
fn waits(w: &World, i: usize) -> bool {
    let e = &w.entries[i];
    e.staged && e.expect == Expect::Accepted && w.full()
}

/// Admits every waiting ledger delivery, in append order, while a slot is
/// free: the worker retries them in its own time, and this is that time.
fn unblock(w: &mut World) {
    for i in 0..w.entries.len() {
        if !w.entries[i].staged || w.entries[i].expect != Expect::Accepted || w.full() {
            continue;
        }
        let expect = settle(w, i);
        let status = w.ledger.admit(w.entries[i].key).expect("an admission");
        assert!(
            stands(&status, expect),
            "entry {i}: {status:?}, not {expect:?}"
        );
        observe(w);
        w.coverage
            .note("waiting delivery admitted once a slot freed");
    }
}

/// Reads the intake each newly quarantined ledger entry names.
fn observe(w: &mut World) {
    for i in 0..w.entries.len() {
        if w.entries[i].expect != Expect::Quarantined || w.entries[i].intake.is_some() {
            continue;
        }
        let status = w.ledger.status(w.entries[i].key).expect("a status");
        let InboxStatus::Quarantined { branch_id } = status else {
            panic!("entry {i}: {status:?}");
        };
        assert!(
            !w.intakes().contains(&branch_id),
            "entry {i} shares an intake"
        );
        w.entries[i].intake = Some(branch_id);
    }
}

/// Sends one delivery and holds its answer to the oracle's: `Some(true)`
/// appended, `Some(false)` deduplicated, `None` refused.
fn deliver(w: &mut World, invoice: u64, seq: u64, skew: i64, back: usize) -> Option<bool> {
    let id = format!("i{invoice}s{seq}");
    let body = paid(invoice, seq);
    let now = w.now();
    let seconds = now.div_euclid(1_000_000) + skew;
    let generation = w.generation - back;
    let sent = headers(&id, seconds, &tag(&secret(generation), &id, seconds, &body));
    let answer = w.mount.receive(&sent, &body);
    let sent_at = seconds * 1_000_000;
    if !(now - WINDOW <= sent_at && sent_at <= now + WINDOW) {
        assert!(
            matches!(answer, Err(Error::DeliveryOutsideWindow)),
            "{id} at {seconds}: {answer:?}"
        );
        return None;
    }
    let receipt =
        answer.unwrap_or_else(|e| panic!("{id} at {seconds}, generation {generation}: {e:?}"));
    if let Some(&i) = w.ids.get(&id) {
        assert_eq!(receipt.status, InboxStatus::Deduplicated, "{id} again");
        assert_eq!(receipt.key, w.entries[i].key, "{id}'s key");
        w.coverage.note("duplicate deduplicated");
        return Some(false);
    }
    assert_eq!(receipt.status, InboxStatus::Accepted, "{id}");
    append(w, id, Some((invoice, seq)), receipt.key);
    Some(true)
}

fn append(w: &mut World, id: String, paid: Option<(u64, u64)>, key: worth_jobs::InboxKey) {
    w.ids.insert(id, w.entries.len());
    w.entries.push(Entry {
        paid,
        key,
        expect: Expect::Accepted,
        staged: false,
        intake: None,
        closed: false,
    });
    w.coverage.note("delivery appended");
}

fn tamper(w: &mut World, invoice: u64, seq: u64, part: u8, at: usize) {
    let id = format!("i{invoice}s{seq}");
    let mut body = paid(invoice, seq);
    let seconds = w.now().div_euclid(1_000_000);
    let mut signature = tag(&secret(w.generation), &id, seconds, &body);
    let (mut sent_id, mut sent_seconds) = (id.clone(), seconds);
    let bit = 1 << (at % 8);
    let situation = match part {
        0 => {
            let len = body.len();
            body[at / 8 % len] ^= bit;
            "tampered body refused"
        }
        1 => {
            let len = signature.len();
            signature[at / 8 % len] ^= bit;
            "tampered signature refused"
        }
        2 => {
            sent_seconds ^= 1;
            "tampered timestamp refused"
        }
        _ => {
            sent_id = format!("{id}{}", (b'a' + (at % 26) as u8) as char);
            "tampered event id refused"
        }
    };
    let sent = headers(&sent_id, sent_seconds, &signature);
    let refused = w.mount.receive(&sent, &body);
    assert!(
        matches!(refused, Err(Error::WebhookRefused)),
        "{situation}: {refused:?}"
    );
    w.coverage.note(situation);
    // The refusal burned nothing: the genuine delivery still appends.
    deliver(w, invoice, seq, 0, 0);
}

fn junk(w: &mut World, len: usize, fill: u64, rng: &mut Rng) {
    w.junk += 1;
    let id = format!("junk{}", w.junk);
    let body: Vec<u8> = (0..len)
        .map(|i| (fill >> (i % 8 * 8)) as u8 ^ rng.below(256) as u8)
        .collect();
    let seconds = w.now().div_euclid(1_000_000);
    let back = if w.generation > 1 && rng.below(2) == 0 {
        2
    } else {
        0
    };
    let sent = headers(
        &id,
        seconds,
        &tag(&secret(w.generation - back), &id, seconds, &body),
    );
    let answer = w.mount.receive(&sent, &body);
    if back == 2 {
        assert!(matches!(answer, Err(Error::WebhookRefused)), "{answer:?}");
        w.coverage.note("retired secret refused");
        return;
    }
    let receipt = answer.expect("junk appends");
    assert_eq!(receipt.status, InboxStatus::Accepted);
    if len == MAX_BODY {
        w.coverage.note("body at the limit appended");
    }
    append(w, id, None, receipt.key);
}

/// Where entry `i` stands once admitted, as the oracle admits it.
fn settle(w: &mut World, i: usize) -> Expect {
    let entry = &w.entries[i];
    if entry.expect != Expect::Accepted {
        return entry.expect;
    }
    if waits(w, i) {
        w.coverage.note("ledger delivery waits at the cap");
        return Expect::Accepted;
    }
    let staged = entry.staged;
    let expect = match entry.paid {
        None => {
            w.coverage.note("junk rejected as malformed");
            Expect::Malformed
        }
        Some((invoice, seq)) => match w.cursor.get(&invoice) {
            Some(&seen) if seq <= seen => {
                w.coverage.note(match staged {
                    true => "stale ledger delivery superseded",
                    false => "stale delivery superseded",
                });
                Expect::Superseded(seen)
            }
            // The cursor counts a quarantined event seen; `MAIN` holds
            // its payment only once its intake lands.
            _ if staged => {
                w.cursor.insert(invoice, seq);
                w.coverage.note("ledger payment quarantined");
                Expect::Quarantined
            }
            _ => {
                w.cursor.insert(invoice, seq);
                w.payments.insert((invoice, seq));
                w.coverage.note("payment admitted");
                Expect::Admitted
            }
        },
    };
    w.entries[i].expect = expect;
    expect
}

/// The worker admits every appended entry, in append order.
fn drain(w: &mut World) {
    w.worker.drain_due().expect("a drain");
    for i in 0..w.entries.len() {
        settle(w, i);
        observe(w);
    }
}

fn undo(w: &mut World) {
    let before = w.read_payments();
    let undone = w
        .home
        .session(w.people.billing)
        .expect("a session")
        .history()
        .undo();
    let after = w.read_payments();
    assert!(
        after.is_subset(&before),
        "an undo landed {after:?} over {before:?}"
    );
    let taken: Vec<_> = before.difference(&after).copied().collect();
    assert!(taken.len() <= 1, "one undo took back {taken:?}");
    if undone.is_err() {
        assert!(taken.is_empty(), "a refused undo took back {taken:?}");
    }
    for payment in taken {
        // The newest change on `MAIN`'s line may be a landed intake's.
        if LEDGER_INVOICES.contains(&payment.0) {
            w.coverage.note("undo took a landed ledger payment back");
        }
        w.payments.remove(&payment);
        w.undone.insert(payment);
        w.coverage.note("undo took a payment back");
    }
}

/// An environment fork holding the production signing key sends nothing.
fn fork(w: &mut World) {
    let (forked, _) = w
        .home
        .environment_fork(RamMedia::new(&RamDisk::new()), config(FORK, &w.clock))
        .expect("a fork");
    assert_eq!(
        forked.effects().effect_posture().expect("a posture"),
        EffectPosture::Inert
    );
    let ingress = WorthWebhookIngress::open(forked.clone()).expect("an ingress");
    let key = HybridSigningKey::create(&w.kms, binding(&w.scope, "outbound"))
        .expect("a key")
        .0;
    let (posted, sent) = mpsc::channel();
    let notices = OutboundWebhooks::new(&ingress, OutboundSigner::new(key));
    let mut worker = notices
        .serve::<Notice>(forked.worker(), move |signed| {
            posted.send(signed).ok();
            Ok(DriverOutcome::Accepted)
        })
        .build()
        .expect("a worker");
    let billing = w.people.billing;
    forked
        .session(billing)
        .expect("a session")
        .try_act::<Notify, _, Error>(Run::Fresh, billing, None, |d| {
            Ok(d.send(&Notice { order: 1 })?)
        })
        .expect("a notice")
        .executed()
        .expect("executed");
    worker.drain_due().expect("a drain");
    assert!(sent.try_recv().is_err(), "an inert fork posted a notice");
    w.coverage.note("fork sent no notice");
}

fn stands(status: &InboxStatus, expect: Expect) -> bool {
    match expect {
        Expect::Accepted => *status == InboxStatus::Accepted,
        Expect::Admitted => matches!(status, InboxStatus::Admitted { .. }),
        Expect::Quarantined => matches!(status, InboxStatus::Quarantined { .. }),
        Expect::Superseded(seen) => *status == InboxStatus::Superseded { seen_seq: seen },
        Expect::Malformed => {
            *status
                == InboxStatus::Rejected {
                    reason: RejectReason::Malformed,
                }
        }
    }
}

fn check(w: &mut World) {
    assert_eq!(w.read_payments(), w.payments, "the payments on MAIN");
    let open = w
        .ingress
        .intakes()
        .open_intakes(INTAKE)
        .expect("the intakes");
    let mut open: Vec<_> = open.into_iter().map(|(_, branch)| branch).collect();
    open.sort();
    assert_eq!(open, w.intakes(), "the open intakes");
    for e in w.entries.iter().filter(|e| !e.closed) {
        let Some(intake) = e.intake else { continue };
        // An intake forked after a landing holds that landed payment too.
        let on = w.payments_on(intake).into_iter();
        let landed = |p: &(u64, u64)| w.payments.contains(p) || w.undone.contains(p);
        let ledger = on.filter(|p| LEDGER_INVOICES.contains(&p.0) && !landed(p));
        let ledger: Vec<_> = ledger.collect();
        assert_eq!(ledger, [e.paid.expect("a payment")], "intake {intake:?}");
    }
    for (i, entry) in w.entries.iter().enumerate() {
        let status = w.mount.status(entry.key).expect("a status");
        assert!(
            stands(&status, entry.expect),
            "entry {i}: {status:?}, not {:?}",
            entry.expect
        );
    }
}
