//! Provider-time validation for elevation request and approval windows.

use worth_foundational::facade::{AspectValue, CanonicalTimestamp};
use worth_query_declaration::facade::application_capability::ApplicationCapabilityValidityTimeline;

use super::super::super::super::authorization::{
    WorthQueryElevationApprovalBinding, WorthQueryElevationCloseBinding,
    WorthQueryElevationRequestBinding,
};
use worth_query_execution_contracts::facade::WorthQueryElevationClosureKind;

pub enum WorthQueryElevationCommitCurrentness {
    None,
    Window {
        timeline: ApplicationCapabilityValidityTimeline,
        issued_at: AspectValue,
        expires_at: AspectValue,
    },
    Close {
        timeline: ApplicationCapabilityValidityTimeline,
        expires_at: AspectValue,
        closure_kind: WorthQueryElevationClosureKind,
    },
}

impl WorthQueryElevationCommitCurrentness {
    pub(in crate::domain_computation::primary_graph::application_attempt) fn request(
        binding: &WorthQueryElevationRequestBinding,
    ) -> Self {
        Self::new(binding)
    }

    pub(in crate::domain_computation::primary_graph::application_attempt) fn approval(
        binding: &WorthQueryElevationApprovalBinding,
    ) -> Self {
        Self::new(binding.requested())
    }

    pub(in crate::domain_computation::primary_graph::application_attempt) fn close(
        binding: &WorthQueryElevationCloseBinding,
    ) -> Self {
        Self::Close {
            timeline: binding.approved().request_binding().supporting().timeline(),
            expires_at: binding.approved().expires_at().clone(),
            closure_kind: binding.closure_kind(),
        }
    }

    fn new(binding: &WorthQueryElevationRequestBinding) -> Self {
        Self::Window {
            timeline: binding.supporting().timeline(),
            issued_at: binding.issued_at().clone(),
            expires_at: binding.expires_at().clone(),
        }
    }

    pub fn remains_current_at(&self, admitted_at: CanonicalTimestamp) -> bool {
        let timeline = match self {
            Self::None => return true,
            Self::Window { timeline, .. } | Self::Close { timeline, .. } => *timeline,
        };
        let micros_per_unit = match timeline {
            ApplicationCapabilityValidityTimeline::UnixEpochSeconds => 1_000_000,
            ApplicationCapabilityValidityTimeline::UnixEpochMilliseconds => 1_000,
            ApplicationCapabilityValidityTimeline::UtcTimestamp
            | ApplicationCapabilityValidityTimeline::LocalDate => return false,
        };
        let Ok(micros) = u64::try_from(admitted_at.micros_since_unix_epoch) else {
            return false;
        };
        let now = micros / micros_per_unit;
        match self {
            Self::None => true,
            Self::Window {
                issued_at,
                expires_at,
                ..
            } => matches!(
                (issued_at, expires_at),
                (AspectValue::UInt64(start), AspectValue::UInt64(end))
                    if *start <= now && now < *end
            ),
            Self::Close {
                expires_at,
                closure_kind,
                ..
            } => {
                matches!(
                    (expires_at, closure_kind),
                    (
                        AspectValue::UInt64(end),
                        WorthQueryElevationClosureKind::Revoked,
                    ) if now < *end
                ) || matches!(
                    (expires_at, closure_kind),
                    (
                        AspectValue::UInt64(end),
                        WorthQueryElevationClosureKind::Expired,
                    ) if now >= *end
                )
            }
        }
    }
}
#[cfg(test)]
#[path = "elevation_currentness_inline_type_budget.rs"]
pub mod inline_type_budget;
