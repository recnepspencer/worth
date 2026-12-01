//! A refused Recovery-scope allocation blames recovery's own memory budget
//! only when the pool refused at recovery's declared ceiling or at the usable
//! ceiling left after the pool withholds its progress headroom. A narrower
//! native Recovery scope limit is the allocation's own failure.

use worth_store_buffer_pool::PhysicalOperationAllocationScope::Recovery;

use super::{admitted_policy_with, nonzero, recovery_generation, store, PhysicalResidencyOwner};
use crate::physical_runtime::{
    PhysicalRecoveryAllocationAdmission, PhysicalRecoveryRejoinResidentDenial as Denial,
    PhysicalScopedAllocationFailure,
};

#[test]
fn recovery_scope_pressure_at_the_declared_ceiling_is_the_recovery_budget() {
    let policy = admitted_policy_with(false, None);
    let owner = PhysicalResidencyOwner::admit(store(126), policy).unwrap();
    let original = owner.recovery_allocation_admission();
    let ceiling = original.byte_limit();
    let denial = owner
        .ports()
        .begin_operation(Recovery, nonzero(ceiling + 1))
        .unwrap_err();
    assert_eq!(
        original.classify_denial(denial, 0, recovery_generation()),
        Denial::BudgetExceeded {
            required: ceiling + 1,
            admitted: ceiling
        }
    );
}

#[test]
fn recovery_scope_pressure_at_its_headroom_withheld_usable_ceiling_is_the_recovery_budget() {
    let headroom = 64;
    let policy = admitted_policy_with(false, Some(headroom));
    let owner = PhysicalResidencyOwner::admit(store(127), policy).unwrap();
    let original = owner.recovery_allocation_admission();
    let usable = policy
        .limits()
        .usable_bytes(Recovery, original.byte_limit());
    assert_eq!(usable, original.byte_limit() - headroom);
    let denial = owner
        .ports()
        .begin_operation(Recovery, nonzero(usable + 1))
        .unwrap_err();
    assert_eq!(
        original.classify_denial(denial, headroom, recovery_generation()),
        Denial::BudgetExceeded {
            required: usable + 1,
            admitted: usable
        }
    );
}

#[test]
fn narrower_native_recovery_scope_pressure_stays_an_operation_allocation_failure() {
    let policy = admitted_policy_with(false, None);
    let owner = PhysicalResidencyOwner::admit(store(128), policy).unwrap();
    let native = owner.recovery_allocation_admission().byte_limit();
    let carried = PhysicalRecoveryAllocationAdmission::new(store(128), native * 2);
    let denial = owner
        .ports()
        .begin_operation(Recovery, nonzero(native + 1))
        .unwrap_err();
    assert_eq!(
        carried.classify_denial(denial, 0, recovery_generation()),
        Denial::OperationAllocation(PhysicalScopedAllocationFailure::from_denial(
            denial,
            recovery_generation()
        ))
    );
}
