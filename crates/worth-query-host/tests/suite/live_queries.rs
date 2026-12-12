//! Live queries: a debounced one coalesces a burst of commits into one
//! evaluation on the home's clock, a page and a fold each answer only what
//! their principal observes and move when its authority does, a closed
//! one refuses, and a fold re-reduces one tree path per changed row.

use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::EntityRef;
use worth_query_host::{
    Ability, Acted, Aggregate, Error, Folded, Frame, Grant, GrantTarget, Home, ManualClock, Pace,
    RamDisk, RamMedia, Rights, Run, Session, TickSpan,
};

use super::fixture::{
    clock, grant, open_on, part, principal, Cad, Edit, Held, Part, PartsByName, Seen, EDITOR,
    SCOPE, VIEWER,
};

fn clocked() -> (Arc<ManualClock>, Home<Cad>, Session<Cad>) {
    let clock = clock();
    let config = super::fixture::config_at(clock.clone());
    let home = open_on(RamMedia::new(&RamDisk::new()), config);
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (clock, home, editor)
}

fn insert(session: &Session<Cad>, name: &str, x: i64) -> EntityRef<Part> {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part(name, x, 1))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
}

/// A live page of parts by name under `pace`.
fn live(session: &Session<Cad>, pace: Pace) -> Held<Cad, PartsByName> {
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

fn span(micros: u64) -> TickSpan {
    TickSpan::new(micros).unwrap()
}

#[test]
fn a_debounced_live_query_coalesces_a_burst_of_commits_into_one_evaluation() {
    let (clock, _home, editor) = clocked();
    insert(&editor, "a", 1);
    let mut page = live(&editor, Pace::debounce(span(1_000_000)));
    assert_eq!(
        page.delivered(),
        Some(1),
        "the first poll delivers the current page"
    );
    clock.advance(Duration::from_secs(2)).unwrap();
    assert_eq!(
        page.delivered(),
        None,
        "an unchanged result is never redelivered"
    );
    let before = page.stats().evaluations;
    for i in 0..5 {
        insert(&editor, &format!("b{i}"), 2);
        clock.advance(Duration::from_millis(100)).unwrap();
        assert!(
            page.poll() == Seen::Pending,
            "commit {i} restarts the quiet wait"
        );
    }
    assert_eq!(
        page.stats().evaluations,
        before,
        "nothing evaluates inside the burst"
    );
    clock.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(
        page.delivered(),
        Some(2),
        "the page holds the first two parts by name"
    );
    assert_eq!(
        page.stats().evaluations,
        before + 1,
        "five commits, one evaluation"
    );
    assert_eq!(page.poll(), Seen::Quiet);
}

#[test]
fn an_immediate_live_query_follows_only_what_its_principal_observes() {
    let (_clock, home, editor) = clocked();
    // The reader may read the rows of its scope, but is denied them.
    let governance = home.governance();
    let reader = principal(&home, "reader", VIEWER);
    let deny = || {
        let id = governance.grant_id(b"reader denied rows");
        Grant::deny(id, reader, Rights::of(VIEWER), GrantTarget::Scope(SCOPE))
    };
    governance.grant(&deny()).unwrap();
    let reader = home.session(reader).unwrap();
    let mut page = live(&reader, Pace::immediate());
    assert_eq!(page.delivered(), Some(0));
    let evaluations = page.stats().evaluations;
    insert(&editor, "hidden", 1);
    assert!(page.poll() == Seen::Quiet, "a hidden insert is no change");
    assert_eq!(
        page.stats().evaluations,
        evaluations,
        "and costs no evaluation"
    );
    // Lifting the denial moves the reader's authority: the page follows.
    governance
        .revoke(
            GrantTarget::Scope(SCOPE),
            governance.grant_id(b"reader denied rows"),
        )
        .unwrap();
    assert_eq!(page.delivered(), Some(1));
    governance.grant(&deny()).unwrap();
    assert_eq!(
        page.delivered(),
        Some(0),
        "a denial withdraws the row at once"
    );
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
fn a_fold_re_reduces_one_tree_path_per_changed_row() {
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
    assert!(
        edit > 0 && edit <= 4 * 11,
        "one O(log N) path: {edit} units"
    );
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
    let governance = home.governance();
    governance
        .revoke(
            GrantTarget::Scope(SCOPE),
            governance.grant_id(b"analyst-sensitive"),
        )
        .unwrap();
    assert_eq!(
        refresh(&mut costs).count,
        0,
        "a revocation withdraws every withheld field at once"
    );
}

#[test]
fn a_live_page_and_fold_share_one_ceiling_and_retry_without_serving_partial_results() {
    use worth_query_host::{ExecutionBudget, ExecutionStop};
    for count in 1..=3 {
        let budget = ExecutionBudget::new(Some(3 * count), None);
        let config = super::fixture::config().execution_budget(budget);
        let home = open_on(RamMedia::new(&RamDisk::new()), config);
        let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
        for n in 0..count {
            insert(&editor, &format!("part{n}"), 1);
        }
        let mut page = Held::new(
            editor
                .live(PartsByName, Pace::immediate())
                .unwrap()
                .fold(Part::X),
        );
        page.poll();
        let old = page.folded().unwrap();
        assert_eq!(old.count, count);
        let extra = insert(&editor, "extra", 9);
        for _ in 0..2 {
            let refused = page.try_poll().unwrap_err();
            assert_eq!(refused.stop(), Some(ExecutionStop::BudgetExceeded));
            assert_eq!(page.folded(), Some(old));
        }
        // A fresh handle over the same oversized head must also refuse.
        let mut fresh = Held::new(
            editor
                .live(PartsByName, Pace::immediate())
                .unwrap()
                .fold(Part::X),
        );
        assert_eq!(
            fresh.try_poll().unwrap_err().stop(),
            Some(ExecutionStop::BudgetExceeded)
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
    use worth_query_host::{ChargedBytes, ExecutionBudget, ExecutionStop};
    let budget = ExecutionBudget::new(None, Some(ChargedBytes::ZERO));
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        super::fixture::config().execution_budget(budget),
    );
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let outsider = home
        .session(super::fixture::entrant(&home, "outsider"))
        .unwrap();
    insert(&editor, "visible", 1);
    let mut page = live(&editor, Pace::immediate());
    assert_eq!(
        page.try_poll().unwrap_err().stop(),
        Some(ExecutionStop::BudgetExceeded)
    );
    assert_eq!(live(&outsider, Pace::immediate()).poll(), Seen::Rows(0));
    assert_eq!(
        editor
            .pin()
            .unwrap()
            .query(PartsByName)
            .unwrap()
            .rows()
            .len(),
        1
    );
}
