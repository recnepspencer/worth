use super::*;

/// Composing runtime's original prepaid coordination, retained with World's
/// existing creation row through caller loss. It grants no owner-effect authority.
pub trait RuntimeWorldBranchCreationCompletion: std::fmt::Debug + Send + Sync {
    fn completed(
        &mut self,
        source: &ProductBranchObservation,
        destination: &ProductBranchObservation,
    );
}

/// The actual World release ACK terminated the original: a live source-cell
/// resource, or a cold-recovered creation decided by its owners' inventories.
#[derive(Debug)]
#[must_use = "the receipt names the original that was durably released"]
pub struct RuntimeWorldBranchCreationRelease {
    original: ReleasedCreationOriginal,
}
#[derive(Debug)]
enum ReleasedCreationOriginal {
    Live(crate::branch::ActualWorldCreationRelease),
    Recovered {
        association: worth_foundational::facade::CompositeAttemptAssociation,
        _acknowledgement: crate::durability::WorldCommittedPublication,
    },
}
impl RuntimeWorldBranchCreationRelease {
    pub(crate) fn from_original(
        original: worth_proof::DurablyCommitted<crate::branch::ActualWorldCreationRelease>,
    ) -> Self {
        original.consume(|original| Self {
            original: ReleasedCreationOriginal::Live(original),
        })
    }
    pub(crate) fn from_recovered(
        association: worth_foundational::facade::CompositeAttemptAssociation,
        acknowledgement: crate::durability::WorldCommittedPublication,
    ) -> Self {
        Self {
            original: ReleasedCreationOriginal::Recovered {
                association,
                _acknowledgement: acknowledgement,
            },
        }
    }
    pub fn association(&self) -> &worth_foundational::facade::CompositeAttemptAssociation {
        match &self.original {
            ReleasedCreationOriginal::Live(original) => original.association(),
            ReleasedCreationOriginal::Recovered { association, .. } => association,
        }
    }
}

/// The attached medium proved this exact original had no World durable effect.
#[derive(Debug)]
pub struct RuntimeWorldBranchCreationNoEffect {
    original:
        worth_proof::ProvenNoEffectPublication<crate::durability::ActualWorldNoEffectPublication>,
    cause: crate::durability::WorldDurableMediumDenial,
}
impl RuntimeWorldBranchCreationNoEffect {
    pub(crate) fn from_original(refusal: crate::durability::WorldPublicationRefusal) -> Self {
        let (original, cause) = refusal.into_parts();
        Self { original, cause }
    }
    pub fn cause(&self) -> &crate::durability::WorldDurableMediumDenial {
        &self.cause
    }
    pub fn association(&self) -> &worth_foundational::facade::CompositeAttemptAssociation {
        let crate::durability::WorldRecord::CreationIntent(intent) =
            self.original.original().subject().record()
        else {
            unreachable!("original creation")
        };
        &intent.association
    }
}

/// A Home creation carries the programme actually observed for its selected
/// branch. The Home descriptor's global revision cannot fill this proof.
#[derive(Debug)]
pub struct RuntimeWorldHomeBranchCreationRequest {
    pub(crate) source: ProductBranchObservation,
    pub(crate) retained_native:
        Option<worth_relational::facade::branch::AdmittedRelationalRetainedForkSource>,
    pub(crate) program_source: worth_proof::AdmittedBranchProgramSource,
    pub(crate) intent: ProductBranchCreationIntent,
    pub(crate) completion: Option<Box<dyn RuntimeWorldBranchCreationCompletion>>,
}
impl RuntimeWorldHomeBranchCreationRequest {
    pub fn with_completion(
        mut self,
        completion: Box<dyn RuntimeWorldBranchCreationCompletion>,
    ) -> Self {
        self.completion = Some(completion);
        self
    }
    pub fn new(
        source: ProductBranchObservation,
        program_source: worth_proof::AdmittedBranchProgramSource,
        intent: ProductBranchCreationIntent,
    ) -> Self {
        Self {
            source,
            retained_native: None,
            program_source,
            intent,
            completion: None,
        }
    }

    /// Create a Home branch from an owner-admitted retained source and its
    /// installed programme. Both component plans must request exact forks.
    pub fn from_retained_source(
        source: crate::branch::RetainedProductBranchCreationSource,
        program_source: worth_proof::AdmittedBranchProgramSource,
        intent: ProductBranchCreationIntent,
    ) -> Self {
        let mut request = Self::new(source.observation, program_source, intent);
        request.retained_native = Some(source.native);
        request
    }
}

/// The memory and Home profiles have different source authority. Neither can
/// silently substitute for the other, and retained-memory roots stay explicit.
pub(crate) enum RuntimeWorldBranchCreationRequest<'a, 'request, 'authority> {
    Memory {
        execution: &'a worth_execution::ExecutionRequest<'request, 'authority>,
        source: ProductBranchObservation,
        intent: ProductBranchCreationIntent,
        cancellation: &'a RuntimeWorldCancellationToken,
        retained: Option<worth_relational::facade::branch::AdmittedRelationalRetainedForkSource>,
    },
    Home {
        execution: &'a worth_execution::ExecutionRequest<'request, 'authority>,
        request: RuntimeWorldHomeBranchCreationRequest,
        cancellation: &'a RuntimeWorldCancellationToken,
    },
}
impl<'a, 'request, 'authority> RuntimeWorldBranchCreationRequest<'a, 'request, 'authority> {
    pub(crate) fn new(
        execution: &'a worth_execution::ExecutionRequest<'request, 'authority>,
        source: ProductBranchObservation,
        intent: ProductBranchCreationIntent,
        cancellation: &'a RuntimeWorldCancellationToken,
    ) -> Self {
        Self::Memory {
            execution,
            source,
            intent,
            cancellation,
            retained: None,
        }
    }
    pub(crate) fn home(
        execution: &'a worth_execution::ExecutionRequest<'request, 'authority>,
        request: RuntimeWorldHomeBranchCreationRequest,
        cancellation: &'a RuntimeWorldCancellationToken,
    ) -> Self {
        Self::Home {
            execution,
            request,
            cancellation,
        }
    }
    pub(crate) fn retained(
        execution: &'a worth_execution::ExecutionRequest<'request, 'authority>,
        source: crate::branch::RetainedProductBranchCreationSource,
        intent: ProductBranchCreationIntent,
        cancellation: &'a RuntimeWorldCancellationToken,
    ) -> Self {
        Self::Memory {
            execution,
            source: source.observation,
            intent,
            cancellation,
            retained: Some(source.native),
        }
    }
}

crate::denial_report::world_denial_report!(RuntimeWorldBranchCreationNoEffect, "branch_creation", {
    Self { cause, .. } => (
        "no_effect",
        "World branch creation ended before the durable effect.",
        (from cause)
    ),
});
