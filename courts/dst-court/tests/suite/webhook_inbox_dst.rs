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

mod delivery;
mod world;
use delivery::{
    check, close, deliver, drain, fork, junk, ledger, observe, settle, stands, tamper, unblock,
    undo, waits,
};

use std::sync::mpsc;

use dst_court::{Matrix, Rng, Trace};
use worth_jobs::{
    Error, InboxStatus, OutboundSigner, OutboundWebhooks, RejectReason, WorthWebhookIngress,
};
use worth_query_host::{BranchId, Run};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::{DriverOutcome, EffectPosture};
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
            let intakes = w.ingress.intakes();
            intakes
                .land(
                    INTAKE,
                    &lead,
                    intakes.preview_land(&lead, intake).expect("intake review"),
                    None,
                )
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
