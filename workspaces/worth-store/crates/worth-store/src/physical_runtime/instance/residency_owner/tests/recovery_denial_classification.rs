use crate::physical_runtime::cache::staging::PhysicalOperationAllocationScope::{
    ForegroundRead, Recovery,
};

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
        PhysicalRecoveryAllocationAdmission::classify_denial(denial, recovery_generation()),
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
        PhysicalRecoveryAllocationAdmission::classify_denial(denial, recovery_generation()),
        Denial::BudgetExceeded {
            required: usable + 1,
            admitted: usable
        }
    );
}

#[test]
fn carried_recovery_profile_owns_the_declared_scope_at_equality() {
    for headroom in [None, Some(64)] {
        let policy = admitted_policy_with(false, headroom);
        let mut owner = PhysicalResidencyOwner::admit(store(128), policy).unwrap();
        let carried = owner.recovery_allocation_admission();
        let declared = policy.limits().scope_bytes(Recovery);
        assert_eq!(carried.byte_limit(), declared);
        owner
            .restrict_recovery_allocation(carried, recovery_generation())
            .unwrap();

        let usable = declared - headroom.unwrap_or(0);
        let denial = owner
            .ports()
            .begin_operation(Recovery, nonzero(usable + 1))
            .unwrap_err();
        assert_eq!(
            PhysicalRecoveryAllocationAdmission::classify_denial(denial, recovery_generation()),
            Denial::BudgetExceeded {
                required: usable + 1,
                admitted: usable
            },
            "progress headroom: {headroom:?}"
        );
    }
}

#[test]
fn strictly_narrower_native_recovery_scope_owns_its_refusal() {
    let policy = admitted_policy_with(false, Some(64));
    let mut owner = PhysicalResidencyOwner::admit(store(129), policy).unwrap();
    let native = policy.limits().scope_bytes(Recovery);
    let carried = PhysicalRecoveryAllocationAdmission::new(store(129), native * 2);
    owner
        .restrict_recovery_allocation(carried, recovery_generation())
        .unwrap();

    let denial = owner
        .ports()
        .begin_operation(Recovery, nonzero(native - 64 + 1))
        .unwrap_err();
    assert_eq!(
        PhysicalRecoveryAllocationAdmission::classify_denial(denial, recovery_generation()),
        Denial::OperationAllocation(PhysicalScopedAllocationFailure::from_denial(
            denial,
            recovery_generation()
        ))
    );
}

#[test]
fn foreground_scope_pressure_stays_scoped_at_the_recovery_profile_byte_value() {
    let policy = admitted_policy_with(false, Some(64));
    let mut owner = PhysicalResidencyOwner::admit(store(130), policy).unwrap();
    let profile = policy.limits().scope_bytes(ForegroundRead) - 64;
    let carried = PhysicalRecoveryAllocationAdmission::new(store(130), profile);
    owner
        .restrict_recovery_allocation(carried, recovery_generation())
        .unwrap();

    let foreground = owner
        .ports()
        .begin_operation(ForegroundRead, nonzero(profile + 1))
        .unwrap_err();
    let recovery = owner
        .ports()
        .begin_operation(Recovery, nonzero(profile + 1))
        .unwrap_err();
    for denial in [foreground, recovery] {
        let crate::physical_runtime::cache::staging::PhysicalResidencyDenial::Pressure(pressure) =
            denial
        else {
            panic!("expected scope pressure, got {denial:?}");
        };
        assert_eq!(pressure.limit(), profile);
    }
    assert_eq!(
        PhysicalRecoveryAllocationAdmission::classify_denial(foreground, recovery_generation()),
        Denial::OperationAllocation(PhysicalScopedAllocationFailure::from_denial(
            foreground,
            recovery_generation()
        ))
    );
    assert_eq!(
        PhysicalRecoveryAllocationAdmission::classify_denial(recovery, recovery_generation()),
        Denial::BudgetExceeded {
            required: profile + 1,
            admitted: profile
        }
    );
}
