//! Receiver-owned corruption of the next genuine coupled writer, cleared on drop.
use super::WorthQueryPrimaryGraphApplicationRuntime;
use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc,
};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;

#[must_use = "retain the guard until the real coupled attempt finishes"]
pub struct WorthQueryCoupledParticipantCorruptionForTest {
    arm: Arc<AtomicU8>,
}
impl Drop for WorthQueryCoupledParticipantCorruptionForTest {
    fn drop(&mut self) {
        self.arm.store(0, Ordering::Release);
    }
}
const WITHHELD_OUTPUT_WITNESS: u8 = 10;
const BREAK_WITHOUT_SUBJECT: u8 = 11;
impl<S> WorthQueryPrimaryGraphApplicationRuntime<S> {
    #[doc(hidden)]
    pub fn supply_private_membership_deletion_for_test(
        &self,
    ) -> WorthQueryCoupledParticipantCorruptionForTest {
        let arm = Arc::clone(
            &self
                .runtime
                .primary_provider
                .application_attempt_operation_control_ref()
                .coupled_participant_fault,
        );
        assert_eq!(
            arm.swap(3, Ordering::AcqRel),
            0,
            "coupled corruption is already armed"
        );
        WorthQueryCoupledParticipantCorruptionForTest { arm }
    }
    /// The actual writer's own complete commands return as a continued round of its route.
    #[doc(hidden)]
    pub fn continue_next_coupled_route_with_its_effect_for_test(
        &self,
    ) -> WorthQueryCoupledParticipantCorruptionForTest {
        self.arm_fresh_record_corruption(7)
    }
    fn arm_fresh_record_corruption(
        &self,
        fault: u8,
    ) -> WorthQueryCoupledParticipantCorruptionForTest {
        let arm = Arc::clone(
            &self
                .runtime
                .primary_provider
                .application_attempt_operation_control_ref()
                .coupled_participant_fault,
        );
        assert_eq!(
            arm.swap(fault, Ordering::AcqRel),
            0,
            "coupled corruption is already armed"
        );
        WorthQueryCoupledParticipantCorruptionForTest { arm }
    }
}
