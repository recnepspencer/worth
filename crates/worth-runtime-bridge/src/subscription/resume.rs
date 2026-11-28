use crate::canonical_digest::canonical_digest;

use std::sync::Arc;

use super::{
    BridgeActiveSubscription, BridgeActiveSubscriptionIdentity, BridgeAdmittedSubscriptionIdentity,
    BridgeRetainedSubscriptionResumeBasis, BridgeSubscriptionBasisIdentity,
    BridgeSubscriptionCheckpoint, BridgeSubscriptionCheckpointIdentity,
    BridgeSubscriptionConsumerContractIdentity, BridgeSubscriptionCounters,
    BridgeSubscriptionDeliveryCostProfileIdentity, BridgeSubscriptionDeliveryFamilyIdentity,
    BridgeSubscriptionDeliveryWindowIdentity, BridgeSubscriptionDuplicateReplayPolicyKind,
    BridgeSubscriptionResumeAdmissionIdentity,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeSubscriptionResumeAdmissionRejectionKind {
    ActiveSubscriptionMismatch,
    AdmittedSubscriptionMismatch,
    BasisMismatch,
    CostProfileMismatch,
    ConsumerContractMismatch,
    UnsealedStreamCheckpointNotAccepted,
    CheckpointTruncated,
    PreviewDiscardedCheckpointNotAccepted,
}

impl BridgeSubscriptionResumeAdmissionRejectionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ActiveSubscriptionMismatch => "active_subscription_mismatch",
            Self::AdmittedSubscriptionMismatch => "admitted_subscription_mismatch",
            Self::BasisMismatch => "basis_mismatch",
            Self::CostProfileMismatch => "cost_profile_mismatch",
            Self::ConsumerContractMismatch => "consumer_contract_mismatch",
            Self::UnsealedStreamCheckpointNotAccepted => "unsealed_stream_checkpoint_not_accepted",
            Self::CheckpointTruncated => "checkpoint_truncated",
            Self::PreviewDiscardedCheckpointNotAccepted => {
                "preview_discarded_checkpoint_not_accepted"
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeSubscriptionResumeAdmissionRejection {
    rejection_kind: BridgeSubscriptionResumeAdmissionRejectionKind,
    counters: BridgeSubscriptionCounters,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgeSubscriptionResumeAdmissionRejection {
    fn new(rejection_kind: BridgeSubscriptionResumeAdmissionRejectionKind) -> Self {
        let canonical_basis = Arc::<str>::from(format!(
            "bridge-subscription-resume-admission-rejection|kind={}",
            rejection_kind.as_str()
        ));
        let digest = canonical_digest(&canonical_basis)
            .for_domain("bridge-subscription-resume-admission-rejection");
        Self {
            rejection_kind,
            counters: BridgeSubscriptionCounters::from_resume_admission_rejection(
                matches!(
                    rejection_kind,
                    BridgeSubscriptionResumeAdmissionRejectionKind::UnsealedStreamCheckpointNotAccepted
                ),
                matches!(
                    rejection_kind,
                    BridgeSubscriptionResumeAdmissionRejectionKind::CheckpointTruncated
                ),
            ),
            canonical_basis,
            digest: Arc::from(digest),
        }
    }

    pub fn rejection_kind(&self) -> BridgeSubscriptionResumeAdmissionRejectionKind {
        self.rejection_kind
    }

    pub fn counters(&self) -> &BridgeSubscriptionCounters {
        &self.counters
    }

    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeSubscriptionResumeAdmission {
    resume_admission_identity: BridgeSubscriptionResumeAdmissionIdentity,
    checkpoint_identity: BridgeSubscriptionCheckpointIdentity,
    active_subscription_identity: BridgeActiveSubscriptionIdentity,
    admitted_subscription_identity: BridgeAdmittedSubscriptionIdentity,
    basis_identity: BridgeSubscriptionBasisIdentity,
    delivery_family_identity: BridgeSubscriptionDeliveryFamilyIdentity,
    delivery_window_identity: BridgeSubscriptionDeliveryWindowIdentity,
    delivery_window_sequence: u64,
    cost_profile_identity: BridgeSubscriptionDeliveryCostProfileIdentity,
    consumer_contract_identity: BridgeSubscriptionConsumerContractIdentity,
    acknowledged_canonical_sequence: usize,
    expected_next_canonical_sequence: usize,
    acknowledged_prefix_digest: Arc<str>,
    duplicate_replay_policy_kind: BridgeSubscriptionDuplicateReplayPolicyKind,
    counters: BridgeSubscriptionCounters,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgeSubscriptionResumeAdmission {
    pub(crate) fn admit(
        active_subscription: &BridgeActiveSubscription,
        checkpoint: &BridgeSubscriptionCheckpoint,
    ) -> Result<Self, BridgeSubscriptionResumeAdmissionRejection> {
        if checkpoint.active_subscription_identity()
            != active_subscription.active_subscription_identity()
        {
            return Err(BridgeSubscriptionResumeAdmissionRejection::new(
                BridgeSubscriptionResumeAdmissionRejectionKind::ActiveSubscriptionMismatch,
            ));
        }
        let admitted = active_subscription.activation_ready().admitted();
        if checkpoint.admitted_subscription_identity() != admitted.admitted_subscription_identity()
        {
            return Err(BridgeSubscriptionResumeAdmissionRejection::new(
                BridgeSubscriptionResumeAdmissionRejectionKind::AdmittedSubscriptionMismatch,
            ));
        }
        if checkpoint.basis_identity() != admitted.basis_binding().basis_identity() {
            return Err(BridgeSubscriptionResumeAdmissionRejection::new(
                BridgeSubscriptionResumeAdmissionRejectionKind::BasisMismatch,
            ));
        }
        if checkpoint.cost_profile_identity()
            != active_subscription.cost_profile().cost_profile_identity()
        {
            return Err(BridgeSubscriptionResumeAdmissionRejection::new(
                BridgeSubscriptionResumeAdmissionRejectionKind::CostProfileMismatch,
            ));
        }
        if checkpoint.consumer_contract_identity()
            != active_subscription
                .consumer_contract()
                .consumer_contract_identity()
        {
            return Err(BridgeSubscriptionResumeAdmissionRejection::new(
                BridgeSubscriptionResumeAdmissionRejectionKind::ConsumerContractMismatch,
            ));
        }

        let expected_next_canonical_sequence = checkpoint
            .acknowledged_canonical_sequence()
            .saturating_add(1);
        let duplicate_replay_policy_kind = checkpoint.duplicate_replay_policy().policy_kind();
        let canonical_basis = Arc::<str>::from(format!(
            "bridge-subscription-resume-admission|checkpoint={}|active={}|admitted={}|basis={}|family={}|window={}|window-sequence={}|cost={}|consumer={}|ack-sequence={}|next-sequence={}|ack-prefix={}|duplicate-policy={}",
            checkpoint.checkpoint_identity().as_str(),
            checkpoint.active_subscription_identity().as_str(),
            checkpoint.admitted_subscription_identity().as_str(),
            checkpoint.basis_identity().as_str(),
            checkpoint.delivery_family_identity().as_str(),
            checkpoint.delivery_window_identity().as_str(),
            checkpoint.delivery_window_sequence(),
            checkpoint.cost_profile_identity().as_str(),
            checkpoint.consumer_contract_identity().as_str(),
            checkpoint.acknowledged_canonical_sequence(),
            expected_next_canonical_sequence,
            checkpoint.acknowledged_prefix_digest(),
            duplicate_replay_policy_kind.as_str(),
        ));
        let digest = canonical_digest(&canonical_basis);
        Ok(Self {
            resume_admission_identity:
                BridgeSubscriptionResumeAdmissionIdentity::admit_bridge_owned(
                    digest.for_domain("bridge-subscription-resume-admission-id"),
                ),
            checkpoint_identity: checkpoint.checkpoint_identity().clone(),
            active_subscription_identity: checkpoint.active_subscription_identity().clone(),
            admitted_subscription_identity: checkpoint.admitted_subscription_identity().clone(),
            basis_identity: checkpoint.basis_identity().clone(),
            delivery_family_identity: checkpoint.delivery_family_identity().clone(),
            delivery_window_identity: checkpoint.delivery_window_identity().clone(),
            delivery_window_sequence: checkpoint.delivery_window_sequence(),
            cost_profile_identity: checkpoint.cost_profile_identity().clone(),
            consumer_contract_identity: checkpoint.consumer_contract_identity().clone(),
            acknowledged_canonical_sequence: checkpoint.acknowledged_canonical_sequence(),
            expected_next_canonical_sequence,
            acknowledged_prefix_digest: Arc::from(
                checkpoint.acknowledged_prefix_digest().to_owned(),
            ),
            duplicate_replay_policy_kind,
            counters: BridgeSubscriptionCounters::from_resume_admission(),
            canonical_basis,
            digest: Arc::from(digest.for_domain("bridge-subscription-resume-admission")),
        })
    }

    pub(crate) fn from_retained_resume_basis(
        active_subscription: &BridgeActiveSubscription,
        retained_basis: &BridgeRetainedSubscriptionResumeBasis,
    ) -> Result<Self, super::BridgeSubscriptionResumeBasisRejection> {
        if retained_basis.active_subscription_identity()
            != active_subscription.active_subscription_identity().as_str()
        {
            return Err(super::BridgeSubscriptionResumeBasisRejection::new(
                super::BridgeSubscriptionResumeBasisRejectionKind::ActiveSubscriptionMismatch,
            ));
        }
        let admitted = active_subscription.activation_ready().admitted();
        if retained_basis.admitted_subscription_identity()
            != admitted.admitted_subscription_identity().as_str()
        {
            return Err(super::BridgeSubscriptionResumeBasisRejection::new(
                super::BridgeSubscriptionResumeBasisRejectionKind::AdmittedSubscriptionMismatch,
            ));
        }
        if retained_basis.basis_identity() != admitted.basis_binding().basis_identity().as_str() {
            return Err(super::BridgeSubscriptionResumeBasisRejection::new(
                super::BridgeSubscriptionResumeBasisRejectionKind::BasisMismatch,
            ));
        }
        if retained_basis.cost_profile_identity()
            != active_subscription
                .cost_profile()
                .cost_profile_identity()
                .as_str()
        {
            return Err(super::BridgeSubscriptionResumeBasisRejection::new(
                super::BridgeSubscriptionResumeBasisRejectionKind::CostProfileMismatch,
            ));
        }
        if retained_basis.consumer_contract_identity()
            != active_subscription
                .consumer_contract()
                .consumer_contract_identity()
                .as_str()
        {
            return Err(super::BridgeSubscriptionResumeBasisRejection::new(
                super::BridgeSubscriptionResumeBasisRejectionKind::ConsumerContractMismatch,
            ));
        }

        let canonical_basis = Arc::<str>::from(format!(
            "bridge-subscription-resume-admission|checkpoint={}|active={}|admitted={}|basis={}|family={}|window={}|window-sequence={}|cost={}|consumer={}|ack-sequence={}|next-sequence={}|ack-prefix={}|duplicate-policy={}",
            retained_basis.checkpoint_identity(),
            retained_basis.active_subscription_identity(),
            retained_basis.admitted_subscription_identity(),
            retained_basis.basis_identity(),
            retained_basis.delivery_family_identity(),
            retained_basis.delivery_window_identity(),
            retained_basis.delivery_window_sequence(),
            retained_basis.cost_profile_identity(),
            retained_basis.consumer_contract_identity(),
            retained_basis.acknowledged_canonical_sequence(),
            retained_basis.expected_next_canonical_sequence(),
            retained_basis.acknowledged_prefix_digest(),
            retained_basis.duplicate_replay_policy_kind().as_str(),
        ));
        let digest = canonical_digest(&canonical_basis);
        Ok(Self {
            resume_admission_identity:
                BridgeSubscriptionResumeAdmissionIdentity::admit_bridge_owned(
                    digest.for_domain("bridge-subscription-resume-admission-id"),
                ),
            checkpoint_identity: BridgeSubscriptionCheckpointIdentity::admit_bridge_owned(
                retained_basis.checkpoint_identity().to_owned(),
            ),
            active_subscription_identity: BridgeActiveSubscriptionIdentity::admit_bridge_owned(
                retained_basis.active_subscription_identity().to_owned(),
            ),
            admitted_subscription_identity: BridgeAdmittedSubscriptionIdentity::admit_bridge_owned(
                retained_basis.admitted_subscription_identity().to_owned(),
            ),
            basis_identity: BridgeSubscriptionBasisIdentity::admit_bridge_owned(
                retained_basis.basis_identity().to_owned(),
            ),
            delivery_family_identity: BridgeSubscriptionDeliveryFamilyIdentity::admit_bridge_owned(
                retained_basis.delivery_family_identity().to_owned(),
            ),
            delivery_window_identity: BridgeSubscriptionDeliveryWindowIdentity::admit_bridge_owned(
                retained_basis.delivery_window_identity().to_owned(),
            ),
            delivery_window_sequence: retained_basis.delivery_window_sequence(),
            cost_profile_identity:
                BridgeSubscriptionDeliveryCostProfileIdentity::admit_bridge_owned(
                    retained_basis.cost_profile_identity().to_owned(),
                ),
            consumer_contract_identity:
                BridgeSubscriptionConsumerContractIdentity::admit_bridge_owned(
                    retained_basis.consumer_contract_identity().to_owned(),
                ),
            acknowledged_canonical_sequence: retained_basis.acknowledged_canonical_sequence(),
            expected_next_canonical_sequence: retained_basis.expected_next_canonical_sequence(),
            acknowledged_prefix_digest: Arc::from(
                retained_basis.acknowledged_prefix_digest().to_owned(),
            ),
            duplicate_replay_policy_kind: retained_basis.duplicate_replay_policy_kind(),
            counters: BridgeSubscriptionCounters::from_resume_admission(),
            canonical_basis,
            digest: Arc::from(digest.for_domain("bridge-subscription-resume-admission")),
        })
    }

    pub fn resume_admission_identity(&self) -> &BridgeSubscriptionResumeAdmissionIdentity {
        &self.resume_admission_identity
    }

    pub fn checkpoint_identity(&self) -> &BridgeSubscriptionCheckpointIdentity {
        &self.checkpoint_identity
    }

    pub fn active_subscription_identity(&self) -> &BridgeActiveSubscriptionIdentity {
        &self.active_subscription_identity
    }

    pub fn admitted_subscription_identity(&self) -> &BridgeAdmittedSubscriptionIdentity {
        &self.admitted_subscription_identity
    }

    pub fn basis_identity(&self) -> &BridgeSubscriptionBasisIdentity {
        &self.basis_identity
    }

    pub fn delivery_family_identity(&self) -> &BridgeSubscriptionDeliveryFamilyIdentity {
        &self.delivery_family_identity
    }

    pub fn delivery_window_identity(&self) -> &BridgeSubscriptionDeliveryWindowIdentity {
        &self.delivery_window_identity
    }

    pub fn delivery_window_sequence(&self) -> u64 {
        self.delivery_window_sequence
    }

    pub fn cost_profile_identity(&self) -> &BridgeSubscriptionDeliveryCostProfileIdentity {
        &self.cost_profile_identity
    }

    pub fn consumer_contract_identity(&self) -> &BridgeSubscriptionConsumerContractIdentity {
        &self.consumer_contract_identity
    }

    pub fn acknowledged_canonical_sequence(&self) -> usize {
        self.acknowledged_canonical_sequence
    }

    pub fn expected_next_canonical_sequence(&self) -> usize {
        self.expected_next_canonical_sequence
    }

    pub fn acknowledged_prefix_digest(&self) -> &str {
        self.acknowledged_prefix_digest.as_ref()
    }

    pub fn duplicate_replay_policy_kind(&self) -> BridgeSubscriptionDuplicateReplayPolicyKind {
        self.duplicate_replay_policy_kind
    }

    pub fn counters(&self) -> &BridgeSubscriptionCounters {
        &self.counters
    }

    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }
}
