//! Postcommit source facts and any posting continuation retained with them.
use crate::domain_computation::primary_graph::application_attempt::fact::postcommit_currentness::{
    FailedRebase, OwnEffectOnReads, RebaseVerificationFailure,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RebasedSourceFacts {
    Exact(crate::domain_computation::primary_graph::application_attempt::fact::payload::FactPayload),
    Cached {
        posting_continuation: Option<crate::domain_computation::primary_graph::output_lineage::invalidation::PostingContinuation>,
        facts: crate::domain_computation::primary_graph::application_attempt::fact::payload::FactPayload,
        payload_bytes: u64,
        ordinals: std::sync::Arc<worth_execution::ExecutionArray<Option<usize>>>,
        superseded_count: usize,
    },
    SupersededByOwnEffect {
        facts: crate::domain_computation::primary_graph::application_attempt::fact::payload::FactPayload,
        ordinals: std::sync::Arc<[usize]>,
    },
    VerificationRequired {
        reason: RebaseVerificationFailure,
        own_effect: OwnEffectOnReads,
    },
}

impl RebasedSourceFacts {
    pub(crate) fn posting_continuation(
        &self,
    ) -> Option<
        crate::domain_computation::primary_graph::output_lineage::invalidation::PostingContinuation,
    > {
        match self {
            Self::Cached {
                posting_continuation,
                ..
            } => posting_continuation.clone(),
            _ => None,
        }
    }

    pub(crate) fn payload_bytes(&self) -> Option<u64> {
        match self {
            Self::Cached { payload_bytes, .. } => Some(*payload_bytes),
            _ => None,
        }
    }

    pub fn retained(
        &self,
    ) -> Result<
        crate::domain_computation::primary_graph::application_attempt::fact::payload::FactPayload,
        FailedRebase,
    > {
        match self {
            Self::Exact(facts)
            | Self::Cached { facts, .. }
            | Self::SupersededByOwnEffect { facts, .. } => Ok(facts.clone()),
            Self::VerificationRequired { reason, own_effect } => Err(FailedRebase {
                reason: reason.clone(),
                own_effect: *own_effect,
            }),
        }
    }

    pub fn retain_exact(
        &self,
    ) -> Option<
        crate::domain_computation::primary_graph::application_attempt::fact::payload::FactPayload,
    > {
        self.retained().ok()
    }

    pub fn superseded_by_own_effect(&self) -> impl Iterator<Item = usize> + '_ {
        let (full, selected): (Option<&[usize]>, Option<&[Option<usize>]>) = match self {
            Self::Cached {
                ordinals,
                superseded_count,
                ..
            } => (None, (*superseded_count > 0).then(|| ordinals.elements())),
            Self::SupersededByOwnEffect { ordinals, .. } => (Some(ordinals.as_ref()), None),
            Self::Exact(_) | Self::VerificationRequired { .. } => (None, None),
        };
        full.into_iter().flatten().copied().chain(
            selected
                .into_iter()
                .flatten()
                .filter_map(|ordinal| *ordinal),
        )
    }
}

mod court_doors_for_test;
