//! Idle-ledger ownership; no process-global authority or allocator tolerance.

use super::*;
use worth_foundational::ExecutionBudget;

fn authority() -> ExecutionAuthority {
    ExecutionAuthority {
        inner: Arc::new(AuthorityInner {
            config: ExecutionAuthorityConfig {
                max_workers: NonZeroUsize::MIN,
                charged_memory_bytes: Some(1_024),
            },
            pool: None,
            equivalences: EquivalenceRegistry::new([]).unwrap(),
            ledger: Mutex::new(Ledger::default()),
        }),
    }
}

fn request() -> LeaseRequest {
    LeaseRequest {
        policy: ExecutionRequestPolicy::new(
            ExecutionPosture::Serial,
            DeterminismContract::CanonicalBitwise,
            ExecutionBudget::new(NonZeroUsize::MIN, Some(1_024), None),
        ),
        deadline: None,
        cancellation: CancellationToken::new(),
    }
}

fn assert_idle(authority: &ExecutionAuthority) {
    let ledger = authority.inner.ledger.lock().unwrap();
    assert_eq!((ledger.active_workers, ledger.charged_memory_bytes), (0, 0));
    // Usage lives on each node, so the ledger keeps no per-node backing.
    assert_eq!(ledger.live_nodes, 0, "idle ledger must count no live node");
    assert!(
        ledger.serial_budgets.is_empty(),
        "idle ledger must retire attached serial budgets"
    );
}

#[test]
fn retained_root_survives_child_churn_until_the_final_hold_releases_backing() {
    let authority = authority();
    let root = authority.request_lease(request()).unwrap();
    let root_hold = root.reserve_memory(17).unwrap();
    let holds = (0..64)
        .map(|_| root.child(request()).unwrap().reserve_memory(1).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(authority.inner.ledger.lock().unwrap().live_nodes, 65);
    assert_eq!(root.charged_memory_bytes(), 81);
    drop(holds);
    assert_eq!(root.charged_memory_bytes(), 17);
    {
        let ledger = authority.inner.ledger.lock().unwrap();
        assert_eq!(ledger.live_nodes, 1);
        assert_eq!(ledger.usage(&root.node), (0, 17));
    }
    drop(root_hold);
    assert_idle(&authority);
    // The authority and lease remain usable after an idle transition.
    let mut next = root.reserve_memory(23).unwrap();
    next.resize(0).unwrap();
    assert_idle(&authority);
    drop(next);
    assert_idle(&authority);
}

#[test]
fn zero_rebind_releases_only_idle_backing_and_preserves_live_workers() {
    let authority = authority();
    let root = authority.request_lease(request()).unwrap();
    let child = root.child(request()).unwrap();
    let mut memory = root.reserve_memory(7).unwrap();
    memory.take_over(Some(&child), None, 0).unwrap();
    assert_idle(&authority);

    let worker = root.reserve_worker_entry().unwrap();
    let mut retained = child.reserve_retained_memory(11).unwrap();
    root.rebind_retained_memory(&mut retained, 0).unwrap();
    {
        let ledger = authority.inner.ledger.lock().unwrap();
        assert_eq!((ledger.active_workers, ledger.charged_memory_bytes), (1, 0));
        assert_eq!(ledger.live_nodes, 1);
        assert_eq!(ledger.usage(&root.node), (1, 0));
        assert_eq!(ledger.usage(&child.node), (0, 0));
    }
    drop(retained);
    drop(worker);
    assert_idle(&authority);

    let mut retained = child.reserve_retained_memory(13).unwrap();
    root.rebind_retained_memory(&mut retained, 0).unwrap();
    assert_idle(&authority);
}

#[test]
fn a_node_holding_workers_and_memory_stays_live_until_its_last_charge_releases() {
    let authority = authority();
    let root = authority.request_lease(request()).unwrap();
    let child = root.child(request()).unwrap();
    let worker = root.reserve_worker_entry().unwrap();
    let mut hold = child.reserve_memory(5).unwrap();
    let usage = |node: &LeaseNode| authority.inner.ledger.lock().unwrap().usage(node);
    let live = || authority.inner.ledger.lock().unwrap().live_nodes;
    assert_eq!(live(), 2);
    assert_eq!((usage(&root.node), usage(&child.node)), ((1, 5), (0, 5)));
    // A shrink that stays non-zero replaces the charge without retiring it.
    hold.resize(3).unwrap();
    assert_eq!((usage(&root.node), usage(&child.node)), ((1, 3), (0, 3)));
    drop(worker);
    assert_eq!(live(), 2);
    assert_eq!(usage(&root.node), (0, 3));
    drop(hold);
    assert_idle(&authority);
    assert_eq!((usage(&root.node), usage(&child.node)), ((0, 0), (0, 0)));
}

#[test]
fn serial_budgets_retire_when_lease_memory_outlives_resource_reservation() {
    let authority = authority();
    let budget = crate::SerialMemoryBudget::new(Some(1_024));
    let lease = authority
        .request_lease_with_serial_budget(request(), Some(budget.clone()))
        .unwrap();

    // Part A: LeaseMemory outlives ResourceReservation and then drops (resize to 0).
    let framework_hold = lease.reserve_retained_memory(200).unwrap();
    let query_hold = lease.reserve_memory(300).unwrap();
    assert_eq!(budget.charged_memory_bytes(), 500);
    assert_eq!(
        authority.inner.ledger.lock().unwrap().serial_budgets.len(),
        1
    );
    drop(framework_hold);
    assert_eq!(budget.charged_memory_bytes(), 300);
    assert_eq!(
        authority.inner.ledger.lock().unwrap().serial_budgets.len(),
        1
    );
    drop(query_hold);
    assert_eq!(budget.charged_memory_bytes(), 0);
    assert_idle(&authority);

    // Part B: LeaseMemory outlives ResourceReservation and then rebinds to another lease.
    let target_budget = crate::SerialMemoryBudget::new(Some(1_024));
    let target = authority
        .request_lease_with_serial_budget(request(), Some(target_budget.clone()))
        .unwrap();
    let framework_hold = lease.reserve_retained_memory(150).unwrap();
    let mut query_hold = lease.reserve_memory(250).unwrap();
    drop(framework_hold);
    assert_eq!(
        authority.inner.ledger.lock().unwrap().serial_budgets.len(),
        1
    );
    target.transfer_memory(&mut query_hold).unwrap();
    assert_eq!(budget.charged_memory_bytes(), 0);
    assert_eq!(target_budget.charged_memory_bytes(), 250);
    assert!(authority
        .inner
        .ledger
        .lock()
        .unwrap()
        .serial_budgets
        .is_empty());
    drop(query_hold);
    assert_eq!(target_budget.charged_memory_bytes(), 0);
    assert_idle(&authority);
}
