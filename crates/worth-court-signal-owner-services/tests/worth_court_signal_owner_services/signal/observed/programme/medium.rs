//! Synchronous test medium for exercising actual Signal publication and readmission.
use std::num::NonZeroU64;
use std::sync::{Arc, Mutex};

use worth_execution::{ExecutionImmutableBytes, ExecutionRequest};
use worth_foundational::facade::{
    ApplicationBuildIdentity, DurableSignalOwnerIdentity, HomeIdentity, HomeIncarnation,
    SignalDurableJournal, SignalOwnerSlotIdentity,
};
use worth_signal::facade::durability::{
    ProvenNoEffectPublication, SignalBranchAdvanceArtifact, SignalDefinitionTransitionArtifact,
    SignalDurableHomeBinding, SignalDurableMedium, SignalDurableMediumDenial,
    SignalDurableOwnerAdmissionRegistry, SignalDurableReadSource, SignalNoEffectOriginal,
    SignalPublicationCompletion, SignalPublicationObservation, SignalPublicationTaskPosture,
    SignalRecordedIdentityContribution,
};

#[derive(Debug)]
pub(super) struct MemorySignalJournal {
    binding: SignalDurableHomeBinding,
    admission: SignalDurableOwnerAdmissionRegistry,
    records: Mutex<ReadCut>,
}

#[derive(Clone, Debug)]
struct ReadCut {
    owner: DurableSignalOwnerIdentity,
    definitions: Vec<ExecutionImmutableBytes>,
    advances: Vec<ExecutionImmutableBytes>,
}

impl MemorySignalJournal {
    pub(super) fn new(home: HomeIdentity, execution: &ExecutionRequest<'_, '_>) -> Arc<Self> {
        let owner = DurableSignalOwnerIdentity::from_recorded(
            home,
            SignalOwnerSlotIdentity::from_recorded(1),
        );
        let binding = SignalDurableHomeBinding::from_admitted_adapter(
            owner,
            HomeIncarnation::initial(),
            [9; 32],
            ApplicationBuildIdentity::parse("11111111-1111-4111-8111-111111111111").unwrap(),
        );
        let admission = SignalDurableOwnerAdmissionRegistry::new(&binding, execution).unwrap();
        Arc::new(Self {
            binding,
            admission,
            records: Mutex::new(ReadCut {
                owner,
                definitions: Vec::new(),
                advances: Vec::new(),
            }),
        })
    }

    pub(super) fn owner(&self) -> DurableSignalOwnerIdentity {
        self.binding.owner()
    }

    fn append(
        &self,
        journal: SignalDurableJournal,
        bytes: &[u8],
        digest: [u8; 32],
    ) -> SignalPublicationObservation {
        let mut cut = self.records.lock().unwrap();
        let records = match journal {
            SignalDurableJournal::Definitions => &mut cut.definitions,
            SignalDurableJournal::Advances => &mut cut.advances,
        };
        let position = records
            .iter()
            .position(|record| record.as_ref() == bytes)
            .unwrap_or_else(|| {
                records.push(ExecutionImmutableBytes::from_external_bytes(Arc::new(
                    bytes.to_vec().into_boxed_slice(),
                )));
                records.len() - 1
            });
        SignalPublicationObservation::Finished(SignalPublicationCompletion::committed(
            journal,
            NonZeroU64::new(position as u64 + 1).unwrap(),
            digest,
        ))
    }
}

impl ReadCut {
    fn records(&self, journal: SignalDurableJournal) -> &[ExecutionImmutableBytes] {
        match journal {
            SignalDurableJournal::Definitions => &self.definitions,
            SignalDurableJournal::Advances => &self.advances,
        }
    }
}

impl SignalDurableReadSource for ReadCut {
    fn owner(&self) -> DurableSignalOwnerIdentity {
        self.owner
    }

    fn identity_contribution(&self) -> SignalRecordedIdentityContribution {
        SignalRecordedIdentityContribution::empty(self.owner)
    }

    fn frontier(
        &self,
        journal: SignalDurableJournal,
        _: &ExecutionRequest<'_, '_>,
    ) -> Result<u64, SignalDurableMediumDenial> {
        Ok(self.records(journal).len() as u64)
    }

    fn read(
        &self,
        journal: SignalDurableJournal,
        position: u64,
        _: &ExecutionRequest<'_, '_>,
    ) -> Result<ExecutionImmutableBytes, SignalDurableMediumDenial> {
        let index = position
            .checked_sub(1)
            .and_then(|index| usize::try_from(index).ok());
        index
            .and_then(|index| self.records(journal).get(index))
            .cloned()
            .ok_or(SignalDurableMediumDenial::Unavailable)
    }
}

impl SignalDurableMedium for MemorySignalJournal {
    fn binding(&self) -> &SignalDurableHomeBinding {
        &self.binding
    }

    fn owner_admission_registry(&self) -> &SignalDurableOwnerAdmissionRegistry {
        &self.admission
    }

    fn publication_task_posture(&self) -> SignalPublicationTaskPosture {
        SignalPublicationTaskPosture::Terminal
    }

    fn capture_recovery_source(
        &self,
        _: &ExecutionRequest<'_, '_>,
    ) -> Result<Box<dyn SignalDurableReadSource>, SignalDurableMediumDenial> {
        Ok(Box::new(self.records.lock().unwrap().clone()))
    }

    fn advance_definition(
        &self,
        artifact: &SignalDefinitionTransitionArtifact,
        _: &ExecutionRequest<'_, '_>,
    ) -> SignalPublicationObservation {
        self.append(
            SignalDurableJournal::Definitions,
            artifact.as_bytes(),
            artifact.digest(),
        )
    }

    fn advance_branch(
        &self,
        artifact: &SignalBranchAdvanceArtifact,
        _: &ExecutionRequest<'_, '_>,
    ) -> SignalPublicationObservation {
        self.append(
            SignalDurableJournal::Advances,
            artifact.as_bytes(),
            artifact.digest(),
        )
    }

    fn retry_definition_after_no_effect(
        &self,
        _: &SignalDefinitionTransitionArtifact,
        _: &ProvenNoEffectPublication<SignalNoEffectOriginal>,
        _: &ExecutionRequest<'_, '_>,
    ) -> SignalPublicationObservation {
        panic!("the in-memory journal never refuses a definition")
    }

    fn retry_branch_after_no_effect(
        &self,
        _: &SignalBranchAdvanceArtifact,
        _: &ProvenNoEffectPublication<SignalNoEffectOriginal>,
        _: &ExecutionRequest<'_, '_>,
    ) -> SignalPublicationObservation {
        panic!("the in-memory journal never refuses a branch advance")
    }

    fn retire(&self, _: &ExecutionRequest<'_, '_>) -> Result<(), SignalDurableMediumDenial> {
        Ok(())
    }
}
