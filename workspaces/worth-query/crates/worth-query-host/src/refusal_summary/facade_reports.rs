//! Disclosure-safe projection of the operator report carried by facade denials.
use super::{WorthQueryRefusalSummary as Summary, WorthQueryUserFacingRefusal};

macro_rules! report_summaries {
    ($($denial:ty),+ $(,)?) => {$(
        impl WorthQueryUserFacingRefusal for $denial {
            fn user_summary(&self) -> Summary {
                Summary::from_denial(self)
            }
        }
    )+};
}

report_summaries!(
    crate::facade::application_naming::AggregateGroupNamingDenial,
    crate::facade::ApplicationHomeCheckpointDenial,
    crate::facade::ApplicationHomeCloseDenial,
    crate::facade::branches::BranchProtectionDenial,
    crate::facade::forks::ForkDenial,
    crate::facade::GestureRecoveryDenial,
    crate::facade::historical_cursor::HistoricalReadDenial,
    crate::facade::HomeCustodyReadmissionDenial,
    crate::facade::application_naming::LineageNameDenial,
    crate::facade::world_management::ProductExactHistoryDenial,
    crate::facade::QueryHomeSignalProgramPreparationDenial,
    crate::facade::world_management::RetentionPortDenial,
    crate::facade::RuntimeWorldCloseDenial,
    crate::facade::world_management::RuntimeWorldRecoveryRequestDenial,
    crate::facade::world_management::RuntimeWorldRetainedBranchAdmissionDenial,
    crate::facade::branches::WorthQueryChangeStreamDenial,
    crate::facade::audit::WorthQueryHistoryPaginationDenial,
    crate::facade::audit::WorthQueryPreviewBranchDivergenceDenial,
    crate::facade::program_transition::WorthQueryProgramTransitionConfigDenial,
    crate::facade::world_management::WorthQueryRetainedBranchForkDenial,
);

#[cfg(feature = "schedules")]
report_summaries!(
    crate::facade::SessionLiveClockDenial,
    crate::facade::temporal_contribution::WorthQueryDesktopClockAdvanceDenial,
    crate::facade::temporal_contribution::WorthQueryDesktopTemporalInstallationDenial,
    crate::facade::temporal_contribution::WorthQueryRecurringFireDenial,
    crate::facade::temporal_contribution::WorthQueryRecurringNodeDenial,
    crate::facade::temporal_contribution::WorthQueryTemporalCatchUpClockStop,
);

macro_rules! classified_summaries {
    ($category:ident; $($denial:ty),+ $(,)?) => {$(
        impl WorthQueryUserFacingRefusal for $denial {
            fn user_summary(&self) -> Summary {
                Summary::of(super::WorthQueryRefusalCategory::$category)
            }
        }
    )+};
}

classified_summaries!(Conflict;
    crate::facade::application_naming::ExecutionNamingDenial,
    crate::facade::QueryHomeProgramActivationDenial,
    crate::facade::home_program_transition::QueryHomeProgramTransitionSourceDenial,
    crate::facade::home_program_transition::QueryHomeWorkflowDispositionDenial,
    crate::facade::application_naming::WorthQueryDecisionNameDenial,
    crate::facade::application_naming::WorthQueryOutputNameDenial,
    crate::facade::writeback::WorthQueryResourceWritebackDenial,
);

#[cfg(feature = "schedules")]
classified_summaries!(Internal;
    crate::facade::temporal_contribution::WorthQueryTemporalInvocationFailure,
);

classified_summaries!(Storage;
    crate::facade::WorthQueryApplicationHomeDiscardDenial,
    crate::facade::ApplicationHomeQueryRootDenial,
    crate::facade::storage::ApplicationHomeScrubDenial,
    crate::facade::storage::BlobFacadeDenial,
);

classified_summaries!(Unavailable;
    crate::facade::BridgePreviewSubscriptionDenial,
    crate::facade::application_naming::CustomInvariantNameReadDenial,
    crate::facade::application_naming::ExecutionNameReadDenial,
    crate::facade::inspect::InspectDenial,
    crate::facade::home_program_transition::WorkflowAdoptionReadDenial,
    crate::facade::WorthQueryRetainedStorageDiagnosticsDenial,
    crate::facade::WorthQuerySignalRuntimeDiagnosticsDenial,
);

classified_summaries!(Validation;
    crate::facade::ordered_index::WorthQueryStockIndexDenial,
    crate::facade::application_naming::ApplicationNameDiscriminatorDecodeDenial,
    crate::facade::application_naming::NameBirthDecodeDenial,
    crate::facade::application_naming::NameSelectionDenial,
    crate::facade::application_naming::OccurrencePathDenial,
    crate::facade::application_naming::StoredNameDenial,
    crate::facade::WorthQueryAftermathInstallationDenial,
    crate::facade::WorthQueryApplicationOperationInstallationDenial,
    crate::facade::WorthQueryApplicationQueryInstallationDenial,
    crate::facade::WorthQueryDomainRefusalDenial,
    crate::facade::WorthQueryGraphObligationAdoptionDenial,
    crate::facade::WorthQueryInstalledApplicationSchemaDenial,
    crate::facade::program_transition::WorthQueryProgramTransitionDeclarationDenial,
);

#[cfg(feature = "schedules")]
classified_summaries!(Validation;
    crate::facade::temporal_contribution::DeltaThresholdSpecDenial,
    crate::facade::temporal_contribution::WorthQueryPortableFamilyIdentityDenial,
    crate::facade::temporal_contribution::WorthQuerySemanticTruthDependencyDenial,
);

use super::request::{ALREADY_DONE, BUSY, INTERNAL, MISSING_ITEM, PERMISSION};
use super::WorthQueryRefusalCategory as Category;
#[cfg(feature = "gestures-undo")]
use crate::facade::workspace::WorthQueryFeatureRefreshFailure;
use crate::facade::{
    application_naming::{ExecutionNameResolveDenial, NameResolutionDenial},
    branches::CompleteRefused,
    HomeWorldAccessDenial, ManagedComputeDenial, RuntimeWorldServiceDenial,
    UnadmittedHomeQueryCustodyRefused, WorthQueryApplicationHomeOpeningCloseRefused,
    WorthQueryBackgroundDenial, WorthQueryPreviewAdoptFailure, WorthQueryPreviewDiscardFailure,
};
#[cfg(feature = "workflows")]
use crate::facade::{
    WorthQuerySessionWorkflowBirthDenial, WorthQuerySessionWorkflowOperationDenial,
    WorthQueryWorkflowHomeBindingRefused,
};
use std::fmt::Debug;
use worth_execution::report::Reportable;
#[cfg(feature = "workflows")]
use worth_query_declaration::facade::application_program::ApplicationWorkflowSpec;
use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationSchemaComposition,
};

impl<S> WorthQueryUserFacingRefusal for CompleteRefused<S> {
    fn user_summary(&self) -> Summary {
        match self {
            Self::NotSubmitted(_, denial) | Self::NotSettled(_, denial) => denial.user_summary(),
        }
    }
}

impl<K, O> WorthQueryUserFacingRefusal for NameResolutionDenial<K, O> {
    fn user_summary(&self) -> Summary {
        Summary::of(Category::Conflict)
    }
}

impl<K, O> WorthQueryUserFacingRefusal for ExecutionNameResolveDenial<K, O> {
    fn user_summary(&self) -> Summary {
        Summary::of(Category::Conflict)
    }
}

impl<D: WorthQueryUserFacingRefusal> WorthQueryUserFacingRefusal for HomeWorldAccessDenial<D> {
    fn user_summary(&self) -> Summary {
        match self {
            Self::ForeignSession => PERMISSION,
            Self::Execution(denial) => denial.user_summary(),
            Self::World(denial) => denial.user_summary(),
        }
    }
}

impl<D: Reportable> WorthQueryUserFacingRefusal for RuntimeWorldServiceDenial<D> {
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self)
    }
}

impl<D: Debug + Send + Sync + 'static> WorthQueryUserFacingRefusal for ManagedComputeDenial<D> {
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self)
    }
}

impl<S: ApplicationSchemaComposition + 'static, P: 'static> WorthQueryUserFacingRefusal
    for WorthQueryApplicationHomeOpeningCloseRefused<S, P>
{
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self)
    }
}

impl<S: ApplicationSchemaComposition, P> WorthQueryUserFacingRefusal
    for UnadmittedHomeQueryCustodyRefused<S, P>
{
    fn user_summary(&self) -> Summary {
        Summary::of(Category::Storage)
    }
}

impl<D: WorthQueryUserFacingRefusal> WorthQueryUserFacingRefusal for WorthQueryBackgroundDenial<D> {
    fn user_summary(&self) -> Summary {
        match self {
            Self::HomeClosed => MISSING_ITEM,
            Self::Denied(denial) => denial.user_summary(),
            Self::Busy | Self::Stopped => BUSY,
            Self::Panicked => INTERNAL,
            Self::AlreadyTaken => ALREADY_DONE,
        }
    }
}

#[cfg(feature = "gestures-undo")]
impl<S: ApplicationSchema, D: WorthQueryUserFacingRefusal> WorthQueryUserFacingRefusal
    for WorthQueryFeatureRefreshFailure<'_, S, D>
{
    fn user_summary(&self) -> Summary {
        self.denial().user_summary()
    }
}

impl<S: ApplicationSchema> WorthQueryUserFacingRefusal for WorthQueryPreviewAdoptFailure<'_, S> {
    fn user_summary(&self) -> Summary {
        self.denial().user_summary()
    }
}

impl<S: ApplicationSchema> WorthQueryUserFacingRefusal for WorthQueryPreviewDiscardFailure<'_, S> {
    fn user_summary(&self) -> Summary {
        self.denial().user_summary()
    }
}

#[cfg(feature = "workflows")]
impl<D: WorthQueryUserFacingRefusal> WorthQueryUserFacingRefusal
    for WorthQuerySessionWorkflowBirthDenial<D>
{
    fn user_summary(&self) -> Summary {
        match self {
            Self::WorkflowNotRetained => MISSING_ITEM,
            Self::Preparation(denial) => Summary::from_denial(denial),
            Self::Binding(denial) => Summary::from_denial(denial),
            Self::Run(denial) => denial.user_summary(),
            Self::Instance(denial) => Summary::from_denial(denial),
        }
    }
}

#[cfg(feature = "workflows")]
impl<D: WorthQueryUserFacingRefusal> WorthQueryUserFacingRefusal
    for WorthQuerySessionWorkflowOperationDenial<D>
{
    fn user_summary(&self) -> Summary {
        match self {
            Self::WorkflowNotRetained => MISSING_ITEM,
            Self::Binding(denial) => Summary::from_denial(denial),
            Self::Run(denial) => denial.user_summary(),
        }
    }
}

#[cfg(feature = "workflows")]
impl<S: ApplicationSchema, Spec: ApplicationWorkflowSpec<Schema = S>, P> WorthQueryUserFacingRefusal
    for WorthQueryWorkflowHomeBindingRefused<S, Spec, P>
{
    fn user_summary(&self) -> Summary {
        Summary::from_denial(self.denial())
    }
}

impl WorthQueryUserFacingRefusal for crate::facade::checkpoint_recovery::RelationalRecoveryStop {
    fn user_summary(&self) -> Summary {
        Summary::of(match self {
            Self::Allocation(_) => Category::Capacity,
            Self::Request(_) => Category::Interrupted,
            Self::AdmissionImage(_) | Self::Durability(_) | Self::Content(_) => Category::Storage,
        })
    }
}
