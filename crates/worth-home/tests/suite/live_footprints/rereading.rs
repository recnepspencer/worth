//! A subscription on a dirty signal re-reads the head itself: it is woken
//! exactly when a retained window would wake it, and told no changes.
use super::*;
use worth_home::Polled;
use worth_signal::DirtySignal;

fn counted() -> (DirtySignal, Arc<AtomicUsize>) {
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    let signal = DirtySignal::new(move || {
        seen.fetch_add(1, Ordering::SeqCst);
    });
    (signal, count)
}

#[test]
fn a_signalled_subscription_wakes_when_a_windowed_one_does_and_retains_nothing() {
    let (home, node) = world();
    let (windowed, window_wakes) = watching(&home, READER, NOTE);
    let (opened, opened_wakes) = counted();
    let (shared, shared_wakes) = counted();
    let first = home.subscribe(MAIN, principal(READER)).unwrap();
    let second = first.share().unwrap();
    first.reread_on(opened.clone()).unwrap();
    second.reread_on(shared.clone()).unwrap();
    for page in [&first, &second] {
        page.narrow(WatchFootprint::new().with(NODE, NOTE)).unwrap();
    }
    let wakes = || {
        let all = [&window_wakes, &opened_wakes, &shared_wakes];
        all.map(|count| count.load(Ordering::SeqCst))
    };
    let edit = |aspect, values: Vec<Value>| {
        home.act(MAIN, |tx| tx.put(node, aspect, values.clone()))
            .unwrap()
    };
    // Nothing was read yet, so each starts dirty without a wake.
    assert!(opened.take() && shared.take());
    edit(LABEL, vec![Value::text("unwatched"), Value::Int(4)]);
    assert_eq!(wakes(), [0; 3]);
    assert!(!opened.take() && !shared.take());
    // Publications between two polls owe one wake.
    edit(NOTE, vec![Value::text("one")]);
    edit(NOTE, vec![Value::text("two")]);
    assert_eq!(wakes(), [1; 3]);
    assert!(opened.take() && shared.take());
    assert_eq!(windowed.poll().unwrap().changes.len(), 2);
    assert_eq!(first.poll().unwrap(), Polled::default());
    // One query's poll rearms no other's.
    edit(NOTE, vec![Value::text("three")]);
    assert_eq!(wakes(), [2, 2, 1]);
    assert_eq!(second.poll().unwrap(), Polled::default());
    edit(NOTE, vec![Value::text("four")]);
    assert_eq!(wakes(), [2, 2, 2]);
}

#[test]
fn an_authority_move_wakes_a_signalled_subscription_already_owed_a_reread() {
    let (home, node) = world();
    let (signal, wakes) = counted();
    let page = home.subscribe(MAIN, principal(READER)).unwrap();
    page.reread_on(signal.clone()).unwrap();
    home.act(MAIN, |tx| tx.put(node, NOTE, vec![Value::text("one")]))
        .unwrap();
    assert!(signal.take());
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    admit(
        &home,
        principal(READER),
        SCOPE,
        &[Ability::Read, Ability::ReadSensitive],
    );
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
    assert!(signal.take());
    assert!(page.continuous_posture().unwrap().is_none());
    let polled = page.poll().unwrap();
    assert_eq!((polled.changes.len(), polled.lagged), (0, 1));
}

/// Alike queries keep one footprint between them, so narrowing or closing
/// one must leave the other's untouched.
#[test]
fn a_query_that_leaves_a_shared_footprint_takes_nothing_from_its_sibling() {
    let (home, node) = world();
    let (first, first_wakes) = watching(&home, READER, NOTE);
    let sibling = first.share().unwrap();
    sibling
        .narrow(WatchFootprint::new().with(NODE, NOTE))
        .unwrap();
    let sibling_wakes = woken(&sibling);
    let edit = |n| {
        home.act(MAIN, |tx| tx.put(node, NOTE, vec![Value::text(n)]))
            .unwrap()
    };
    first
        .narrow(WatchFootprint::new().with(NODE, LABEL))
        .unwrap();
    edit("narrowed");
    assert_eq!(first_wakes.load(Ordering::SeqCst), 0);
    assert_eq!(sibling_wakes.load(Ordering::SeqCst), 1);
    assert_eq!(sibling.poll().unwrap().changes.len(), 1);
    first
        .narrow(WatchFootprint::new().with(NODE, NOTE))
        .unwrap();
    drop(first);
    edit("closed");
    assert_eq!(sibling_wakes.load(Ordering::SeqCst), 2);
}
