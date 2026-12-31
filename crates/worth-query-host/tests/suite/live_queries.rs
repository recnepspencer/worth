//! Live queries: a debounced one coalesces a burst of commits into one
//! evaluation on the monotonic clock, a page and a fold each answer only what
//! their principal observes and move when its authority does, a closed
//! one refuses, and a fold updates only changed contributions.

use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::{Ability, EntityRef, Rights};
use worth_query_host::{
    Acted, Aggregate, Error, Folded, Frame, Grant, GrantTarget, Home, ManualClock, Pace, RamDisk,
    RamMedia, Run, Session, SnapshotRead, Stop, TickSpan,
};

use super::fixture::{
    clock, grant, open_on, part, principal, Cad, Edit, Held, Part, PartsByName, Seen, EDITOR,
    SCOPE, VIEWER,
};

pub(super) fn clocked() -> (Arc<ManualClock>, Home<Cad>, Session<Cad>) {
    let clock = clock();
    let config = super::fixture::config_at(clock.clone());
    let home = open_on(RamMedia::new(&RamDisk::new()), config);
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (clock, home, editor)
}

pub(super) fn insert(session: &Session<Cad>, name: &str, x: i64) -> EntityRef<Part> {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part(name, x, 1))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
}

/// A live page of parts by name under `pace`.
pub(super) fn live(session: &Session<Cad>, pace: Pace) -> Held<Cad, PartsByName> {
    Held::new(session.live(PartsByName, pace).unwrap())
}

/// A live fold of `field` over every part the session observes, as of its
/// first poll.
fn fold<const F: u16>(
    session: &Session<Cad>,
    field: worth_query_decl::FieldRef<Part, i64, F>,
) -> worth_query_host::Live<Cad, PartsByName, Folded> {
    let mut live = session
        .live(PartsByName, Pace::immediate())
        .unwrap()
        .fold(field);
    live.poll().unwrap();
    live
}

/// The fold as of a poll now.
fn refresh(live: &mut worth_query_host::Live<Cad, PartsByName, Folded>) -> Aggregate {
    live.poll().unwrap();
    live.folded().unwrap()
}

pub(super) fn span(micros: u64) -> TickSpan {
    TickSpan::new(micros).unwrap()
}

#[test]
fn a_debounced_live_query_coalesces_a_burst_of_commits_into_one_evaluation() {
    let (clock, _home, editor) = clocked();
    insert(&editor, "a", 1);
    let mut page = live(&editor, Pace::debounce(span(1_000_000)));
    assert_eq!(page.poll(), Seen::Rows(1));
    clock.advance(Duration::from_secs(2)).unwrap();
    assert_eq!(page.poll(), Seen::Quiet);
    let before = page.stats().evaluations;
    for i in 0..5 {
        insert(&editor, &format!("b{i}"), 2);
        clock.advance(Duration::from_millis(100)).unwrap();
        assert_eq!(page.poll(), Seen::Pending, "commit {i}");
        assert_eq!(page.stats().evaluations, before);
    }
    clock.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(page.poll(), Seen::Rows(2));
    assert_eq!(page.stats().evaluations, before + 1);
    assert_eq!(page.poll(), Seen::Quiet);
}

#[test]
fn an_immediate_live_query_follows_only_what_its_principal_observes() {
    let (_clock, home, editor) = clocked();
    // The reader may read the rows of its scope, but is denied them.
    let reader = principal(&home, "reader", VIEWER);
    let id = worth_query_host::grant_named(b"reader denied rows");
    let scope = GrantTarget::Scope(SCOPE);
    let denial = Grant::deny(id, reader, Rights::of(VIEWER), scope);
    home.govern(|tx| tx.grant(&denial)).unwrap();
    let reader = home.session(reader).unwrap();
    let mut page = live(&reader, Pace::immediate());
    assert_eq!(page.delivered(), Some(0));
    let evaluations = page.stats().evaluations;
    insert(&editor, "hidden", 1);
    assert_eq!(page.poll(), Seen::Quiet);
    assert_eq!(page.stats().evaluations, evaluations);
    home.govern(|tx| tx.revoke(scope, id)).unwrap();
    assert_eq!(page.delivered(), Some(1));
    home.govern(|tx| tx.grant(&denial)).unwrap();
    assert_eq!(page.delivered(), Some(0));
}

#[test]
fn a_closed_live_query_refuses_and_a_closing_home_stops_every_one() {
    let (_clock, home, editor) = clocked();
    let mut closed = live(&editor, Pace::debounce(span(1_000)));
    insert(&editor, "a", 1);
    closed.close();
    let refusal = closed.try_poll().err().unwrap();
    assert!(matches!(refusal, Error::LiveClosed), "{refusal}");
    assert_eq!(refusal.spec().code, "HOST_LIVE_CLOSED");
    let mut open = live(&editor, Pace::immediate());
    assert!(
        home.close().is_err(),
        "the live session holds the home open"
    );
    let fenced = open.try_poll().err().unwrap();
    assert_eq!(fenced.spec().code, "REL_HOME_CLOSED");
}

#[test]
fn a_fold_updates_only_the_changed_contribution() {
    let (_clock, _home, editor) = clocked();
    let (ids, _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            (0..1024)
                .map(|i| w.insert(part(&format!("p{i}"), i, 1)))
                .collect::<Result<Vec<_>, _>>()
        })
        .and_then(Acted::executed)
        .unwrap();
    let mut live = fold(&editor, Part::X);
    let value = live.folded().unwrap();
    assert_eq!(
        (value.count, value.sum, value.min, value.max),
        (1024, 1023 * 512, Some(0), Some(1023))
    );
    let built = live.stats().fold_work;
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(ids[7], Part::X, 5000)
        })
        .and_then(Acted::executed)
        .unwrap();
    let value = refresh(&mut live);
    assert_eq!((value.sum, value.max), (1023 * 512 - 7 + 5000, Some(5000)));
    let edit = live.stats().fold_work;
    assert_eq!(edit, 1);
    assert!(
        edit * 20 < built,
        "an edit costs a sliver of the build: {edit} of {built}"
    );
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.delete(ids[0]))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(refresh(&mut live).count, 1023);
    let evaluations = live.stats().evaluations;
    assert!(
        matches!(live.poll().unwrap(), Frame::Quiet),
        "an idle poll changes nothing"
    );
    assert_eq!(live.stats().evaluations, evaluations, "and folds nothing");
    assert_eq!(live.folded().unwrap().count, 1023);
}

#[test]
fn a_fold_reduces_only_the_fields_its_principal_observes() {
    let (_clock, home, editor) = clocked();
    for i in 0..10 {
        insert(&editor, &format!("p{i}"), i);
    }
    // Cost is sensitive: a plain reader's rows contribute nothing to it.
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    assert_eq!(fold(&reader, Part::COST).folded().unwrap().count, 0);
    assert_eq!(fold(&reader, Part::X).folded().unwrap().count, 10);
    let stranger = home.session(principal(&home, "stranger", &[])).unwrap();
    assert_eq!(
        fold(&stranger, Part::X).folded().unwrap().count,
        0,
        "hidden rows are absent"
    );
    let analyst = principal(&home, "analyst", VIEWER);
    grant(
        &home,
        ("analyst-sensitive", analyst),
        &[Ability::ReadSensitive],
        GrantTarget::Scope(SCOPE),
    );
    let analyst = home.session(analyst).unwrap();
    let mut costs = fold(&analyst, Part::COST);
    assert_eq!(costs.folded().unwrap().sum, 450);
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(SCOPE),
            worth_query_host::grant_named(b"analyst-sensitive"),
        )
    })
    .unwrap();
    assert_eq!(
        refresh(&mut costs).count,
        0,
        "a revocation withdraws every withheld field at once"
    );
}

#[test]
fn a_live_page_and_fold_share_one_ceiling_and_retry_without_serving_partial_results() {
    use worth_query_host::ExecutionStop;
    for count in 1..=3 {
        let budget = super::fixture::budget(3 * count, u64::MAX);
        let clock = clock();
        let config = super::fixture::config_at(clock.clone()).execution(
            worth_query_host::ExecutionProfile {
                queries: Some(budget),
                live_evaluations: Some(budget),
                ..Default::default()
            },
        );
        let home = open_on(RamMedia::new(&RamDisk::new()), config);
        let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
        for n in 0..count {
            insert(&editor, &format!("part{n}"), 1);
        }
        let open = || {
            Held::new(
                editor
                    .live(PartsByName, Pace::immediate())
                    .unwrap()
                    .fold(Part::X),
            )
        };
        let mut page = open();
        page.poll();
        let old = page.folded().unwrap();
        assert_eq!(old.count, count);
        let extra = insert(&editor, "extra", 9);
        for delay in [1_000, 2_000] {
            let refused = page.try_poll().unwrap_err();
            assert_eq!(
                refused.interruption(),
                Some(Stop::Execution(ExecutionStop::BudgetExceeded))
            );
            assert_eq!(page.folded(), Some(old));
            let attempts = page.stats().evaluations;
            clock.advance(Duration::from_micros(delay - 1)).unwrap();
            assert_eq!(page.poll(), Seen::Pending);
            assert_eq!(page.stats().evaluations, attempts);
            clock.advance(Duration::from_micros(1)).unwrap();
        }
        // A fresh handle over the same oversized head must also refuse.
        let mut fresh = open();
        assert_eq!(
            fresh.try_poll().unwrap_err().interruption(),
            Some(Stop::Execution(ExecutionStop::BudgetExceeded))
        );
        assert!(fresh.folded().is_none());
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.delete(extra))
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(page.poll(), Seen::Quiet);
        fresh.poll();
        assert_eq!(fresh.folded(), Some(old));
        assert!(page
            .rows()
            .iter()
            .map(|r| r.entity())
            .eq(fresh.rows().iter().map(|r| r.entity())));
    }
}

#[test]
fn the_projection_byte_budget_charges_visible_candidates_only() {
    use worth_query_host::ExecutionStop;
    // One byte: any visible candidate passes it.
    let budget = super::fixture::budget(u64::MAX, 1);
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        super::fixture::config().execution(worth_query_host::ExecutionProfile {
            queries: Some(budget),
            live_evaluations: Some(budget),
            ..Default::default()
        }),
    );
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let outsider = home
        .session(super::fixture::entrant(&home, "outsider"))
        .unwrap();
    insert(&editor, "visible", 1);
    let mut page = live(&editor, Pace::immediate());
    assert_eq!(
        page.try_poll().unwrap_err().interruption(),
        Some(Stop::Execution(ExecutionStop::BudgetExceeded))
    );
    assert_eq!(live(&outsider, Pace::immediate()).poll(), Seen::Rows(0));
    // An ordinary page spends the same budget.
    let page = |session: &Session<Cad>| session.pin().unwrap().query(PartsByName);
    assert_eq!(
        page(&editor).err().and_then(|error| error.interruption()),
        Some(Stop::Execution(ExecutionStop::BudgetExceeded))
    );
    assert_eq!(page(&outsider).unwrap().rows().len(), 0);
}
mod owed;
mod routing;

#[test]
fn live_sums_clamp_only_after_opposite_values_cancel() {
    let (_clock, _home, editor) = clocked();
    let mut live = fold(&editor, Part::X);
    for values in [
        [i64::MAX, 1, -1],
        [1, -1, i64::MAX],
        [-1, i64::MAX, 1],
        [1, i64::MAX, -1],
    ] {
        let mut ids = Vec::new();
        let mut exact = 0_i128;
        for value in values {
            let id = editor
                .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                    w.insert(Part {
                        x: value,
                        ..part("same", 0, 1)
                    })
                })
                .and_then(Acted::executed)
                .unwrap()
                .0;
            ids.push((id, value));
            exact += i128::from(value);
            assert_eq!(
                refresh(&mut live).sum,
                i64::try_from(exact).unwrap_or(i64::MAX)
            );
        }
        assert_eq!(fold(&editor, Part::X).folded().unwrap().sum, i64::MAX);
        for (id, value) in ids {
            editor
                .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.delete(id))
                .and_then(Acted::executed)
                .unwrap();
            exact -= i128::from(value);
            assert_eq!(
                refresh(&mut live).sum,
                i64::try_from(exact).unwrap_or(i64::MAX)
            );
        }
    }
}

#[test]
fn independent_query_and_live_limits_use_the_configured_retry_window() {
    use worth_query_host::{DeliveryPolicy, ExecutionProfile, ExecutionStop};
    for limit_live in [true, false] {
        let time = clock();
        let tiny = super::fixture::budget(u64::MAX, 1);
        let config = super::fixture::config_at(time.clone())
            .execution(ExecutionProfile {
                queries: (!limit_live).then_some(tiny),
                live_evaluations: limit_live.then_some(tiny),
                ..Default::default()
            })
            .delivery(DeliveryPolicy {
                live_retry_initial: span(7000),
                live_retry_cap: span(9000),
                ..Default::default()
            });
        let home = open_on(RamMedia::new(&RamDisk::new()), config);
        let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
        insert(&editor, "part", 1);
        let query = editor.pin().unwrap().query(PartsByName);
        let mut page = live(&editor, Pace::immediate());
        if limit_live {
            assert!(query.is_ok());
            for delay in [7000, 9000] {
                assert_eq!(
                    page.try_poll().unwrap_err().interruption(),
                    Some(Stop::Execution(ExecutionStop::BudgetExceeded))
                );
                time.advance(Duration::from_micros(delay - 1)).unwrap();
                assert_eq!(page.poll(), Seen::Pending);
                time.advance(Duration::from_micros(1)).unwrap();
            }
            assert_eq!(
                page.try_poll().unwrap_err().interruption(),
                Some(Stop::Execution(ExecutionStop::BudgetExceeded))
            );
        } else {
            assert_eq!(
                query.err().and_then(|e| e.interruption()),
                Some(Stop::Execution(ExecutionStop::BudgetExceeded))
            );
            assert_eq!(page.poll(), Seen::Rows(1));
        }
    }
}
