//! What one person may do in a home and in each child restored from its
//! archive, recorded as a trace the restore model replays. The scripts
//! cover a fork behind a ceiling, an emergency denial on it, group and rule
//! denials, rewritten and lifted denials, a step-up spent again, and
//! reports the archive has outgrown.

mod bench;

use bench::{Authority, Bench, Observation, DENY, GLASS, GROUP};

use crate::suite::quint_traces::{itf, same_as_committed};

const STANDING: Authority = Authority {
    active: true,
    member: false,
    rows: [0; 6],
};

/// A fork behind a ceiling, then a narrowed scope, a closed fork and a spent
/// step-up, decided each way. The archive then outgrows what was read.
fn fork_and_step_up() -> Vec<Observation> {
    let mut bench = Bench::new("none");
    let rows = [3, 0, 3, 3 + GLASS, 0, 0];
    bench.commit(Authority { rows, ..STANDING }, false);
    bench.fork(1);
    bench.cut();
    assert!(bench.restore("refuse"));
    // The fork's own rewrite allows only what its ceiling had withheld.
    let rows = [1, 0, 3, 3 + GLASS, 2, 0];
    bench.commit(Authority { rows, ..STANDING }, true);
    bench.inspect();
    assert!(!bench.restore("refuse"));
    assert!(bench.restore("apply"));
    assert!(bench.restore("acknowledge"));
    // As many grants are withdrawn as before, and more from the scope.
    let rows = [0, 1, 3, 3 + GLASS, 2, 0];
    bench.commit(Authority { rows, ..STANDING }, false);
    assert!(!bench.restore("acknowledge"));
    bench.inspect();
    assert!(bench.restore("acknowledge"));
    bench.seen
}

/// An emergency denial closes a fork, and a suspension everything else. A
/// grant on a fork the point lacks says nothing about it.
fn emergency_and_suspension() -> Vec<Observation> {
    let mut bench = Bench::new("none");
    let rows = [3, 0, 3, 0, 0, 0];
    bench.commit(Authority { rows, ..STANDING }, false);
    bench.cut();
    bench.fork(3);
    let closed = [3, 0, 3, 0, 3, 3 + DENY + GLASS];
    bench.commit(
        Authority {
            rows: closed,
            ..STANDING
        },
        false,
    );
    assert!(bench.restore("refuse"));
    let open = [3, 0, 3, 0, 3, 0];
    bench.commit(
        Authority {
            rows: open,
            ..STANDING
        },
        false,
    );
    bench.cut();
    bench.commit(
        Authority {
            rows: closed,
            ..STANDING
        },
        false,
    );
    assert!(!bench.restore("refuse"));
    assert!(bench.restore("apply"));
    bench.commit(
        Authority {
            active: false,
            rows: closed,
            ..STANDING
        },
        false,
    );
    assert!(bench.restore("apply"));
    bench.seen
}

/// A group left where it also denies cannot be applied. Once the point
/// holds no denial of it, leaving it can.
fn group_membership() -> Vec<Observation> {
    let mut bench = Bench::new("none");
    let member = Authority {
        member: true,
        ..STANDING
    };
    let both = [3, 1 + GROUP, 3 + GROUP, 2 + DENY + GROUP, 0, 0];
    bench.commit(
        Authority {
            rows: both,
            ..member
        },
        false,
    );
    bench.cut();
    bench.commit(
        Authority {
            rows: both,
            ..STANDING
        },
        false,
    );
    bench.inspect();
    assert!(!bench.restore("apply"));
    assert!(bench.restore("acknowledge"));
    let allowed = [2, 1 + GROUP, 3 + GROUP, 0, 0, 0];
    bench.commit(
        Authority {
            rows: allowed,
            ..member
        },
        false,
    );
    bench.cut();
    bench.commit(
        Authority {
            rows: allowed,
            ..STANDING
        },
        false,
    );
    assert!(bench.restore("apply"));
    bench.seen
}

/// Denials rewritten, lifted and moved to another subject, beside an allow
/// made later.
fn rewritten_denials() -> Vec<Observation> {
    let mut bench = Bench::new("none");
    let rows = [3, 1 + DENY, 3, 2 + DENY, 0, 0];
    bench.commit(Authority { rows, ..STANDING }, false);
    bench.cut();
    let rows = [3, 2 + DENY, 3, 0, 0, 0];
    bench.commit(Authority { rows, ..STANDING }, false);
    assert!(!bench.restore("refuse"));
    assert!(bench.restore("apply"));
    let rows = [3, 2 + DENY + GROUP, 3, 1, 0, 0];
    bench.commit(Authority { rows, ..STANDING }, false);
    assert!(!bench.restore("apply"));
    bench.seen
}

/// Joining a group the schema's rule withholds from, or leaving one it
/// allows.
fn ruled_membership(rule: &'static str) -> Vec<Observation> {
    let mut bench = Bench::new(rule);
    let rows = [if rule == "allows" { 2 } else { 3 }, 0, 0, 0, 0, 0];
    let [outside, inside] = [false, true].map(|member| Authority {
        member,
        rows,
        ..STANDING
    });
    let (first, last) = if rule == "allows" {
        (inside, outside)
    } else {
        (outside, inside)
    };
    bench.commit(first, false);
    bench.cut();
    bench.commit(last, false);
    assert!(!bench.restore("refuse"));
    assert!(bench.restore("apply"));
    bench.seen
}

#[test]
fn a_child_opens_what_the_restore_model_says_its_decision_returns() {
    let seen = [
        fork_and_step_up(),
        emergency_and_suspension(),
        group_membership(),
        rewritten_denials(),
        ruled_membership("withholds"),
        ruled_membership("allows"),
    ]
    .concat();
    same_as_committed(
        "conformance/restore_revocation.itf.json",
        include_str!("../../../../../proofs/quint/conformance/restore_revocation.itf.json"),
        &itf(&seen),
    );
}
