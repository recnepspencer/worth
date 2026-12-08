//! The exact physical attempt and its evidence across worker loss.
use std::sync::{Arc, Weak};

use super::super::durability::ExistingPhysicalMutationObservation;
use super::super::record_serving::PreparedDurableRecordAppend;
use super::super::{
    AnchoredRecordStepSettlementFailure, PhysicalMutationAttempt, PhysicalMutationIdentity,
    PhysicalMutationOutcome, PhysicalMutationTerminalFact, PhysicalMutationTerminalObservation,
    PhysicalPreSealCancellationDenial, PhysicalPreSealCancellationOutcome,
    PreparedPhysicalMutation, ServingPhysicalRuntime,
};

pub(in crate::physical_runtime) struct AcceptedMutation<T> {
    pub(in crate::physical_runtime) identity: PhysicalMutationIdentity,
    attempt: Weak<PhysicalMutationAttempt>,
    pub(in crate::physical_runtime) fact: Option<PhysicalMutationTerminalFact>,
    pub(in crate::physical_runtime) refusal: Option<PhysicalPreSealCancellationDenial>,
    existing: Option<Arc<ExistingPhysicalMutationObservation>>,
    settlement: TerminalSettlement<T>,
}

enum TerminalSettlement<T> {
    Awaiting,
    Settling,
    Recorded(Arc<T>),
    Visible(Arc<T>),
}

impl<T> AcceptedMutation<T> {
    pub(in crate::physical_runtime) fn new(identity: PhysicalMutationIdentity) -> Self {
        Self {
            identity,
            attempt: Weak::new(),
            fact: None,
            refusal: None,
            existing: None,
            settlement: TerminalSettlement::Awaiting,
        }
    }

    pub(in crate::physical_runtime) fn bind(&mut self, attempt: &Arc<PhysicalMutationAttempt>) {
        assert_eq!(
            self.identity,
            attempt.identity(),
            "one exact accepted mutation"
        );
        self.attempt = Arc::downgrade(attempt);
    }

    pub(in crate::physical_runtime) fn worker(&self) -> Option<Arc<PhysicalMutationAttempt>> {
        self.attempt.upgrade()
    }

    pub(in crate::physical_runtime) fn has_worker(&self) -> bool {
        self.attempt.strong_count() != 0
    }

    /// Only the first observer may settle this physical fact. The recorded
    /// outcome stays private until its owner's publication or delivery settles.
    pub(in crate::physical_runtime) fn begin_settlement(
        &mut self,
        fact: &PhysicalMutationTerminalFact,
    ) -> bool {
        if !matches!(self.settlement, TerminalSettlement::Awaiting) {
            return false;
        }
        self.fact = Some(fact.clone());
        self.settlement = TerminalSettlement::Settling;
        true
    }

    pub(in crate::physical_runtime) fn record_terminal(&mut self, terminal: Arc<T>) {
        self.settlement = TerminalSettlement::Recorded(terminal);
    }

    pub(in crate::physical_runtime) fn publish_terminal(&mut self) -> bool {
        if let TerminalSettlement::Recorded(terminal) = &self.settlement {
            self.settlement = TerminalSettlement::Visible(terminal.clone());
        }
        matches!(self.settlement, TerminalSettlement::Visible(_))
    }

    pub(in crate::physical_runtime) fn recorded_terminal(&mut self) -> Option<&mut Arc<T>> {
        match &mut self.settlement {
            TerminalSettlement::Recorded(terminal) => Some(terminal),
            _ => None,
        }
    }

    pub(in crate::physical_runtime) fn visible_terminal(&self) -> Option<Arc<T>> {
        match &self.settlement {
            TerminalSettlement::Visible(terminal) => Some(terminal.clone()),
            _ => None,
        }
    }

    pub(in crate::physical_runtime) fn is_settling(&self) -> bool {
        matches!(self.settlement, TerminalSettlement::Settling)
    }

    pub(in crate::physical_runtime) fn has_terminal(&self) -> bool {
        matches!(
            self.settlement,
            TerminalSettlement::Recorded(_) | TerminalSettlement::Visible(_)
        )
    }

    pub(in crate::physical_runtime) fn worker_lost_fact(
        &self,
    ) -> Option<PhysicalMutationTerminalFact> {
        if !self.has_worker()
            && !matches!(
                self.settlement,
                TerminalSettlement::Visible(_) | TerminalSettlement::Settling
            )
        {
            self.fact.clone()
        } else {
            None
        }
    }

    pub(in crate::physical_runtime) fn retain_existing(
        &mut self,
        existing: Option<Arc<ExistingPhysicalMutationObservation>>,
        refusal: Option<PhysicalPreSealCancellationDenial>,
    ) {
        self.existing = existing;
        self.refusal = refusal;
    }

    pub(in crate::physical_runtime) fn existing_settlement(
        &self,
    ) -> Option<(
        Arc<ExistingPhysicalMutationObservation>,
        Option<AnchoredRecordStepSettlementFailure>,
    )> {
        Some((
            self.existing.clone()?,
            self.refusal
                .map(AnchoredRecordStepSettlementFailure::UnstartedCancellationRefused),
        ))
    }

    pub(in crate::physical_runtime) fn has_existing(&self) -> bool {
        self.existing.is_some()
    }

    pub(in crate::physical_runtime) fn take_existing(
        &mut self,
    ) -> Option<Arc<ExistingPhysicalMutationObservation>> {
        self.existing.take()
    }
}

pub(in crate::physical_runtime) fn prepared_identity(
    prepared: &PreparedDurableRecordAppend,
) -> PhysicalMutationIdentity {
    match prepared {
        PreparedDurableRecordAppend::Prepared(prepared) => prepared.mutation_identity(),
        PreparedDurableRecordAppend::Terminal(fact) => match fact.observation() {
            PhysicalMutationTerminalObservation::Completed(identity)
            | PhysicalMutationTerminalObservation::ProvenNoEffect(identity)
            | PhysicalMutationTerminalObservation::Indeterminate(identity) => identity,
        },
    }
}

pub(in crate::physical_runtime) enum UnstartedCancellation {
    Terminal(PhysicalMutationTerminalFact),
    Refused {
        prepared: PreparedPhysicalMutation,
        cause: PhysicalPreSealCancellationDenial,
    },
}

pub(in crate::physical_runtime) fn cancel_unstarted(
    runtime: &ServingPhysicalRuntime,
    prepared: PreparedDurableRecordAppend,
) -> UnstartedCancellation {
    let prepared = match prepared {
        PreparedDurableRecordAppend::Prepared(prepared) => prepared,
        PreparedDurableRecordAppend::Terminal(fact) => {
            return UnstartedCancellation::Terminal(fact)
        }
    };
    match runtime
        .record_submission()
        .cancel_prepared_before_group_seal(prepared)
    {
        PhysicalPreSealCancellationOutcome::ProvenNoEffect(fate) => {
            UnstartedCancellation::Terminal(PhysicalMutationTerminalFact::from_outcome(
                PhysicalMutationOutcome::ProvenNoEffect(fate),
            ))
        }
        PhysicalPreSealCancellationOutcome::NotCancelled { prepared, cause } => {
            UnstartedCancellation::Refused { prepared, cause }
        }
    }
}
