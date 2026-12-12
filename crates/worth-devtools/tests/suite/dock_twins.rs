//! Two homes alike but for what the viewer may not see show it the same
//! dock, wake for wake and byte for byte, in the model, JSON and HTML.

use std::num::NonZeroUsize;

use worth_devtools::{DockModel, TransactionTapConfig};
use worth_query_host::{Ability, Acted, GrantTarget, Run, Session, MAIN};

use super::docked::{view, Docked};
use super::fixture::{insert_in, tapped_insert, task, text, Desk, Edit, Task, HIDDEN, PUBLIC};

/// How many entries the tap shows: fewer than one burst of hidden work.
const RING: usize = 4;
const BURST: i64 = 6;

/// What the contractor may see besides the public rows it writes.
#[derive(Clone, Copy, PartialEq)]
enum Reach {
    /// Nothing more: hidden rows change on its own branch.
    Rows,
    /// Its branch's whole journal: what is hidden lands on another branch.
    Journal,
}

/// The contractor's dock, and the owner's session on a branch, `vault`,
/// the contractor may not enter.
fn guarded(reach: Reach) -> (Docked, Session<Desk>) {
    let ring = NonZeroUsize::new(RING).expect("non-zero");
    let config = (TransactionTapConfig::new().with_refusals()).with_capacity(ring);
    let docked = Docked::new(config);
    let who = docked.contractor.principal();
    let vault = docked.owner.branches().create("vault").expect("creates");
    let governance = docked.home.governance();
    let target = GrantTarget::Branch(vault);
    for grant in governance.list_grants(target).expect("lists grants") {
        if grant.subject() == who {
            governance.revoke(target, grant.id()).expect("revokes");
        }
    }
    let writes: &[Ability] = &[Ability::Read, Ability::Write];
    let on_public = (writes, GrantTarget::Scope(PUBLIC));
    docked.grant("contractor@public", who, on_public, |grant| grant);
    let rights: &[Ability] = match reach {
        Reach::Rows => &[Ability::Enter, Ability::Commit],
        Reach::Journal => &[Ability::Enter, Ability::Commit, Ability::Read],
    };
    let on_main = (rights, GrantTarget::Branch(MAIN));
    docked.grant("contractor@main", who, on_main, |grant| grant);
    let session = (docked.home.session(docked.owner.principal())).expect("a session");
    session.branches().switch(vault).expect("switches");
    (docked, session)
}

/// Commits, refusals and grants of others the contractor may not see.
fn burst(docked: &Docked, vault: &Session<Desk>, reach: Reach) {
    let tap = docked.dock.tap();
    let more = (&[Ability::Write][..], GrantTarget::Scope(PUBLIC));
    docked.grant("owner+", docked.owner.principal(), more, |grant| grant);
    docked.revoke("owner+", more.1);
    for n in 0..BURST {
        tapped_insert(tap, vault, "hidden plan").expect("commits");
        tapped_insert(tap, &docked.owner, "").expect_err("refused");
        if reach == Reach::Rows {
            insert_in(&docked.owner, HIDDEN, "hidden plan", task("hidden plan", n));
        }
    }
}

/// What the contractor's dock showed through a day of two writes and a
/// refusal of its own: its wakes, its model, and its JSON and HTML.
fn day(reach: Reach, hidden: bool) -> Vec<(usize, DockModel, String)> {
    let (mut docked, vault) = guarded(reach);
    let row = insert_in(&docked.owner, PUBLIC, "shared", task("shared", 1));
    let (mut seen, mut holders) = (Vec::new(), Vec::new());
    for title in ["one", "two", ""] {
        docked.dock.refresh(&docked.contractor).expect("refreshes");
        if hidden {
            burst(&docked, &vault, reach);
            let other = (docked.home.session(docked.owner.principal())).expect("opens");
            let held = (other.pin().expect("pins"), other.changes().expect("opens"));
            holders.push(held);
        }
        // A forced read between the bursts shows no bit of them either.
        docked.dock.invalidate();
        docked.dock.refresh(&docked.contractor).expect("refreshes");
        let wrote = (docked.dock.tap()).run(&docked.contractor, title, |session| {
            docked.advance(3);
            if hidden {
                burst(&docked, &vault, reach);
            }
            docked.advance(4);
            let acted = session.act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
                w.set(row, Task::TITLE, text(title))
            });
            acted.and_then(Acted::executed)
        });
        assert_eq!(wrote.is_err(), title.is_empty());
        docked.dock.refresh(&docked.contractor).expect("refreshes");
        seen.push((docked.woken(), docked.dock.model().clone(), docked.shown()));
    }
    let elapsed: Vec<_> = (view(&docked.dock).transactions.iter())
        .map(|tx| tx.elapsed_micros)
        .collect();
    // With the journal, the shared row's own commit comes first.
    let entries: &[_] = match reach {
        Reach::Rows => &[Some(7)],
        Reach::Journal => &[None, Some(7), Some(7), Some(7)],
    };
    assert_eq!(elapsed, entries);
    assert!(!docked.shown().contains("hidden plan"));
    seen
}

#[test]
fn hidden_rows_and_refusals_leave_a_dock_without_the_journal_identical() {
    assert_eq!(day(Reach::Rows, false), day(Reach::Rows, true));
}

#[test]
fn another_branchs_work_leaves_a_dock_with_its_own_branchs_journal_identical() {
    assert_eq!(day(Reach::Journal, false), day(Reach::Journal, true));
}
