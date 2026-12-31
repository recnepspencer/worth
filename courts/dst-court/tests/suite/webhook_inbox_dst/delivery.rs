//! Delivery, replay, and observations of the inbox world.
use super::*;

/// The ledger sends one delivery, appended once per event id: the entry
/// it appended, or `None` for a duplicate.
pub(super) fn ledger(w: &mut World, invoice: u64, seq: u64) -> Option<usize> {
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
pub(super) fn close(w: &mut World, intake: BranchId) -> Option<(u64, u64)> {
    let e = w.entries.iter_mut().find(|e| e.intake == Some(intake));
    let e = e.expect("the intake's entry");
    e.closed = true;
    e.paid
}

/// Whether ledger entry `i`, still accepted, waits for a slot.
pub(super) fn waits(w: &World, i: usize) -> bool {
    let e = &w.entries[i];
    e.staged && e.expect == Expect::Accepted && w.full()
}

/// Admits every waiting ledger delivery, in append order, while a slot is
/// free: the worker retries them in its own time, and this is that time.
pub(super) fn unblock(w: &mut World) {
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
pub(super) fn observe(w: &mut World) {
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
pub(super) fn deliver(
    w: &mut World,
    invoice: u64,
    seq: u64,
    skew: i64,
    back: usize,
) -> Option<bool> {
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

pub(super) fn tamper(w: &mut World, invoice: u64, seq: u64, part: u8, at: usize) {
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

pub(super) fn junk(w: &mut World, len: usize, fill: u64, rng: &mut Rng) {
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
pub(super) fn settle(w: &mut World, i: usize) -> Expect {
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
pub(super) fn drain(w: &mut World) {
    w.worker.drain_due().expect("a drain");
    for i in 0..w.entries.len() {
        settle(w, i);
        observe(w);
    }
}

pub(super) fn undo(w: &mut World) {
    let before = w.read_payments();
    let session = w.home.session(w.people.billing).expect("a session");
    let undone = session
        .history()
        .undo(&session.branch_head().expect("observe history head"));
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
pub(super) fn fork(w: &mut World) {
    let (forked, _) = worth_query_ops::OpsHome::new(&w.home)
        .environment_fork(RamMedia::new(&RamDisk::new()), config(FORK, &w.clock))
        .expect("a fork");
    assert_eq!(
        worth_query_ops::OpsHome::new(&forked)
            .effect_posture()
            .expect("a posture"),
        EffectPosture::Inert
    );
    let ingress = WorthWebhookIngress::open(forked.clone()).expect("an ingress");
    let key = HybridSigningKey::create(&w.kms, binding(&w.scope, "outbound"))
        .expect("a key")
        .0;
    let (posted, sent) = mpsc::channel();
    let notices = OutboundWebhooks::new(&ingress, OutboundSigner::new(key));
    let mut worker = notices
        .serve::<Notice>(
            worth_query_ops::HomeWorkerBuilder::new(&forked),
            move |signed| {
                posted.send(signed).ok();
                Ok(DriverOutcome::Accepted)
            },
        )
        .build()
        .expect("a worker");
    let billing = w.people.billing;
    forked
        .session(billing)
        .expect("a session")
        .try_act::<_, _, Error>(Run::fresh(billing, Notify {}), |d, _| {
            Ok(d.send(&Notice { order: 1 })?)
        })
        .expect("a notice")
        .executed()
        .expect("executed");
    worker.drain_due().expect("a drain");
    assert!(sent.try_recv().is_err(), "an inert fork posted a notice");
    w.coverage.note("fork sent no notice");
}

pub(super) fn stands(status: &InboxStatus, expect: Expect) -> bool {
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

pub(super) fn check(w: &mut World) {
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
