//! A deadline an action requires through its draft is judged when the
//! draft requires it and again when the commit, or its preview, seals.

use worth_query_host::Draft;
use worth_query_ops::OpsDraftAdvancedExt;

use super::super::fixture::org::Organize;
use super::{changed, office, organize, staff, text, Duration, Employee, Error, Office, Org};
use super::{Timestamp, TTL};

const MICRO: Duration = Duration::from_micros(1);

/// Places principal `name` after requiring each of `within` from the
/// draft's clock, then lets the clock run on by `stall` before the seal.
fn place_within<'o>(
    o: &'o Office,
    name: &str,
    within: &[Duration],
    stall: Duration,
) -> impl FnMut(&mut Draft<'_, Org, Organize>) -> Result<(), Error> + 'o {
    let who = staff(&o.home, name, &[]);
    let within = within.to_vec();
    move |w| {
        let now = w.now()?;
        assert_eq!(now, o.home.clock()?, "the draft reads the home's clock");
        for after in &within {
            w.require(worth_query_host::Precondition::Before(
                now.checked_add_elapsed(*after)?,
            ))?;
        }
        o.time.advance(stall)?;
        w.place_principal(who, Employee { name: text("w") })?;
        Ok(())
    }
}

#[test]
fn a_deadline_already_passed_refuses_before_the_draft_writes() {
    let o = office();
    let who = staff(&o.home, "late", &[]);
    let head = o.admin.branch_head().unwrap();
    let now = o.home.clock().unwrap();
    changed(organize(&o.admin, |w| {
        // A deadline bounds `[start, deadline)`: it has passed at itself.
        for past in [now, Timestamp::from_unix_micros(0)] {
            let refused = w.require(worth_query_host::Precondition::Before(past));
            assert!(
                matches!(refused, Err(ref e) if e.code() == "REL_LEASE_CHANGED"),
                "refused within the attempt, not at the seal: {}",
                refused.as_ref().err().unwrap()
            );
        }
        w.require(worth_query_host::Precondition::Before(now))?;
        w.place_principal(who, Employee { name: text("late") })
    }));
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
    let subject = o.admin.principal();
    let mut previewed = place_within(&o, "previewed", &[TTL], TTL);
    changed(o.admin.preview(
        worth_query_host::Run::fresh(subject, Organize {}),
        |w, _| previewed(w),
        |(), _| -> Result<(), Error> { unreachable!("a refused preview is never inspected") },
    ));
    // The same preview sealed in time settles, and still lands nothing.
    let mut in_time = place_within(&o, "in-time", &[TTL], TTL - MICRO);
    let settled = o.admin.preview(
        worth_query_host::Run::fresh(subject, Organize {}),
        |w, _| (in_time)(w),
        |(), _| Ok(()),
    );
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
