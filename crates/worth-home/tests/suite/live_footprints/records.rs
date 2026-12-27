//! A home record belongs to no branch and no row, so only an interest that
//! names it hears of it.
use super::*;
use worth_relational::keyed_record_key;

const SPACE: &str = "worth.record.job";

fn write(home: &Home, key: &[u8], fields: Option<Vec<Value>>) {
    home.act(MAIN, |tx| tx.write_program_record(SPACE, key, fields))
        .unwrap();
}

#[test]
fn a_home_record_wakes_only_the_interest_that_names_it_until_it_is_renamed_or_dropped() {
    let (home, node) = world();
    let named = |key: &[u8]| WatchFootprint::new().home_record(keyed_record_key(SPACE, key));
    let first = home.subscribe(MAIN, principal(READER)).unwrap();
    first.narrow(named(b"first")).unwrap();
    let second = first.share().unwrap();
    second.narrow(named(b"second")).unwrap();
    let whole = home.subscribe(MAIN, principal(READER)).unwrap();
    let wakes = [&first, &second, &whole].map(woken);
    let count = || wakes.each_ref().map(|wake| wake.load(Ordering::SeqCst));
    write(&home, b"first", Some(vec![Value::UInt(1)]));
    assert_eq!(count(), [1, 0, 0], "written, and no row changed");
    assert_eq!(told(&first).0.len(), 1);
    home.act(MAIN, |tx| tx.put(node, NOTE, vec![Value::text("row")]))
        .unwrap();
    assert_eq!(count(), [1, 0, 1], "a row change names no record");
    write(&home, b"first", None);
    assert_eq!(count(), [2, 0, 1], "deleted");
    first.narrow(named(b"third")).unwrap();
    assert_eq!(told(&first).0.len(), 1);
    write(&home, b"first", Some(vec![Value::UInt(2)]));
    assert_eq!(count(), [2, 0, 1], "no longer named");
    drop(second);
    write(&home, b"second", Some(vec![Value::UInt(3)]));
    assert_eq!(count(), [2, 0, 1], "nobody names it");
}

#[test]
fn a_reader_that_may_not_enter_its_branch_hears_of_no_record() {
    let home = home();
    let watch = home.subscribe(MAIN, principal(READER)).unwrap();
    watch
        .narrow(WatchFootprint::new().home_record(keyed_record_key(SPACE, b"job")))
        .unwrap();
    let wakes = woken(&watch);
    write(&home, b"job", Some(vec![Value::UInt(1)]));
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    assert_eq!(told(&watch), (Vec::new(), 0));
}

#[test]
fn a_selector_narrows_its_own_table_and_leaves_the_others_whole() {
    let (home, node) = indexed(RebacPolicy::new());
    let page = home.subscribe(MAIN, principal(READER)).unwrap();
    page.narrow(by_label(7).table(OTHER)).unwrap();
    let wakes = woken(&page);
    let judged = home.dispatch_meter().snapshot().judged;
    home.act(MAIN, |tx| tx.put(node, NOTE, vec![Value::Int(1)]))
        .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "outside the selected keys");
    assert_eq!(home.dispatch_meter().snapshot().judged, judged);
    home.act(MAIN, |tx| tx.create(OTHER, 0, SCOPE)).unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert_eq!(told(&page).0.len(), 1);
    home.act(MAIN, |tx| tx.put(node, LABEL, vec![Value::Int(7)]))
        .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 2, "entered the selected keys");
}
