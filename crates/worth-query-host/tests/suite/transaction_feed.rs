//! The transaction feed tells each subscriber of every landing as it
//! happens, and of nothing that has not landed on its branch yet.

use std::sync::{Arc, Mutex};

use worth_query_host::{
    Acted, Home, Run, Session, Timestamp, TransactionEvent, TransactionKind, TransactionWatch, MAIN,
};

use super::fixture::{editor_home, part, Cad, Edit};

type Told = Arc<Mutex<Vec<TransactionEvent>>>;

fn told(home: &Home<Cad>) -> (TransactionWatch, Told) {
    let told = Told::default();
    let sink = told.clone();
    let watch = (home.diagnostics())
        .on_transaction(move |event| sink.lock().unwrap().push(event.clone()))
        .unwrap();
    (watch, told)
}

fn kinds(told: &Told) -> Vec<TransactionKind> {
    told.lock()
        .unwrap()
        .iter()
        .map(|event| event.kind)
        .collect()
}

fn insert(session: &Session<Cad>, name: &str) {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part(name, 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
}

#[test]
fn each_landing_is_told_before_its_call_returns_until_the_watch_drops() {
    let (home, session) = editor_home();
    let (watch, told) = told(&home);
    insert(&session, "bolt");
    assert_eq!(kinds(&told), [TransactionKind::Action]);
    session.history().undo().unwrap();
    assert_eq!(
        kinds(&told),
        [TransactionKind::Action, TransactionKind::Undo]
    );
    {
        let events = told.lock().unwrap();
        assert_eq!(events[0].actor, Some(session.principal()));
        assert_eq!(events[0].branch, MAIN);
        assert_eq!(events[0].at, Some(Timestamp::from_unix_micros(1_000_000)));
    }
    drop(watch);
    insert(&session, "nut");
    assert_eq!(kinds(&told).len(), 2, "a dropped watch is told nothing");
}

#[test]
fn a_gesture_is_told_once_when_it_is_adopted() {
    let (home, session) = editor_home();
    let (_watch, told) = told(&home);
    let gesture = session.begin_gesture().unwrap();
    for name in ["bolt", "nut"] {
        gesture
            .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
                w.insert(part(name, 1, 1))
            })
            .and_then(Acted::executed)
            .unwrap();
    }
    assert_eq!(kinds(&told), [], "a speculative commit has landed nowhere");
    gesture.adopt().unwrap();
    assert_eq!(kinds(&told), [TransactionKind::GestureAdopt]);
    assert_eq!(told.lock().unwrap()[0].branch, MAIN);
}

#[test]
fn a_sink_may_read_the_home_it_is_told_by() {
    let (home, session) = editor_home();
    let (reader, heads) = (session.principal(), Arc::new(Mutex::new(Vec::new())));
    let (inner, seen) = (home.clone(), heads.clone());
    let _watch = (home.diagnostics())
        .on_transaction(move |event| {
            let head = inner.session(reader).unwrap().pin().unwrap().commit();
            seen.lock().unwrap().push((event.commit, head));
        })
        .unwrap();
    insert(&session, "bolt");
    let head = session.pin().unwrap().commit();
    assert_eq!(*heads.lock().unwrap(), [(Some(head), head)]);
}
