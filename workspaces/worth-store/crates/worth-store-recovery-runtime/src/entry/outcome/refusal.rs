use worth_store::physical_runtime::{
    PhysicalRecoveryCoordinationAdmissionError, RecoveryFilesystemQualificationError,
};

use crate::entry::{self, PhysicalRecoveryEntryBindingDrift};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhysicalRecoveryRefusal {
    pub kind: PhysicalRecoveryRefusalKind,
    root_protocol_denials: Vec<entry::PhysicalRecoverySourceDenial>,
    root_protocol_counters: entry::PhysicalRecoveryRootProtocolCounters,
    integrity_observations: entry::PhysicalRecoveryIntegrityObservations,
    recovery_effects: u64,
    integrity_trace: crate::integrity_ingress::RecoveryIntegrityIngressTrace,
}

impl PhysicalRecoveryRefusal {
    pub(crate) fn new(kind: PhysicalRecoveryRefusalKind, recovery_effects: u64) -> Self {
        Self {
            kind,
            root_protocol_denials: Vec::new(),
            root_protocol_counters: entry::PhysicalRecoveryRootProtocolCounters::default(),
            integrity_observations: entry::PhysicalRecoveryIntegrityObservations::default(),
            recovery_effects,
            integrity_trace: crate::integrity_ingress::RecoveryIntegrityIngressTrace::new(),
        }
    }

    pub const fn recovery_effects(&self) -> u64 {
        self.recovery_effects
    }

    pub(crate) fn add_prior_recovery_effects(&mut self, prior: u64) {
        self.recovery_effects = self.recovery_effects.saturating_add(prior);
    }

    pub(crate) fn with_root_protocol_denials(
        mut self,
        denials: Vec<entry::PhysicalRecoverySourceDenial>,
    ) -> Self {
        self.root_protocol_denials = denials;
        self
    }

    pub fn root_protocol_denials(&self) -> &[entry::PhysicalRecoverySourceDenial] {
        &self.root_protocol_denials
    }

    pub(crate) const fn with_root_protocol_counters(
        mut self,
        counters: entry::PhysicalRecoveryRootProtocolCounters,
    ) -> Self {
        self.root_protocol_counters = counters;
        self
    }

    pub const fn root_protocol_counters(&self) -> entry::PhysicalRecoveryRootProtocolCounters {
        self.root_protocol_counters
    }
    pub const fn integrity_observation_count(&self) -> u64 {
        self.integrity_trace.counters().attempted
    }

    pub const fn integrity_counters(&self) -> crate::PhysicalRecoveryIntegrityCounters {
        self.integrity_trace.counters()
    }

    pub fn integrity_observations(&self) -> &[crate::PhysicalRecoveryIntegrityObservation] {
        self.integrity_trace.observations()
    }

    pub(crate) fn with_integrity_trace(
        mut self,
        trace: crate::integrity_ingress::RecoveryIntegrityIngressTrace,
    ) -> Self {
        self.integrity_trace = trace;
        self
    }

    pub(crate) fn with_integrity_observations(
        mut self,
        observations: entry::PhysicalRecoveryIntegrityObservations,
    ) -> Self {
        self.integrity_observations = observations;
        self
    }

    pub const fn wal_integrity_observations(
        &self,
    ) -> &entry::PhysicalRecoveryIntegrityObservations {
        &self.integrity_observations
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhysicalRecoveryRefusalKind {
    CancelledBeforeDiscovery,
    CancelledBeforeReconstruction,
    CancelledBeforeExecution,
    EntryBindingDrift(PhysicalRecoveryEntryBindingDrift),
    PersistedStoreAdmission(RecoveryFilesystemQualificationError),
    CoordinationAdmission(PhysicalRecoveryCoordinationAdmissionError),
    CoordinationUnavailable,
    RootStepContinuation(PhysicalRecoveryRootStepContinuationDenial),
}

/// Why recovery could not run the pass that replays the WAL-first root steps
/// an earlier pass deferred. Recovery never hands off such an earlier pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalRecoveryRootStepContinuationDenial {
    /// The next pass could not qualify or admit the same root again.
    Admission(entry::PhysicalRecoveryPlatformAdmissionError),
    /// A pass left at least as many root steps as the pass before it.
    Stalled { deferred_root_steps: u64 },
}
