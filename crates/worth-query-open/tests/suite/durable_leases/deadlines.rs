//! A deadline an action requires through its draft is judged when the
//! draft requires it and again when the commit, or its preview, seals.

use super::super::fixture::org::{OrgOp, Organize};
use super::{changed, office, organize, staff, text, Duration, Error, Office, TTL};

const MICRO: Duration = Duration::from_micros(1);

/// Builds an `Organize` input placing principal `name` after requiring each
/// of `within` from the draft's clock, then advancing the clock by `stall`.
fn place_within(o: &Office, name: &str, within: &[Duration], stall: Duration) -> Organize {
    let who = staff(&o.home, name, &[]);
    *o.hooks.clock_advance.lock().unwrap() = Some((o.time.clone(), stall));
    Organize::ops(vec![
        OrgOp::RequireBeforeWithin {
            within_micros: within.iter().map(|d| d.as_micros() as u64).collect(),
        },
        OrgOp::AdvanceHookClock,
        OrgOp::PlaceEmployee {
            scope: None,
            who_bytes: who.to_le_bytes(),
            name: text("w"),
        },
    ])
}

#[test]
fn a_deadline_already_passed_refuses_before_the_draft_writes() {
    let o = office();
    let who = staff(&o.home, "late", &[]);
    let head = o.admin.branch_head().unwrap();
    let now = o.home.clock().unwrap();
    changed(organize(
        &o.admin,
        Organize::ops(vec![
            OrgOp::CheckPastDeadlines {
                now_micros: now.unix_micros(),
            },
            OrgOp::PlaceEmployee {
                scope: None,
                who_bytes: who.to_le_bytes(),
                name: text("late"),
            },
        ]),
    ));
    assert_eq!(o.admin.branch_head().unwrap(), head, "nothing landed");
}

#[test]
fn a_deadline_still_ahead_at_the_seal_lets_the_commit_land() {
    let o = office();
    let head = o.admin.branch_head().unwrap();
    organize(&o.admin, place_within(&o, "on-time", &[TTL], TTL - MICRO)).unwrap();
    assert_ne!(o.admin.branch_head().unwrap(), head);
}

#[test]
fn a_deadline_passing_before_the_seal_refuses_the_commit_and_its_preview() {
    let o = office();
    let head = o.admin.branch_head().unwrap();
    changed(organize(&o.admin, place_within(&o, "stalled", &[TTL], TTL)));
    assert_eq!(o.admin.branch_head().unwrap(), head, "nothing landed");
    let preview = |name, stall| {
        let who = staff(&o.home, name, &[]);
        *o.hooks.clock_advance.lock().unwrap() = Some((o.time.clone(), stall));
        super::super::fixture::org::PlaceBefore {
            who_bytes: who.to_le_bytes(),
            within_micros: TTL.as_micros() as u64,
        }
    };
    changed(o.admin.with(preview("previewed", TTL)).and_then(|staged| {
        staged.into_inspected(|_, _| -> Result<(), Error> {
            unreachable!("a refused preview is never inspected")
        })
    }));
    // The same preview sealed in time settles, and still lands nothing.
    let settled = o
        .admin
        .with(preview("in-time", TTL - MICRO))
        .and_then(|staged| staged.into_inspected(|_, _| Ok(())));
    assert!(settled.is_ok(), "{settled:?}");
    assert_eq!(o.admin.branch_head().unwrap(), head, "nothing landed");
}

#[test]
fn the_earliest_deadline_required_binds_the_seal() {
    let o = office();
    let head = o.admin.branch_head().unwrap();
    for (name, within) in [
        ("early-late", [TTL, TTL * 2]),
        ("late-early", [TTL * 2, TTL]),
    ] {
        changed(organize(&o.admin, place_within(&o, name, &within, TTL)));
        assert_eq!(o.admin.branch_head().unwrap(), head, "nothing landed");
    }
    for (name, within) in [
        ("early-late-ok", [TTL, TTL * 2]),
        ("late-early-ok", [TTL * 2, TTL]),
    ] {
        organize(&o.admin, place_within(&o, name, &within, TTL - MICRO)).unwrap();
    }
    assert_ne!(o.admin.branch_head().unwrap(), head);
}
