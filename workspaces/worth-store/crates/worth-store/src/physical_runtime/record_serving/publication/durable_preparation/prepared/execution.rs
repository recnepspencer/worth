use super::PreparedPhysicalMutation;

impl PreparedPhysicalMutation {
    pub(in crate::physical_runtime) fn observe_existing_execution(
        &self,
    ) -> Option<crate::physical_runtime::durability::ExistingPhysicalMutationObservation> {
        self.start.observe_existing(self)
    }

    pub(in crate::physical_runtime) fn interruption(
        &self,
    ) -> Option<std::sync::Arc<worth_execution::ExecutionInterruptionView>> {
        self.start.interruption()
    }

    pub fn start(self) -> crate::physical_runtime::PhysicalMutationHandle {
        let start = self.start.clone();
        start.start(self)
    }

    pub(in crate::physical_runtime) fn start_anchored_step(
        mut self,
        step: std::sync::Arc<
            crate::physical_runtime::anchored_records::publication::step_custody::AcceptedStep,
        >,
        durability: crate::physical_runtime::durability::WalCommitRequirement,
    ) -> crate::physical_runtime::PhysicalMutationHandle {
        self.start = self.start.clone().with_wal_commit_requirement(durability);
        let start = self.start.clone();
        start.start_registered(
            self,
            Some(
                crate::physical_runtime::durability::ManagedPublicationRegistration::Anchored(step),
            ),
        )
    }

    pub(in crate::physical_runtime) fn start_ordered_journal(
        self,
        shared: std::sync::Arc<crate::physical_runtime::ordered_journal::JournalPublicationShared>,
    ) -> crate::physical_runtime::PhysicalMutationHandle {
        let start = self.start.clone();
        start.start_registered(
            self,
            Some(
                crate::physical_runtime::durability::ManagedPublicationRegistration::Journal(
                    shared,
                ),
            ),
        )
    }

    pub fn execute(self) -> crate::physical_runtime::PhysicalMutationOutcome {
        self.start().wait()
    }

    /// The Home journal writer's publication: it orders behind a pending root
    /// publication (such as a checkpoint record) rather than refusing beside it.
    pub(in crate::physical_runtime) fn execute_ordered_behind_pending_publication(
        mut self,
        durability: crate::physical_runtime::durability::WalCommitRequirement,
    ) -> crate::physical_runtime::PhysicalMutationOutcome {
        self.start = self
            .start
            .clone()
            .ordered_behind_pending_publication(durability);
        self.execute()
    }

    pub(in crate::physical_runtime) fn wal_commit_requirement(
        &self,
    ) -> crate::physical_runtime::durability::WalCommitRequirement {
        self.start.wal_commit_requirement()
    }

    pub(in crate::physical_runtime) fn with_successor_pin(
        mut self,
        pin: std::sync::Arc<crate::physical_runtime::stability::durable_pins::SuccessorRootPin>,
    ) -> Self {
        self.start.successor_pin = Some(pin);
        self
    }

    pub(in crate::physical_runtime) fn successor_pin(
        &self,
    ) -> Option<&std::sync::Arc<crate::physical_runtime::stability::durable_pins::SuccessorRootPin>>
    {
        self.start.successor_pin.as_ref()
    }

    pub(in crate::physical_runtime) fn orders_behind_pending_publication(&self) -> bool {
        self.start.orders_behind_pending_publication()
    }
}
