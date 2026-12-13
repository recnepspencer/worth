//! One signal serializes data and interrupts. Neither invoking a callback
//! nor releasing its captures may hold a watch registry lock.
use super::super::gates::Gate;
use super::*;
use worth_home::ForkNote;
use worth_relational::DurabilityPolicy;

fn listener(home: &Home, branch: worth_id::BranchId, rebuild: bool) -> Subscription {
    if rebuild {
        home.subscribe_invalidations(branch, principal(READER).into(), || {
            panic!("the original callback was replaced")
        })
        .unwrap()
    } else {
        home.subscribe(branch, principal(READER)).unwrap()
    }
}

#[test]
fn failed_disclosure_during_a_posture_callback_owes_a_second_pass() {
    for rebuild in [false, true] {
        check_interrupt_overlap(rebuild);
    }
}

fn check_interrupt_overlap(rebuild: bool) {
    let (home, node) = indexed(RebacPolicy::new().with_traversal_budget(0));
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let page = listener(&home, fork, rebuild);
    page.narrow(by_label(1)).unwrap();
    let gate = Arc::new(Gate::default());
    gate.arm();
    let hold = gate.clone();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    page.on_dirty(move || {
        seen.fetch_add(1, Ordering::SeqCst);
        hold.pass();
    })
    .unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            admit(
                &home,
                principal(READER),
                SCOPE,
                &[Ability::Read, Ability::ReadSensitive],
            )
        });
        gate.await_parked();
        let result = home.act(fork, |tx| tx.put(node, NOTE, vec![Value::Int(9)]));
        let during = calls.load(Ordering::SeqCst);
        gate.release();
        result.unwrap();
        assert_eq!(during, 1);
    });
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let drained = page.poll().unwrap();
    assert!(drained.changes.is_empty());
    assert_eq!(drained.lagged, 2);
}

#[test]
fn replacing_or_retiring_a_callback_can_drop_its_sibling() {
    for rebuild in [false, true] {
        check_sibling_drop(rebuild);
    }
}

fn check_sibling_drop(rebuild: bool) {
    let (home, node) = world();
    let owner = listener(&home, MAIN, rebuild);
    let sibling = owner.share().unwrap();
    let seen = woken(&sibling);
    assert_eq!(Arc::strong_count(&seen), 2);
    owner
        .on_dirty(move || {
            let _keep = &sibling;
            panic!("replacement ran the displaced callback")
        })
        .unwrap();
    let other = owner.share().unwrap();
    let observed = woken(&other);
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let registry = home.clone();
    owner
        .on_dirty(move || {
            // Both temporary registration and retirement re-enter the live lock.
            drop(other.share().unwrap());
            drop(registry.subscribe(MAIN, principal(READER)).unwrap());
            count.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    assert_eq!(Arc::strong_count(&seen), 1);
    let edit = |n| {
        home.act(MAIN, |tx| tx.put(node, NOTE, vec![Value::text(n)]))
            .unwrap()
    };
    edit("visible");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(seen.load(Ordering::SeqCst), 0);
    drop(owner);
    assert_eq!(Arc::strong_count(&observed), 1);
    edit("after retirement");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(observed.load(Ordering::SeqCst), 0);
}

#[test]
fn immediate_rebuilds_coalesce_data_but_still_receive_authority_interrupts() {
    let (home, node) = world();
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let page = home
        .subscribe_invalidations(MAIN, principal(READER).into(), move || {
            count.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    let edit = |n| {
        home.act(MAIN, |tx| tx.put(node, NOTE, vec![Value::text(n)]))
            .unwrap()
    };
    edit("one");
    edit("two");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    admit(
        &home,
        principal(READER),
        SCOPE,
        &[Ability::Read, Ability::ReadSensitive],
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(page.continuous_posture().unwrap().is_none());
    let polled = page.poll().unwrap();
    assert_eq!(polled.lagged, 3);
    assert!(polled.changes.is_empty());
    edit("three");
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

#[test]
fn posture_watcher_replacement_and_drop_release_captures_after_unlocking() {
    let (home, _) = world();
    let owner = home.watch_posture();
    for _ in 0..2 {
        let nested = home.watch_posture();
        owner
            .listen(move || {
                let _hold = &nested;
            })
            .unwrap();
    }
    drop(owner);
}

#[test]
fn reconciliation_replacement_and_retirement_can_drop_another_watcher() {
    let (home, _) = world();
    let owner = home.watch_reconciliation().unwrap();
    for _ in 0..2 {
        let nested = home.watch_reconciliation().unwrap();
        owner
            .listen(move || {
                let _hold = &nested;
            })
            .unwrap();
    }
    drop(owner);
}
