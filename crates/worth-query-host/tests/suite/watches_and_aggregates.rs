//! Watched queries and live aggregates: a debounced watch coalesces a
//! burst of commits into one evaluation on the home's clock, a watch and
//! an aggregate each answer only what their principal observes and move
//! when its authority does, a closed watch refuses, and an aggregate
//! refresh re-reduces one tree path per changed row.

use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::EntityRef;
use worth_query_host::{
    Ability, Acted, Error, Grant, GrantTarget, Home, ManualClock, QueryWatch, RamDisk, RamMedia,
    Rights, Run, Session, TickSpan, WatchDelivery, WatchPolicy,
};

use super::fixture::{
    clock, grant, open_on, part, principal, Cad, Edit, Part, PartsByName, EDITOR, SCOPE, VIEWER,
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

/// The rows a delivery carried; `None` when it carried no page.
fn delivered(watch: &mut QueryWatch<Cad, PartsByName>) -> Option<usize> {
    match watch.poll().unwrap() {
        WatchDelivery::Changed(page) => Some(page.rows().len()),
        WatchDelivery::Pending { .. } | WatchDelivery::Quiet => None,
    }
}

fn span(micros: u64) -> TickSpan {
    TickSpan::new(micros).unwrap()
}

#[test]
fn a_debounced_watch_coalesces_a_burst_of_commits_into_one_evaluation() {
    let (clock, _home, editor) = clocked();
    insert(&editor, "a", 1);
    let mut watch = editor
        .watch_query(PartsByName, WatchPolicy::debounce(span(1_000_000)))
        .unwrap();
    assert_eq!(
        delivered(&mut watch),
        Some(1),
        "the first poll delivers the current page"
    );
    clock.advance(Duration::from_secs(2)).unwrap();
    assert_eq!(
        delivered(&mut watch),
        None,
        "an unchanged result is never redelivered"
    );
    let before = watch.evaluations();
    for i in 0..5 {
        insert(&editor, &format!("b{i}"), 2);
        clock.advance(Duration::from_millis(100)).unwrap();
        assert!(
            matches!(watch.poll().unwrap(), WatchDelivery::Pending { .. }),
            "commit {i} restarts the quiet wait"
        );
    }
    assert_eq!(
        watch.evaluations(),
        before,
        "nothing evaluates inside the burst"
    );
    clock.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(
        delivered(&mut watch),
        Some(2),
        "the page holds the first two parts by name"
    );
    assert_eq!(
        watch.evaluations(),
        before + 1,
        "five commits, one evaluation"
    );
    assert!(matches!(watch.poll().unwrap(), WatchDelivery::Quiet));
}

#[test]
fn an_immediate_watch_follows_only_what_its_principal_observes() {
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
    let mut watch = reader
        .watch_query(PartsByName, WatchPolicy::immediate())
        .unwrap();
    assert_eq!(delivered(&mut watch), Some(0));
    let evaluations = watch.evaluations();
    insert(&editor, "hidden", 1);
    assert!(
        matches!(watch.poll().unwrap(), WatchDelivery::Quiet),
        "a hidden insert is no change"
    );
    assert_eq!(watch.evaluations(), evaluations, "and costs no evaluation");
    // Lifting the denial moves the reader's authority: the watch follows.
    governance
        .revoke(
            GrantTarget::Scope(SCOPE),
            governance.grant_id(b"reader denied rows"),
        )
        .unwrap();
    assert_eq!(delivered(&mut watch), Some(1));
    governance.grant(&deny()).unwrap();
    assert_eq!(
        delivered(&mut watch),
        Some(0),
        "a denial withdraws the row at once"
    );
}

#[test]
fn a_closed_watch_refuses_and_a_closing_home_stops_every_watch() {
    let (_clock, home, editor) = clocked();
    let mut closed = editor
        .watch_query(PartsByName, WatchPolicy::debounce(span(1_000)))
        .unwrap();
    insert(&editor, "a", 1);
    closed.close();
    let refusal = closed.poll().err().unwrap();
    assert!(matches!(refusal, Error::WatchClosed), "{refusal}");
    assert_eq!(refusal.spec().code, "HOST_WATCH_CLOSED");
    let mut open = editor
        .watch_query(PartsByName, WatchPolicy::immediate())
        .unwrap();
    assert!(
        home.close().is_err(),
        "the live session holds the home open"
    );
    let fenced = open.poll().err().unwrap();
    assert_eq!(fenced.spec().code, "REL_HOME_CLOSED");
}

#[test]
fn an_aggregate_refresh_re_reduces_one_tree_path_per_changed_row() {
    let (_clock, _home, editor) = clocked();
    let (ids, _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            (0..1024)
                .map(|i| w.insert(part(&format!("p{i}"), i, 1)))
                .collect::<Result<Vec<_>, _>>()
        })
        .and_then(Acted::executed)
        .unwrap();
    let mut live = editor.aggregate(Part::X).unwrap();
    let value = live.value();
    assert_eq!(
        (value.count, value.sum, value.min, value.max),
        (1024, 1023 * 512, Some(0), Some(1023))
    );
    let built = live.last_refresh_work();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(ids[7], Part::X, 5000)
        })
        .and_then(Acted::executed)
        .unwrap();
    let value = live.refresh().unwrap();
    assert_eq!((value.sum, value.max), (1023 * 512 - 7 + 5000, Some(5000)));
    let edit = live.last_refresh_work();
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
    assert_eq!(live.refresh().unwrap().count, 1023);
    assert_eq!(
        live.refresh().unwrap().count,
        1023,
        "an idle refresh changes nothing"
    );
    assert_eq!(live.last_refresh_work(), 0);
}

#[test]
fn an_aggregate_reduces_only_the_fields_its_principal_observes() {
    let (_clock, home, editor) = clocked();
    for i in 0..10 {
        insert(&editor, &format!("p{i}"), i);
    }
    // Cost is sensitive: a plain reader's rows contribute nothing to it.
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    assert_eq!(reader.aggregate(Part::COST).unwrap().value().count, 0);
    assert_eq!(reader.aggregate(Part::X).unwrap().value().count, 10);
    let stranger = home.session(principal(&home, "stranger", &[])).unwrap();
    assert_eq!(
        stranger.aggregate(Part::X).unwrap().value().count,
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
    let mut costs = analyst.aggregate(Part::COST).unwrap();
    assert_eq!(costs.value().sum, 450);
    let governance = home.governance();
    governance
        .revoke(
            GrantTarget::Scope(SCOPE),
            governance.grant_id(b"analyst-sensitive"),
        )
        .unwrap();
    assert_eq!(
        costs.refresh().unwrap().count,
        0,
        "a revocation withdraws every withheld field at once"
    );
}
