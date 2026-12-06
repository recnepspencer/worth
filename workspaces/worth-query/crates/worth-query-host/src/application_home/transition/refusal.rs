//! Refusals retain the real predecessor, successor and physical opening phase.
use super::super::{refusal::WorthQueryApplicationHomeOpenRefused, runtime::DirectoryHome};
use worth_query_declaration::facade::application_schema::ApplicationSchemaComposition;
use worth_query_execution::facade::{
    application_home_integration::{
        PreparedExistingHomeSignalProgram, PreparedHomeApplication,
        PreparedHomeProgramTransitionTarget, PreparedHomeTransitionSignalProgram,
        QueryHomeProgramTransitionSourceDenial, QueryHomeTransitionPreparationRefused,
        QueryHomeTransitionPromotionRefused, QueryHomeTransitionSignalPreparationRefused,
        QueryHomeWorkflowDispositionDenial, WorthQueryHomeProgramTransitionBodyDenial,
    },
    primary_graph::WorthQueryPrimaryGraphInstallationDenial,
};

/// The original Home transition's effect posture when preservation is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorthQueryAuthoredSignalPreservationOutcome {
    ProvenNoEffect,
    OriginalTransitionRecorded,
}

#[derive(Debug)]
pub enum WorthQueryHomeProgramTransitionDenial {
    DirectoryRequired,
    BindingAdmission(worth_query_installation::facade::WorthQueryHomeBindingDenial),
    FiniteResourcesRequired,
    InvalidPlan,
    PrincipalRegistry(
        worth_query_execution::facade::application_installation::PrincipalRegistryMigrationDenial,
    ),
    PrincipalRegistryDestination(worth_store_application::GlobalDirectoryOpenDenial),
    Author(WorthQueryPrimaryGraphInstallationDenial),
    AuthoredBody(WorthQueryHomeProgramTransitionBodyDenial),
    PlanningRequest(worth_store_application::ApplicationHomeTransitionPlanningRequestDenial),
    Source(QueryHomeProgramTransitionSourceDenial),
    Workflow(QueryHomeWorkflowDispositionDenial),
    Native(worth_relational::facade::runtime::RelationalHomeProgramContractDenial),
    Body(worth_relational::facade::runtime::RelationalHomeProgramBodyDenial),
    Staging(worth_relational::facade::mvcc::RelationalTransactionStagingDenial),
    Commit(worth_relational::facade::transactions::TransactionCommitError),
    Indexes(worth_relational::facade::indexes::DerivedIndexMaintenanceDenial),
    Intent(worth_store_application::ApplicationHomeTransitionIntentDenial),
    Plan(worth_store_application::ApplicationHomeTransitionPlanningDenial),
    IntentOutcome(worth_store_application::ApplicationHomeTransitionIntentOutcome),
    Open(worth_runtime_world::facade::WorldOpenAttemptOutcome),
    StoppedOpen {
        cause: worth_execution::WorkCeilingDenial,
        pending: worth_runtime_world::facade::WorldPendingOpenAttempt,
    },
    OpenPreparation {
        reservation: worth_runtime_world::facade::WorldHomeTransitionStepReservation,
        cause: worth_runtime_world::facade::WorldOpenAttemptRefusal,
    },
    NativePreparation(worth_runtime_world::facade::WorldNativePreparationRefusal),
    Publication(worth_runtime_world::facade::WorldDurablePublicationOutcome),
    StoppedPublication {
        cause: worth_execution::WorkCeilingDenial,
        pending: worth_runtime_world::facade::WorldPendingDurablePublication,
    },
    Completion(worth_store_application::ApplicationHomeTransitionStepRejected),
    Resumption(worth_store_application::ApplicationHomeTransitionResumptionDenial),
    UnopenedStep(worth_runtime_world::facade::WorldHomeTransitionUnopenedDenial),
    ResumedOpen(Box<worth_runtime_world::facade::WorldHomeTransitionOpenResumeRefused>),
    Continuation(Box<worth_runtime_world::facade::WorldHomeTransitionEffectOutcome>),
    StoppedContinuation {
        cause: worth_execution::WorkCeilingDenial,
        custody: worth_runtime_world::facade::WorldRecoveredUnpublishedEffects,
    },
    Binding(worth_store_application::ApplicationHomeTransitionFinishDenial),
    Observation(
        worth_runtime_world::facade::RuntimeWorldServiceDenial<
            worth_runtime_world::facade::RuntimeWorldBranchAdmissionDenial,
        >,
    ),
    Composition(worth_store_application::ApplicationHomeQueryCompositionDenial),
    AuthoredSignalPreservation {
        outcome: WorthQueryAuthoredSignalPreservationOutcome,
        cause: Box<worth_runtime_bridge::facade::BridgeAuthoredPreservationDenial>,
    },
    BridgeProgramme(Box<worth_runtime_bridge::facade::BridgeAuthoredProgrammeHandoffDenial>),
    Request(worth_execution::WorkCeilingDenial),
}

pub enum WorthQueryHomeProgramTransitionOpenPhase<
    A: ApplicationSchemaComposition,
    AP,
    B: ApplicationSchemaComposition,
    BP,
> {
    Predecessor {
        refused: WorthQueryApplicationHomeOpenRefused<A, AP>,
        successor: PreparedHomeApplication<B, BP>,
    },
    Successor(WorthQueryApplicationHomeOpenRefused<B, BP>),
    Configuration(WorthQueryHomeProgramTransitionDenial),
    BeforeCompilation {
        predecessor: PreparedExistingHomeSignalProgram<A, AP>,
        successor: PreparedHomeApplication<B, BP>,
        home: DirectoryHome,
        cause: WorthQueryHomeProgramTransitionDenial,
    },
    Compilation {
        predecessor: PreparedExistingHomeSignalProgram<A, AP>,
        successor: QueryHomeTransitionPreparationRefused<B, BP>,
        home: DirectoryHome,
    },
    Transition {
        predecessor: PreparedExistingHomeSignalProgram<A, AP>,
        successor: WorthQueryHomeProgramTransitionTargetCustody<B, BP>,
        home: DirectoryHome,
        cause: WorthQueryHomeProgramTransitionDenial,
    },
    SignalPreparation {
        predecessor: PreparedExistingHomeSignalProgram<A, AP>,
        successor: QueryHomeTransitionSignalPreparationRefused<B, BP>,
        home: DirectoryHome,
    },
    Promotion {
        predecessor: PreparedExistingHomeSignalProgram<A, AP>,
        successor: QueryHomeTransitionPromotionRefused<B, BP>,
        home: DirectoryHome,
    },
}
/// The successor retained at the phase where the transition stopped.
pub enum WorthQueryHomeProgramTransitionTargetCustody<S: ApplicationSchemaComposition, P> {
    Compiled(PreparedHomeProgramTransitionTarget<S, P>),
    SignalPrepared(PreparedHomeTransitionSignalProgram<S, P>),
}
impl<A: ApplicationSchemaComposition, AP, B: ApplicationSchemaComposition, BP> std::fmt::Debug
    for WorthQueryHomeProgramTransitionOpenPhase<A, AP, B, BP>
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Predecessor { refused, .. } => {
                f.debug_tuple("Predecessor").field(refused).finish()
            }
            Self::Successor(refused) => f.debug_tuple("Successor").field(refused).finish(),
            Self::Configuration(cause) => f.debug_tuple("Configuration").field(cause).finish(),
            Self::BeforeCompilation { cause, .. } | Self::Transition { cause, .. } => {
                f.debug_tuple("Transition").field(cause).finish()
            }
            Self::Compilation { successor, .. } => f
                .debug_tuple("Compilation")
                .field(successor.reason())
                .finish(),
            Self::SignalPreparation { successor, .. } => {
                f.debug_tuple("SignalPreparation").field(successor).finish()
            }
            Self::Promotion { successor, .. } => f
                .debug_tuple("Promotion")
                .field(successor.reason())
                .finish(),
        }
    }
}

/// Owning refusal keeps the exact phase on the heap, so error propagation does
/// not reserve another full Native/World custody value in every caller frame.
pub struct WorthQueryHomeProgramTransitionOpenRefused<
    A: ApplicationSchemaComposition,
    AP,
    B: ApplicationSchemaComposition,
    BP,
> {
    phase: Box<WorthQueryHomeProgramTransitionOpenPhase<A, AP, B, BP>>,
}
impl<A: ApplicationSchemaComposition, AP, B: ApplicationSchemaComposition, BP>
    WorthQueryHomeProgramTransitionOpenRefused<A, AP, B, BP>
{
    pub fn phase(&self) -> &WorthQueryHomeProgramTransitionOpenPhase<A, AP, B, BP> {
        &self.phase
    }
    pub fn into_phase(self) -> Box<WorthQueryHomeProgramTransitionOpenPhase<A, AP, B, BP>> {
        self.phase
    }
    pub(super) fn with_close_funding(
        mut self,
        before: super::super::close_policy::HomeCloseFunding,
        after: super::super::close_policy::HomeCloseFunding,
    ) -> Self {
        match self.phase.as_mut() {
            WorthQueryHomeProgramTransitionOpenPhase::Predecessor { refused, .. } => {
                refused.funding = Some(Box::new(before));
            }
            WorthQueryHomeProgramTransitionOpenPhase::Successor(refused) => {
                refused.funding = Some(Box::new(after));
            }
            _ => {}
        }
        self
    }

    #[inline(never)]
    pub(super) fn predecessor(
        refused: WorthQueryApplicationHomeOpenRefused<A, AP>,
        successor: PreparedHomeApplication<B, BP>,
    ) -> Self {
        Self {
            phase: Box::new(WorthQueryHomeProgramTransitionOpenPhase::Predecessor {
                refused,
                successor,
            }),
        }
    }
    #[inline(never)]
    pub(super) fn successor(refused: WorthQueryApplicationHomeOpenRefused<B, BP>) -> Self {
        Self {
            phase: Box::new(WorthQueryHomeProgramTransitionOpenPhase::Successor(refused)),
        }
    }
    #[inline(never)]
    pub(super) fn configuration(cause: WorthQueryHomeProgramTransitionDenial) -> Self {
        Self {
            phase: Box::new(WorthQueryHomeProgramTransitionOpenPhase::Configuration(
                cause,
            )),
        }
    }
    #[inline(never)]
    pub(super) fn before_compilation(
        predecessor: PreparedExistingHomeSignalProgram<A, AP>,
        successor: PreparedHomeApplication<B, BP>,
        home: DirectoryHome,
        cause: WorthQueryHomeProgramTransitionDenial,
    ) -> Self {
        Self {
            phase: Box::new(
                WorthQueryHomeProgramTransitionOpenPhase::BeforeCompilation {
                    predecessor,
                    successor,
                    home,
                    cause,
                },
            ),
        }
    }
    #[inline(never)]
    pub(super) fn compilation(
        predecessor: PreparedExistingHomeSignalProgram<A, AP>,
        successor: QueryHomeTransitionPreparationRefused<B, BP>,
        home: DirectoryHome,
    ) -> Self {
        Self {
            phase: Box::new(WorthQueryHomeProgramTransitionOpenPhase::Compilation {
                predecessor,
                successor,
                home,
            }),
        }
    }
    #[inline(never)]
    pub(super) fn transition(
        predecessor: PreparedExistingHomeSignalProgram<A, AP>,
        successor: PreparedHomeProgramTransitionTarget<B, BP>,
        home: DirectoryHome,
        cause: WorthQueryHomeProgramTransitionDenial,
    ) -> Self {
        Self {
            phase: Box::new(WorthQueryHomeProgramTransitionOpenPhase::Transition {
                predecessor,
                successor: WorthQueryHomeProgramTransitionTargetCustody::Compiled(successor),
                home,
                cause,
            }),
        }
    }
    pub(super) fn signal_preparation(
        predecessor: PreparedExistingHomeSignalProgram<A, AP>,
        successor: QueryHomeTransitionSignalPreparationRefused<B, BP>,
        home: DirectoryHome,
    ) -> Self {
        Self {
            phase: Box::new(
                WorthQueryHomeProgramTransitionOpenPhase::SignalPreparation {
                    predecessor,
                    successor,
                    home,
                },
            ),
        }
    }
    pub(super) fn staged_transition(
        predecessor: PreparedExistingHomeSignalProgram<A, AP>,
        successor: PreparedHomeTransitionSignalProgram<B, BP>,
        home: DirectoryHome,
        cause: WorthQueryHomeProgramTransitionDenial,
    ) -> Self {
        Self {
            phase: Box::new(WorthQueryHomeProgramTransitionOpenPhase::Transition {
                predecessor,
                successor: WorthQueryHomeProgramTransitionTargetCustody::SignalPrepared(successor),
                home,
                cause,
            }),
        }
    }
    #[inline(never)]
    pub(super) fn promotion(
        predecessor: PreparedExistingHomeSignalProgram<A, AP>,
        successor: QueryHomeTransitionPromotionRefused<B, BP>,
        home: DirectoryHome,
    ) -> Self {
        Self {
            phase: Box::new(WorthQueryHomeProgramTransitionOpenPhase::Promotion {
                predecessor,
                successor,
                home,
            }),
        }
    }
}
impl<A: ApplicationSchemaComposition, AP, B: ApplicationSchemaComposition, BP> std::fmt::Debug
    for WorthQueryHomeProgramTransitionOpenRefused<A, AP, B, BP>
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.phase.fmt(f)
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryHomeProgramTransitionDenial, "query.host.transition", "The Home program could not advance its transition.",
    match {
        Self::Request(cause) | Self::StoppedOpen { cause, .. }
        | Self::StoppedPublication { cause, .. } | Self::StoppedContinuation { cause, .. } => (from cause),
        Self::Commit(cause) => (from cause),
        Self::Observation(cause) => (from cause),
        Self::OpenPreparation { cause, .. } => (from cause),
        Self::NativePreparation(cause) => (from cause),
        Self::UnopenedStep(cause) => (from cause),
        Self::DirectoryRequired | Self::FiniteResourcesRequired | Self::InvalidPlan
        | Self::Author(_) | Self::AuthoredBody(_) | Self::PlanningRequest(_) => (InvalidInput),
        Self::BindingAdmission(_) | Self::Source(_) | Self::Workflow(_) | Self::Binding(_) | Self::AuthoredSignalPreservation { .. } | Self::PrincipalRegistry(_) => (Conflict),
        Self::IntentOutcome(_) | Self::Open(_) | Self::Publication(_) |
        Self::Completion(_) | Self::Resumption(_) | Self::ResumedOpen(_) | Self::Continuation(_) => (Indeterminate),
        Self::Native(_) | Self::Body(_) | Self::Staging(_) | Self::Indexes(_)
        | Self::Intent(_) | Self::Plan(_) | Self::Composition(_) | Self::BridgeProgramme(_) | Self::PrincipalRegistryDestination(_) => (Unavailable),
    }
);

worth_query_admission::query_denial_report!(
    impl [A: ApplicationSchemaComposition + 'static, AP: 'static, B: ApplicationSchemaComposition + 'static, BP: 'static]
    WorthQueryHomeProgramTransitionOpenPhase<A, AP, B, BP>,
    "query.host.transition.open", "The Home could not open the program transition.",
    match {
        Self::Predecessor { refused, .. } => (from refused),
        Self::Successor(cause) => (from cause),
        Self::Configuration(cause) | Self::BeforeCompilation { cause, .. } | Self::Transition { cause, .. } => (from cause),
        Self::Compilation { .. } | Self::SignalPreparation { .. } => (InvalidInput),
        Self::Promotion { .. } => (Unavailable),
    }
);

worth_query_admission::query_denial_report!(
    impl [A: ApplicationSchemaComposition + 'static, AP: 'static, B: ApplicationSchemaComposition + 'static, BP: 'static]
    WorthQueryHomeProgramTransitionOpenRefused<A, AP, B, BP>, denial =>
        worth_query_admission::integration::denial_report::DenialDescription::forward(denial.phase())
);

impl<
        A: ApplicationSchemaComposition + 'static,
        AP: 'static,
        B: ApplicationSchemaComposition + 'static,
        BP: 'static,
    > std::error::Error for WorthQueryHomeProgramTransitionOpenRefused<A, AP, B, BP>
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.phase())
    }
}
