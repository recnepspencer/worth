//! Stage a whole same-cell transaction without moving the canonical head.
use super::{AuthorityState, BranchState};
impl<D, I, T> BranchState<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    pub(crate) fn durable_successor_framework_charge() -> Result<
        crate::data::retained_storage::RetainedStorageCharge,
        crate::data::retained_storage::RetainedStoragePreparationDenial,
    > {
        use crate::data::retained_storage::RetainedStorageCharge as Charge;
        Charge::capacity::<Self>(1)?
            .checked_add(Charge::capacity::<crate::data::graph::SignalGraph>(1)?)?
            .checked_add(Charge::capacity::<super::DerivedState<D, I>>(1)?)
    }
    pub(crate) fn stage_durable_successor(&mut self) -> Box<Self> {
        let graph = self.authority.graph.fork_durable_successor();
        Box::new(Self {
            authority: AuthorityState {
                graph,
                config: self.authority.config.fork_persistent(),
            },
            derived: Box::new(self.derived.fork_persistent()),
            ancestry: self.ancestry.clone(),
            mutation_ledger: self.mutation_ledger.clone(),
            installed_definition: self.installed_definition.clone(),
        })
    }
    pub(crate) fn stage_programme_successor(
        &self,
        topology: crate::durability::SignalPreparedProgrammeTopology<T>,
    ) -> Box<Self> {
        let mut checkpoint = crate::logic::checkpoint::CheckpointRuntime::new(
            self.derived.checkpoint.policy().clone(),
        );
        checkpoint.bind_telemetry_clock(&topology.graph.telemetry_clock);
        Box::new(Self {
            authority: AuthorityState {
                graph: topology.graph,
                config: topology.config,
            },
            derived: Box::new(super::DerivedState {
                checkpoint,
                resource: Default::default(),
                temporal: Default::default(),
                telemetry: Default::default(),
            }),
            ancestry: self.ancestry.clone(),
            mutation_ledger: self.mutation_ledger.clone(),
            installed_definition: self.installed_definition.clone(),
        })
    }

    pub(crate) fn shares_authored_storage_with(&self, other: &Self) -> bool {
        self.graph().shares_authored_storage_with(other.graph())
            && self.config().shares_authored_storage_with(other.config())
    }
}
