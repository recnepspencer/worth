//! User guidance for cleanup, storage, and custody-specific close refusals.
use worth_query_execution::facade::primary_graph::{
    WorthQueryOriginalOperationDenial as Original, WorthQueryOutputReadCloseDenial as OutputRead,
};
use worth_query_execution::facade::product::WorthQueryProductBranchOwnerCleanupDenial as Owner;
use worth_query_execution::facade::query_obligations::QueryObligationDenial as Obligation;
use worth_query_publication::facade::application_entry::WorthQueryOperationCloseDenial;

use crate::session::SessionResourceCloseDenial;

use super::request::{BUSY, INTERNAL, STORAGE, UNSUPPORTED, VERSION_MISMATCH};
use super::summary::{WorthQueryRefusalSummary as Summary, WorthQueryUserFacingRefusal};

impl WorthQueryUserFacingRefusal for WorthQueryOperationCloseDenial {
    fn user_summary(&self) -> Summary {
        let summary = match self {
            Self::Original(original) => match original.as_ref() {
                Original::Obligation(cause) => match cause {
                    Obligation::UnsupportedVersion(_) => VERSION_MISMATCH,
                    Obligation::MalformedFrame
                    | Obligation::Checksum
                    | Obligation::PrefixMismatch
                    | Obligation::Storage(_) => STORAGE,
                    _ => return Summary::from_denial(cause),
                },
                Original::ForeignHome
                | Original::StaleIncarnation
                | Original::OwnershipMaterialUnavailable => INTERNAL,
                _ => return Summary::from_denial(self),
            },
            Self::OutputRead(
                OutputRead::NativePublicationRetained | OutputRead::ProducerRecoveryRetained,
            ) => BUSY,
            Self::Owner(
                Owner::CleanupUnavailable
                | Owner::WorldHistoryUnavailable
                | Owner::RelationalOwnerDenied
                | Owner::SignalOwnerDenied
                | Owner::SignalObservation(_)
                | Owner::DurableSignalRetirementRequired,
            )
            | Self::FreshRequestMismatch => INTERNAL,
            Self::DeferredFixedCompletionUnsupported { .. } => UNSUPPORTED,
            _ => return Summary::from_denial(self),
        };
        summary.with_report(self)
    }
}

impl WorthQueryUserFacingRefusal for SessionResourceCloseDenial {
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self)
    }
}
