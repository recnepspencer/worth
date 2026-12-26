//! Custody of one provider key across duplicates, undo, redo, a preview and
//! a crash, observed at real provider calls. The fenced provider refuses a
//! closed send that arrives late. The unfenced one closes nothing, so its
//! late confirmation must stop the successor.
mod bench;

use super::{itf, same_as_committed};
use bench::{Bench, Observation};
use worth_home::{DeleteNote, ForkNote};
use worth_relational::{DriverOutcome, DurabilityPolicy, MAIN};

/// A crash leaves the owner's send in the provider's queue. Its closure and
/// withdrawal hand the key to the waiter, and the old send arrives late.
fn crashed_owner() -> Vec<Observation> {
    let mut bench = Bench::new(true);
    let owner = bench.added(1, true);
    bench.crash(owner);
    let waiter = bench.added(1, false);
    bench.asked(owner, "held");
    bench.refused(waiter);
    bench.asked(owner, "closed");
    bench.undo(owner, 0);
    bench.deliver(1);
    bench.completed(waiter, 2);
    bench.redo(owner);
    bench.refused(owner);
    bench.into_seen()
}

/// One undo withdraws the owner and a waiter together. The other waiter
/// inherits the key.
fn withdrawn_pair() -> Vec<Observation> {
    let bench = Bench::new(true);
    let second = bench.added(2, true);
    bench.lost(1);
    bench.refused(second);
    let third = bench.added(1, false);
    bench.refused(third);
    bench.asked(1, "closed");
    bench.undo(1, second);
    bench.completed(third, 2);
    bench.into_seen()
}

/// Two unanswered questions park the row. An owner resumes it, and only a
/// closed generation is ever sent again. A preview never sends at all.
fn resumed_question() -> Vec<Observation> {
    let bench = Bench::new(true);
    let owner = bench.added(1, true);
    let branch = bench
        .home()
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let preview = bench.enqueue(branch, 1, false);
    bench.observe("preview", preview, 0, 0);
    bench.lost(owner);
    bench.refused_at_once(preview);
    bench
        .home()
        .delete_branch(branch, None, DeleteNote::None)
        .unwrap();
    bench.observe("delete", 0, 0, 0);
    bench.asked(owner, "held");
    // The two live answers neither spend nor replenish the last question.
    bench.asked(owner, "live");
    bench.asked(owner, "live");
    bench.asked(owner, "exhausted");
    bench.home().resume_probe(bench.id(owner), 1).unwrap();
    bench.observe("resume", owner, 0, 0);
    bench.asked(owner, "closed");
    bench.sent(owner, || {
        bench.deliver(2);
        DriverOutcome::Uncertain
    });
    bench.observe("unknown", owner, 0, 0);
    bench.asked(owner, "confirmed");
    bench.into_seen()
}

/// The provider never closed the first send. Its confirmation arrives while
/// the successor's own call is running, and that call's reply must not put
/// the disputed operation back to work.
fn false_closure() -> Vec<Observation> {
    let bench = Bench::new(false);
    let owner = bench.added(1, true);
    let waiter = bench.added(1, false);
    bench.lost(owner);
    bench.refused(waiter);
    bench.deliver(1);
    bench.asked(owner, "closed");
    bench.undo(owner, 0);
    bench.sent(waiter, || {
        bench.confirmed_late(owner);
        DriverOutcome::Uncertain
    });
    bench.observe("unknown", waiter, 0, 0);
    assert_eq!(bench.home().next_due().unwrap(), None);
    bench.refused(waiter);
    let third = bench.added(1, false);
    bench.refused(third);
    bench.into_seen()
}

/// A redo brings the withdrawn owner back to wait behind its successor. Its
/// late confirmation still parks them both.
fn returned_owner() -> Vec<Observation> {
    let bench = Bench::new(false);
    let owner = bench.added(1, true);
    let waiter = bench.added(1, false);
    bench.lost(owner);
    bench.refused(waiter);
    bench.deliver(1);
    bench.asked(owner, "closed");
    bench.undo(owner, 0);
    bench.lost(waiter);
    bench.redo(owner);
    bench.refused_at_once(owner);
    bench.confirmed_late(owner);
    assert_eq!(bench.home().next_due().unwrap(), None);
    bench.refused(waiter);
    bench.into_seen()
}

#[test]
fn one_key_keeps_one_owner_through_crash_undo_redo_preview_and_false_closure() {
    let seen = [
        crashed_owner(),
        withdrawn_pair(),
        resumed_question(),
        false_closure(),
        returned_owner(),
    ]
    .concat();
    same_as_committed(
        "conformance/effect_ownership.itf.json",
        include_str!("../../../../../proofs/quint/conformance/effect_ownership.itf.json"),
        &itf(&seen),
    );
}
