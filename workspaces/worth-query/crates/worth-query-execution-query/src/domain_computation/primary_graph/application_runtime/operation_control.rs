//! Feature-only access to the installed World's real operation boundary.

use super::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeOwnerCleanupInternalPort as _;

pub use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_runtime::operation_control::attempt_registration;
pub mod coupled_participant;
pub use attempt_registration::WorthQueryApplicationAttemptOperationControl;
pub use attempt_registration::WorthQueryApplicationAttemptRegistrationPauseForTest;
pub use attempt_registration::WorthQueryApplicationCandidatePreparationPauseForTest;
pub use attempt_registration::WorthQueryBranchAdoptionPreparationObserverForTest;
pub use attempt_registration::WorthQueryBranchAdoptionStageForTest;
pub use attempt_registration::WorthQueryBranchAdoptionStagePauseForTest;
pub use attempt_registration::WorthQueryManagedSourceRevalidationPauseForTest;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Passively observes the next durable prepared-correction pin transfer
    /// (after Transfer is acknowledged in `query.corrections` and before Capture).
    #[doc(hidden)]
    pub fn observe_next_correction_pin_transfer_for_test(
        &self,
        observer: Box<dyn FnOnce() + Send>,
    ) {
        self.runtime
            .primary_provider
            .observe_next_correction_pin_transfer(observer);
    }

    /// Parks one single-branch adoption at an exact durable owner-record boundary.
    #[doc(hidden)]
    pub fn pause_branch_adoption_stage_for_test(
        &self,
        stage: WorthQueryBranchAdoptionStageForTest,
    ) -> WorthQueryBranchAdoptionStagePauseForTest {
        self.runtime
            .primary_provider
            .application_attempt_operation_control_ref()
            .pause_branch_adoption_stage(stage)
    }

    /// Passively observes branch selectors that enter single-branch adoption preparation.
    #[doc(hidden)]
    pub fn observe_branch_adoption_preparations_for_test(
        &self,
    ) -> WorthQueryBranchAdoptionPreparationObserverForTest {
        self.runtime
            .primary_provider
            .application_attempt_operation_control_ref()
            .observe_branch_adoption_preparations()
    }
    /// Parks a successfully revalidated managed target before its atomic Native pin.
    #[doc(hidden)]
    pub fn pause_after_managed_source_revalidation_for_test(
        &self,
        attempts: std::num::NonZeroUsize,
    ) -> WorthQueryManagedSourceRevalidationPauseForTest {
        self.runtime
            .primary_provider
            .application_attempt_operation_control_ref()
            .pause_after_managed_source_revalidation(attempts)
    }

    /// Observes the once-published activation-record identity for certification.
    #[doc(hidden)]
    pub fn program_activation_entity_for_test(
        &self,
    ) -> Option<worth_relational::facade::identity::EntityId> {
        self.installed_program_support()?.activation().published()
    }

    /// Observes the cold-readmitted adoption state recorded before service.
    #[doc(hidden)]
    pub fn cold_adoption_readmission_summary_for_test(
        &self,
    ) -> super::super::query_obligations::history::QueryColdAdoptionReadmissionSummary {
        self.installed_program_support()
            .map(|support| support.lifecycle().cold_adoption_summary())
            .unwrap_or_default()
    }

    /// Records actual contention on this runtime's existing branch commit lane.
    /// The control can park a contender before the mutex wait. It grants no transition authority.
    #[doc(hidden)]
    pub fn observe_application_branch_commit_contention_for_test(
        &self,
    ) -> super::super::provider::WorthQueryApplicationBranchCommitContentionForTest {
        self.runtime
            .primary_provider
            .observe_branch_commit_contention_for_test()
    }

    /// Parks real application candidates after Relational preparation and
    /// before any owner effect or World product comparison.
    #[doc(hidden)]
    pub fn pause_after_application_candidate_preparation_for_test(
        &self,
        attempts: std::num::NonZeroUsize,
    ) -> WorthQueryApplicationCandidatePreparationPauseForTest {
        self.runtime
            .primary_provider
            .application_attempt_operation_control_ref()
            .pause_after_candidate_preparation(attempts)
    }

    /// Parks real provider-registered application attempts for certification.
    #[doc(hidden)]
    pub fn pause_after_application_attempt_registration_for_test(
        &self,
        attempts: std::num::NonZeroUsize,
    ) -> WorthQueryApplicationAttemptRegistrationPauseForTest {
        self.runtime
            .primary_provider
            .application_attempt_operation_control_ref()
            .pause_after_registration(attempts)
    }

    /// Returns deterministic scheduling control for certification builds.
    ///
    /// The control can only park real World publication transitions. It cannot
    /// create an attempt, publish a product, or mint application authority.
    #[doc(hidden)]
    pub fn world_operation_control_for_test(
        &self,
    ) -> worth_runtime_world::facade::RuntimeWorldOperationControlForTest {
        self.runtime.product_runtime.operation_control_for_test()
    }

    /// Delegates certification faults to the installed Bridge's original
    /// Signal owner; it cannot create a publication or replacement owner.
    #[doc(hidden)]
    pub fn signal_operation_control_for_test(
        &self,
    ) -> Result<
        worth_signal::facade::branch::SignalOwnerOperationControlForTest,
        worth_runtime_bridge::facade::BridgeConditionalDenial,
    > {
        self.runtime
            .bridge
            .conditional()
            .signal_operation_control_for_test()
    }

    /// Arms real contention at the final Product read for late-request tests.
    #[doc(hidden)]
    pub fn pause_product_currentness_for_test(
        &self,
    ) -> worth_runtime_world::facade::RuntimeWorldProductCurrentnessPauseForTest {
        self.runtime
            .product_runtime
            .operation_control_for_test()
            .pause_product_currentness_for_test(self.runtime.product_runtime.default_occurrence())
    }

    /// Arms the existing World currentness latch for one opaque Query selector.
    /// This closed scheduling control grants no selection or mutation authority.
    #[doc(hidden)]
    pub fn pause_product_branch_currentness_for_test(
        &self,
        branch: crate::basis::WorthQueryProductBranch,
    ) -> worth_runtime_world::facade::RuntimeWorldProductCurrentnessPauseForTest {
        self.runtime
            .product_runtime
            .operation_control_for_test()
            .pause_product_currentness_for_test(branch.occurrence())
    }

    /// Inspects the World's active-attempt obligations in this installed
    /// runtime in certification builds.
    #[doc(hidden)]
    pub fn world_active_publication_attempts_for_test(&self) -> usize {
        self.world_retention_snapshot_for_test()
            .active_publication_attempts()
    }

    /// Returns the number of real registered application attempts, including
    /// attempts waiting for the provider's product-publication turn.
    #[doc(hidden)]
    pub fn active_application_attempts_for_test(&self) -> usize {
        self.runtime
            .primary_provider
            .active_application_attempt_count_for_test()
    }

    /// Returns the number of subscriptions held by real open live consumers.
    #[doc(hidden)]
    pub fn active_live_consumers_for_test(&self) -> usize {
        self.runtime
            .primary_provider
            .active_live_consumer_count_for_test()
    }

    /// Samples the installed World's real retention owner in certification builds.
    #[doc(hidden)]
    pub fn world_retention_snapshot_for_test(
        &self,
    ) -> worth_runtime_world::facade::RuntimeWorldRetentionSnapshot {
        self.runtime
            .product_runtime
            .owner_ref()
            .inspection_port()
            .retention_snapshot()
            .expect("the installed World remains inspectable")
    }

    /// Samples the installed World's real history owner in certification builds.
    #[doc(hidden)]
    pub fn world_history_snapshot_for_test(
        &self,
    ) -> worth_runtime_world::facade::RuntimeWorldHistorySnapshot {
        self.runtime
            .product_runtime
            .owner_ref()
            .inspection_port()
            .history_snapshot()
            .expect("the installed World remains inspectable")
    }

    /// Runs one certification action while every Query owner-cleanup slot is reserved.
    #[doc(hidden)]
    pub fn with_owner_cleanup_capacity_exhausted_for_test<Output>(
        &self,
        work: impl FnOnce() -> Output,
    ) -> Output {
        let available = self
            .runtime
            .product_runtime
            .owner_cleanup_ref()
            .available_capacity_for_test()
            .expect("exhaustion control requires an explicitly finite cleanup policy");
        let mut held = Vec::with_capacity(available);
        for _ in 0..available {
            held.push(
                self.runtime
                    .product_runtime
                    .reserve_owner_cleanup_for_application()
                    .expect("reported cleanup capacity must remain reservable"),
            );
        }
        assert!(
            self.runtime
                .product_runtime
                .reserve_owner_cleanup_for_application()
                .is_err(),
            "the bounded cleanup owner must be exhausted before certification work"
        );
        let output = work();
        drop(held);
        output
    }

    /// Counts branches installed in Query's bounded activation index.
    #[doc(hidden)]
    pub fn indexed_product_branch_count_for_test(&self) -> usize {
        self.runtime
            .product_runtime
            .activations_ref()
            .installed_branch_count_for_test()
    }

    /// Holds the exact fork/retirement exclusion barrier for one program while
    /// certification exercises a concurrent branch-creation request.
    #[doc(hidden)]
    pub fn with_program_retirement_barrier_for_test<Output>(
        &self,
        revision: &worth_query_declaration::facade::application_program::ApplicationProgramRevision,
        work: impl FnOnce() -> Output,
    ) -> Output {
        let barrier = self
            .runtime
            .product_runtime
            .activations_ref()
            .begin_program_retirement(revision)
            .expect("certification starts the barrier without an in-flight fork");
        let output = work();
        drop(barrier);
        output
    }

    /// Holds one revision-keyed fork reservation while certification attempts
    /// retirement, then releases it as the real branch-creation path does at a
    /// terminal World outcome.
    #[doc(hidden)]
    pub fn with_program_fork_reservation_for_test<Output>(
        &self,
        revision: &worth_query_declaration::facade::application_program::ApplicationProgramRevision,
        work: impl FnOnce() -> Output,
    ) -> Output {
        let reservation = self
            .runtime
            .product_runtime
            .activations_ref()
            .reserve_for_source_program(Some(revision))
            .expect("certification reserves an active program fork");
        let output = work();
        drop(reservation);
        output
    }

    /// Counts definitions retained by the sealed Bridge owner.
    #[doc(hidden)]
    pub fn installed_conditional_definition_count_for_test(&self) -> usize {
        self.runtime
            .bridge
            .conditional()
            .installed_conditional_definition_count()
    }

    /// Counts Bridge target references retained by installed definitions.
    #[doc(hidden)]
    pub fn installed_conditional_target_reference_count_for_test(&self) -> usize {
        self.runtime
            .bridge
            .conditional()
            .installed_conditional_target_reference_count()
    }

    /// Counts active Signal nodes observed through the sealed Bridge owner.
    #[doc(hidden)]
    pub fn owned_signal_active_node_count_for_test(&self) -> usize {
        self.runtime
            .bridge
            .conditional()
            .owned_signal_active_node_count()
            .expect("the installed Signal owner remains inspectable")
    }
}

pub use attempt_registration::{
    WorthQuerySourceFactComparisonPauseForTest, WorthQuerySourcePublicationValidationPauseForTest,
};
impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Parks after full nested availability validation and before native preparation.
    #[doc(hidden)]
    pub fn pause_after_source_publication_validation_for_test(
        &self,
        attempts: std::num::NonZeroUsize,
    ) -> WorthQuerySourcePublicationValidationPauseForTest {
        self.runtime
            .primary_provider
            .application_attempt_operation_control_ref()
            .pause_after_source_publication_validation(attempts)
    }
    /// Parks immediately before an original source Query dependency comparison.
    #[doc(hidden)]
    pub fn pause_before_source_fact_comparison_for_test(
        &self,
        attempts: std::num::NonZeroUsize,
    ) -> WorthQuerySourceFactComparisonPauseForTest {
        self.runtime
            .primary_provider
            .application_attempt_operation_control_ref()
            .pause_before_source_fact_comparison(attempts)
    }
}

pub use attempt_registration::{
    WorthQuerySourcePublicationHeadForTest, WorthQuerySourcePublicationImageForTest,
};
