use worth_query_declaration::facade::application_program::ApplicationProgramRevision;
use worth_runtime_world::facade::{
    ProductBranchCreationIntent, RuntimeWorldBranchAdmissionDenial,
    RuntimeWorldBranchCreationOutcome, RuntimeWorldCancellationToken, RuntimeWorldServiceDenial,
};

mod completion;
pub use super::creation_release::{
    WorthQueryProductBranchCreationNoEffect, WorthQueryProductBranchCreationRelease,
};
use super::{activation::WorthQueryProductActivationDenial, WorthQueryProductRuntime};
use crate::basis::WorthQueryProductBranchLease;

#[derive(Debug)]
pub enum WorthQueryProductBranchCreationOutcome {
    NoEffect(WorthQueryProductBranchCreationNoEffect),
    ReleasedOriginal(WorthQueryProductBranchCreationRelease),
    Performed(worth_runtime_world::facade::ProductBranchObservation),
    ProductUnpublished(crate::basis::WorthQueryProductBranchCreationRecovery),
}

#[derive(Debug)]
pub enum WorthQueryProductBranchCreationDenial {
    CoordinationCapacityExhausted,
    CoordinationFunding(worth_execution::WorkCeilingDenial),
    Activation(WorthQueryProductActivationDenial),
    ProgramSource(worth_runtime_world::facade::WorldDurableMediumDenial),
    CoordinationUnavailable,
    ProgramSupportUnavailable,
    World(RuntimeWorldServiceDenial<RuntimeWorldBranchAdmissionDenial>),
    RetainedSource(worth_runtime_world::facade::RuntimeWorldRetainedBranchAdmissionDenial),
    /// The source belongs to a fork, which only a fork declared under it extends.
    GovernedSource,
    ReservedWorkspaceName,
}

impl WorthQueryProductRuntime {
    /// World owns creation and the returned occurrence. Query reserves only
    /// bounded activation coordination before any component owner can move.
    pub(crate) fn create_product_branch(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &WorthQueryProductBranchLease,
        source_program: Option<&ApplicationProgramRevision>,
        intent: ProductBranchCreationIntent,
        cancellation: &RuntimeWorldCancellationToken,
        mut output_lineage: Option<std::sync::Arc<dyn crate::ports::ForkLineagePort>>,
    ) -> Result<WorthQueryProductBranchCreationOutcome, WorthQueryProductBranchCreationDenial> {
        if source.observation().owner_identity() != self.fields().owner.owner_identity() {
            return Err(WorthQueryProductBranchCreationDenial::World(
                RuntimeWorldServiceDenial::Denied(RuntimeWorldBranchAdmissionDenial::ForeignOwner),
            ));
        }
        if !self.admits_derivation(
            source.observation().branch_identity().name().as_str(),
            intent.name().as_str(),
        ) {
            return Err(WorthQueryProductBranchCreationDenial::GovernedSource);
        }
        let mut reservation = Some(
            self.fields()
                .activations
                .reserve_for_source_program(source_program)
                .map_err(|denial| match denial {
                    WorthQueryProductActivationDenial::CapacityExhausted => {
                        WorthQueryProductBranchCreationDenial::CoordinationCapacityExhausted
                    }
                    WorthQueryProductActivationDenial::ProgramSupportUnavailable => {
                        WorthQueryProductBranchCreationDenial::ProgramSupportUnavailable
                    }
                    cause => WorthQueryProductBranchCreationDenial::Activation(cause),
                })?,
        );
        let outcome = match &self.fields().branch_program_source_owner {
            Some(owner) => {
                let revision = source_program
                    .ok_or(WorthQueryProductBranchCreationDenial::ProgramSupportUnavailable)?;
                let revision = *revision.as_bytes();
                let commitment =
                    worth_runtime_world::facade::world_branch_program_source_commitment(
                        source.observation(),
                        revision,
                    )
                    .map_err(WorthQueryProductBranchCreationDenial::ProgramSource)?;
                let request =
                    worth_runtime_world::facade::RuntimeWorldHomeBranchCreationRequest::new(
                        source.observation().clone(),
                        owner.admit_source(revision, commitment),
                        intent,
                    );
                let completion = completion::QueryBranchCreationCompletion::new(
                    execution,
                    reservation.take().expect("original coordination"),
                    output_lineage.take(),
                )?;
                self.fields()
                    .owner
                    .branch_port()
                    .create_home_product_branch(
                        execution,
                        request.with_completion(Box::new(completion)),
                        cancellation,
                    )
            }
            None => self.fields().owner.branch_port().create_product_branch(
                execution,
                source.observation().clone(),
                intent,
                cancellation,
            ),
        }
        .map_err(WorthQueryProductBranchCreationDenial::World)?;
        Ok(self.complete_branch_creation(
            source.observation(),
            outcome,
            reservation,
            output_lineage.as_deref(),
        ))
    }

    /// Compose Query activation and lineage around the original World retained fork.
    #[doc(hidden)]
    pub fn create_retained_product_branch(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &worth_runtime_world::facade::ProductBranchObservation,
        program: Option<&ApplicationProgramRevision>,
        intent: ProductBranchCreationIntent,
        cancellation: &RuntimeWorldCancellationToken,
        output_lineage: std::sync::Arc<dyn crate::ports::ForkLineagePort>,
    ) -> Result<WorthQueryProductBranchCreationOutcome, WorthQueryProductBranchCreationDenial> {
        use WorthQueryProductBranchCreationDenial as Denial;
        if crate::basis::WorthQueryWorkspaceBranchName::is_reserved(intent.name().as_str()) {
            return Err(Denial::ReservedWorkspaceName);
        }
        if !self.admits_derivation(
            source.branch_identity().name().as_str(),
            intent.name().as_str(),
        ) {
            return Err(Denial::GovernedSource);
        }
        let world = &self.fields().owner;
        let branch = world.branch_port();
        let admitted = branch
            .admit_retained_branch_source_with_request(execution, source)
            .map_err(Denial::RetainedSource)?;
        let reservation = self
            .fields()
            .activations
            .reserve_for_source_program(program)
            .map_err(Denial::Activation)?;
        if let Some(owner) = &self.fields().branch_program_source_owner {
            let revision = *program.ok_or(Denial::ProgramSupportUnavailable)?.as_bytes();
            let commitment = worth_runtime_world::facade::world_branch_program_source_commitment(
                source, revision,
            )
            .map_err(Denial::ProgramSource)?;
            let request =
                worth_runtime_world::facade::RuntimeWorldHomeBranchCreationRequest::from_retained_source(
                    admitted, owner.admit_source(revision, commitment), intent,
                );
            let completion = completion::QueryBranchCreationCompletion::new(
                execution,
                reservation,
                Some(output_lineage),
            )?;
            let outcome = branch
                .create_home_product_branch(
                    execution,
                    request.with_completion(Box::new(completion)),
                    cancellation,
                )
                .map_err(Denial::World)?;
            return Ok(self.complete_branch_creation(source, outcome, None, None));
        }
        let outcome = branch
            .create_product_branch_from_retained_source(execution, admitted, intent, cancellation)
            .map_err(Denial::World)?;
        Ok(self.complete_branch_creation(
            source,
            outcome,
            Some(reservation),
            Some(output_lineage.as_ref()),
        ))
    }

    fn complete_branch_creation(
        &self,
        source: &worth_runtime_world::facade::ProductBranchObservation,
        outcome: RuntimeWorldBranchCreationOutcome,
        reservation: Option<super::activation::registry::WorthQueryProductActivationReservation>,
        output_lineage: Option<&dyn crate::ports::ForkLineagePort>,
    ) -> WorthQueryProductBranchCreationOutcome {
        if matches!(
            &outcome,
            RuntimeWorldBranchCreationOutcome::Performed(_)
                | RuntimeWorldBranchCreationOutcome::ProductUnpublished(_)
        ) {
            super::published_effect::record();
        }
        match outcome {
            RuntimeWorldBranchCreationOutcome::NoEffect(actual) => {
                WorthQueryProductBranchCreationOutcome::NoEffect(
                    WorthQueryProductBranchCreationNoEffect::from_world(actual),
                )
            }
            RuntimeWorldBranchCreationOutcome::ReleasedOriginal(actual) => {
                WorthQueryProductBranchCreationOutcome::ReleasedOriginal(
                    WorthQueryProductBranchCreationRelease::from_world(actual),
                )
            }
            RuntimeWorldBranchCreationOutcome::Performed(observation) => {
                if let Some(reservation) = reservation {
                    reservation.commit(&observation);
                    if let Some(lineage) = output_lineage {
                        lineage.register_fork(source, &observation);
                    }
                }
                WorthQueryProductBranchCreationOutcome::Performed(observation)
            }
            RuntimeWorldBranchCreationOutcome::ProductUnpublished(effects) => {
                let recovery = crate::basis::WorthQueryProductBranchCreationRecovery::new(
                    effects,
                    self.fields().owner.recovery_port(),
                    self.clone(),
                );
                WorthQueryProductBranchCreationOutcome::ProductUnpublished(recovery)
            }
        }
    }
}

mod court_doors_for_test;

worth_query_admission::query_denial_report!(WorthQueryProductBranchCreationDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::CoordinationFunding(cause) => worth_query_admission::integration::denial_report::DenialDescription::from_cause(
            worth_execution::report::ReportCode::new("query.runtime.product_branch_creation.coordination_funding").expect("static report code"),
            "Execution could not fund branch creation coordination.",
            cause,
        ),
        Self::Activation(cause) => description!(
            "query.runtime.product_branch_creation.activation",
            from cause,
            "The Query branch activation was refused.",
        ),
        Self::ProgramSource(_) => description!(
            "query.runtime.product_branch_creation.program_source",
            InvalidInput,
            "World rejected the branch program source.",
        ),
        Self::CoordinationCapacityExhausted => description!(
            "query.runtime.product_branch_creation.coordination_capacity_exhausted",
            Exhausted,
            "Product branch creation: coordination capacity exhausted.",
        ),
        Self::CoordinationUnavailable => description!(
            "query.runtime.product_branch_creation.coordination_unavailable",
            Unavailable,
            "Product branch creation: coordination unavailable.",
        ),
        Self::ProgramSupportUnavailable => description!(
            "query.runtime.product_branch_creation.program_support_unavailable",
            Unavailable,
            "Product branch creation: program support unavailable.",
        ),
        Self::ReservedWorkspaceName => description!(
            "query.runtime.product_branch_creation.reserved_workspace_name",
            Authorization,
            "Only a workspace gesture may use that branch name.",
        ),
        Self::GovernedSource => description!(
            "query.runtime.product_branch_creation.governed_source",
            Authorization,
            "The source branch belongs to a fork.",
        ),
        Self::RetainedSource(cause) => description!(
            "query.runtime.product_branch_creation.retained_source",
            from cause,
            "World refused the retained branch source.",
        ),
        Self::World(cause) => worth_query_admission::integration::denial_report::DenialDescription::from_cause(
            worth_execution::report::ReportCode::new("query.runtime.product_branch_creation.world").expect("static report code"),
            "World refused product branch creation.",
            cause,
        ),
    }
});

impl std::error::Error for WorthQueryProductBranchCreationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::World(cause) => Some(cause),
            Self::RetainedSource(cause) => Some(cause),
            Self::Activation(cause) => Some(cause),
            Self::CoordinationFunding(cause) => Some(cause),
            Self::ProgramSource(..) => None,
            Self::CoordinationCapacityExhausted
            | Self::CoordinationUnavailable
            | Self::ProgramSupportUnavailable
            | Self::GovernedSource
            | Self::ReservedWorkspaceName => None,
        }
    }
}
