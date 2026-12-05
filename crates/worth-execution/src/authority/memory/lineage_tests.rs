//! A covered parent shares its child's lineage, and the single-ledger step
//! admits, refuses and overflows exactly as the lineage step does.
use std::sync::Arc;

use super::*;

#[test]
fn a_parent_the_child_already_holds_adds_no_ledger_and_shares_the_lineage() {
    let parent = SerialMemoryBudget::new(Some(40));
    let child = SerialMemoryBudget::new(None).within_parent(&parent);
    assert!(Arc::ptr_eq(
        &parent.within_parent(&parent).ledgers,
        &parent.ledgers
    ));
    assert!(Arc::ptr_eq(
        &child.within_parent(&parent).ledgers,
        &child.ledgers
    ));
    let other = SerialMemoryBudget::new(Some(7));
    let joined = child.within_parent(&other);
    assert_eq!(joined.ledgers.len(), 3, "an uncovered parent still joins");
    assert!(Arc::ptr_eq(&joined.ledgers[2], &other.ledgers[0]));
}

fn capacity(requested: u64, admitted: u64, ancestor: u32) -> MemoryLimitDenial {
    MemoryLimitDenial::Capacity {
        requested,
        admitted,
        level: MemoryLimitLevel::Policy { ancestor },
    }
}

/// Drives one ledger at `ancestor` of `budget` through admission, refusal,
/// release and overflow, reading charges on `ledger`.
fn assert_ledger_step(budget: &SerialMemoryBudget, ledger: &SerialMemoryBudget, ancestor: u32) {
    assert_eq!(budget.resize(0, 60), Ok(()));
    assert_eq!(ledger.charged_memory_bytes(), 60);
    assert_eq!(budget.resize(0, 50), Err(capacity(50, 40, ancestor)));
    assert_eq!(
        ledger.charged_memory_bytes(),
        60,
        "a refusal changes nothing"
    );
    assert_eq!(budget.resize(60, 100), Ok(()));
    assert_eq!(budget.resize(100, 0), Ok(()));
    assert_eq!(ledger.charged_memory_bytes(), 0);
}

#[test]
fn the_single_ledger_step_matches_the_lineage_step() {
    let alone = SerialMemoryBudget::new(Some(100));
    assert_ledger_step(&alone, &alone, 0);
    let parent = SerialMemoryBudget::new(Some(100));
    let child = SerialMemoryBudget::new(None).within_parent(&parent);
    assert_ledger_step(&child, &parent, 1);
    let unlimited = SerialMemoryBudget::new(None);
    assert_eq!(unlimited.resize(0, u64::MAX), Ok(()));
    assert_eq!(
        unlimited.resize(0, 1),
        Err(MemoryLimitDenial::CounterOverflow {
            requested: 1,
            charged: u64::MAX,
            level: MemoryLimitLevel::Policy { ancestor: 0 },
        })
    );
    assert_eq!(unlimited.resize(u64::MAX, 0), Ok(()));
}
