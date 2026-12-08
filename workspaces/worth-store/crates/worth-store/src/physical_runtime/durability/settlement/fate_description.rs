//! What each settled mutation fate says about its own stop.
use std::{error::Error, fmt};

use super::{
    PhysicalMutationIndeterminateStage as Stage, PhysicalMutationProvenNoEffectCause as Cause,
};

impl fmt::Display for Cause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::CancelledBeforeGroupSeal => "the mutation was cancelled before its group sealed",
            Self::DeadlineElapsedBeforeGroupSeal => {
                "the mutation deadline elapsed before its group sealed"
            }
            Self::WorkerUnavailableBeforeGroupSeal => {
                "no publication worker was available before the group sealed"
            }
            Self::AdmissionDeniedBeforeGroupSeal => "the commit group did not admit the mutation",
            Self::ScopeConflict => "another root-changing publication is pending",
            Self::SourceChanged => "the published root changed after the mutation was planned",
            Self::RetentionPressure => "retained storage has no room for the mutation",
            Self::WalAppendDidNotStart => "the WAL append failed before writing",
        })
    }
}
impl Error for Cause {}

impl fmt::Display for Stage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::WalAppend => "the mutation stopped during the WAL append",
            Self::WalDurabilityBarrier => "the mutation stopped at the WAL durability barrier",
            Self::DataDispatch => "the mutation stopped while dispatching data",
            Self::DataSettlement => "the mutation stopped while settling data",
            Self::RootPreparation => "the mutation stopped while preparing its root",
            Self::RootReplacement => "the mutation stopped while replacing the root",
            Self::RootNamespaceDurability => {
                "the mutation stopped while making the root namespace durable"
            }
            Self::CurrentRootAdvance => "the mutation stopped while advancing the current root",
            Self::WorkerPanicked => "the publication worker panicked",
            Self::RuntimeUnavailable => "the physical runtime became unavailable",
        })
    }
}
impl Error for Stage {}
