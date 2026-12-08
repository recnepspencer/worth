use crate::physical_runtime::MediaShutdownOutcome;

use super::super::{RecordPublicationResidueObservation, RecordServingCounterSnapshot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordServingTerminalPosture {
    NoInspectionRequired,
    InspectionRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordServingOwnerDisposition {
    Released,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordServingTerminalObservation {
    posture: RecordServingTerminalPosture,
    owner: RecordServingOwnerDisposition,
    residue: RecordPublicationResidueObservation,
    counters: RecordServingCounterSnapshot,
}

impl RecordServingTerminalObservation {
    pub(in crate::physical_runtime) fn new(
        inspection_required: bool,
        residue: RecordPublicationResidueObservation,
        counters: RecordServingCounterSnapshot,
    ) -> Self {
        assert_eq!(
            counters.owner_live(),
            0,
            "record-owner release must precede terminal observation"
        );
        Self {
            posture: if inspection_required {
                RecordServingTerminalPosture::InspectionRequired
            } else {
                RecordServingTerminalPosture::NoInspectionRequired
            },
            owner: RecordServingOwnerDisposition::Released,
            residue,
            counters,
        }
    }

    pub const fn posture(self) -> RecordServingTerminalPosture {
        self.posture
    }

    pub const fn owner(self) -> RecordServingOwnerDisposition {
        self.owner
    }

    pub const fn residue(self) -> RecordPublicationResidueObservation {
        self.residue
    }

    pub const fn counters(self) -> RecordServingCounterSnapshot {
        self.counters
    }
}

#[derive(Clone)]
pub struct ServingShutdownOutcome<Terminal> {
    pub(in crate::physical_runtime) prior_policy:
        Option<crate::physical_runtime::ShutdownFlushPolicy>,
    pub(in crate::physical_runtime) materialized_generation: u64,
    pub(in crate::physical_runtime) durable_wal_lsn: u64,
    pub(in crate::physical_runtime) read_protection:
        crate::physical_runtime::PhysicalReadProtectionShutdown,
    pub(in crate::physical_runtime) media: MediaShutdownOutcome<Terminal>,
    pub(in crate::physical_runtime) records: RecordServingTerminalObservation,
    pub(in crate::physical_runtime) mutation: crate::physical_runtime::PhysicalMutationShutdown,
    pub(in crate::physical_runtime) checkpoint: crate::physical_runtime::PhysicalCheckpointShutdown,
    pub(in crate::physical_runtime) residency:
        crate::physical_runtime::cache::staging::PhysicalResidencyShutdown,
    pub(in crate::physical_runtime) work:
        std::sync::Arc<crate::physical_runtime::PhysicalWorkShutdownObservation>,
    pub(in crate::physical_runtime) durability_closeout:
        crate::physical_runtime::PhysicalDurabilityCloseoutOutcome,
    pub(in crate::physical_runtime) performance:
        crate::physical_runtime::PhysicalDurabilityPerformanceSummary,
}

impl<Terminal> ServingShutdownOutcome<Terminal> {
    /// The policy of an earlier shutdown when this call observed its result.
    pub const fn prior_shutdown_policy(
        &self,
    ) -> Option<crate::physical_runtime::ShutdownFlushPolicy> {
        self.prior_policy
    }

    pub(in crate::physical_runtime) fn observe_prior<Next>(
        self,
        policy: crate::physical_runtime::ShutdownFlushPolicy,
        map: impl FnOnce(Terminal) -> Next,
    ) -> ServingShutdownOutcome<Next> {
        ServingShutdownOutcome {
            prior_policy: Some(policy),
            materialized_generation: self.materialized_generation,
            durable_wal_lsn: self.durable_wal_lsn,
            media: self.media.map_terminal(map),
            read_protection: self.read_protection,
            records: self.records,
            mutation: self.mutation,
            checkpoint: self.checkpoint,
            residency: self.residency,
            work: self.work,
            durability_closeout: self.durability_closeout,
            performance: self.performance,
        }
    }
    pub const fn read_protection(&self) -> crate::physical_runtime::PhysicalReadProtectionShutdown {
        self.read_protection
    }
    pub const fn terminal(&self) -> &Terminal {
        self.media.terminal()
    }

    pub const fn media(&self) -> &MediaShutdownOutcome<Terminal> {
        &self.media
    }

    pub const fn records(&self) -> RecordServingTerminalObservation {
        self.records
    }

    pub const fn mutations(&self) -> crate::physical_runtime::PhysicalMutationShutdown {
        self.mutation
    }

    pub const fn checkpoint(&self) -> crate::physical_runtime::PhysicalCheckpointShutdown {
        self.checkpoint
    }

    pub const fn residency(
        &self,
    ) -> crate::physical_runtime::cache::staging::PhysicalResidencyShutdown {
        self.residency
    }

    pub fn work(&self) -> &crate::physical_runtime::PhysicalWorkShutdownObservation {
        &self.work
    }

    pub const fn durability_closeout(
        &self,
    ) -> &crate::physical_runtime::PhysicalDurabilityCloseoutOutcome {
        &self.durability_closeout
    }

    pub(in crate::physical_runtime) fn into_durability_closeout(
        self,
    ) -> crate::physical_runtime::PhysicalDurabilityCloseoutOutcome {
        self.durability_closeout
    }

    pub const fn performance(
        &self,
    ) -> crate::physical_runtime::PhysicalDurabilityPerformanceSummary {
        self.performance
    }
}
