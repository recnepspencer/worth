use crate::basis::WorthQueryProductBranchAdmissionRefusalKind as AdmissionRefusal;
use worth_query_declaration::facade::application_program::ApplicationProgramRevision;
use worth_query_declaration::facade::branch::{
    WorthQueryProductBranchComponentPosture, WorthQueryProductBranchForkIntent,
    WorthQueryProductBranchOwners,
};
use worth_runtime_world::facade::{
    ProductBranchCreationIntent, ProductBranchCreationPlans, RelationalBranchCreationPlan,
    RuntimeWorldCancellationSource, SignalBranchCreationPlan,
};

use super::{WorthQueryProductBranch, WorthQueryProductBranches};
mod expected_source;
use crate::domain_computation::execution_runtime::product_world::RELATIONAL_SUFFIX;
use crate::domain_computation::execution_runtime::product_world::{
    WorthQueryProductBranchCreationDenial, WorthQueryProductBranchCreationOutcome,
    WorthQueryProductRuntime,
};
use expected_source::ForkSource;

/// In-progress creation from one explicit product occurrence.
#[must_use = "a product branch fork is configured and created or dropped"]
pub struct WorthQueryProductBranchFork<'runtime> {
    runtime: &'runtime WorthQueryProductRuntime,
    source: ForkSource,
    intent: Option<WorthQueryProductBranchForkIntent>,
    reserved_ordinal: Option<u64>,
    name: Option<ForkName>,
    output_lineage: Option<std::sync::Arc<dyn crate::ports::ForkLineagePort>>,
    commit_coordination: Option<&'runtime dyn crate::ports::BranchCommitCoordinationPort>,
    source_program_resolver: Option<&'runtime dyn WorthQuerySourceProgramResolver>,
}

enum ForkName {
    Workspace(super::WorthQueryWorkspaceBranchName),
    Declared(String),
    Reusable(String),
}

pub trait WorthQuerySourceProgramResolver {
    fn source_program(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &crate::basis::WorthQueryProductBranchLease,
    ) -> Result<Option<ApplicationProgramRevision>, super::WorthQueryProductBranchAdmissionDenial>;
}

#[derive(Debug)]
pub enum WorthQueryProductBranchCreateError {
    ComponentsIncomplete,
    NoEffect(
        crate::domain_computation::execution_runtime::product_world::WorthQueryProductBranchCreationNoEffect,
    ),
    ReleasedOriginal(
        crate::domain_computation::execution_runtime::product_world::WorthQueryProductBranchCreationRelease,
    ),
    SourceAdmission(super::WorthQueryProductBranchAdmissionDenial),
    Creation(WorthQueryProductBranchCreationDenial),
    ProductUnpublished(super::WorthQueryProductBranchCreationRecovery),
}

impl<'runtime> WorthQueryProductBranches<'runtime> {
    /// Atomically reserves the next unique branch ordinal and returns its
    /// deterministic product branch name before branch publication begins.
    pub fn reserve_planned_branch_ordinal(
        &self,
    ) -> Result<(u64, String), WorthQueryProductBranchCreationDenial> {
        let ordinal = self
            .runtime
            .reserve_public_branch_ordinal()
            .map_err(WorthQueryProductBranchCreationDenial::World)?;
        Ok((ordinal, format!("query-product-{ordinal}")))
    }

    pub fn fork(self, source: WorthQueryProductBranch) -> WorthQueryProductBranchFork<'runtime> {
        WorthQueryProductBranchFork {
            runtime: self.runtime,
            source: ForkSource::Current(source),
            intent: None,
            reserved_ordinal: None,
            name: None,
            output_lineage: None,
            commit_coordination: None,
            source_program_resolver: None,
        }
    }

    pub fn fork_expected(
        self,
        source: super::WorthQueryProductBranchLease,
    ) -> WorthQueryProductBranchFork<'runtime> {
        let mut fork = self.fork(source.product_branch());
        fork.source = ForkSource::Expected(source);
        fork
    }
}

impl<'runtime> WorthQueryProductBranchFork<'runtime> {
    pub fn with_application_lifecycle(
        mut self,
        output_lineage: std::sync::Arc<dyn crate::ports::ForkLineagePort>,
        commit_coordination: &'runtime dyn crate::ports::BranchCommitCoordinationPort,
        source_program_resolver: &'runtime dyn WorthQuerySourceProgramResolver,
    ) -> Self {
        self.output_lineage = Some(output_lineage);
        self.commit_coordination = Some(commit_coordination);
        self.source_program_resolver = Some(source_program_resolver);
        self
    }

    pub fn components(
        mut self,
        choose: impl FnOnce(WorthQueryProductBranchOwners) -> WorthQueryProductBranchOwners,
    ) -> Self {
        self.intent = Some(WorthQueryProductBranchForkIntent::new(choose(
            WorthQueryProductBranchOwners::new(),
        )));
        self
    }

    pub const fn with_reserved_ordinal(mut self, ordinal: u64) -> Self {
        self.reserved_ordinal = Some(ordinal);
        self
    }

    /// Name the fork as a workspace gesture, so a
    /// reopened Home recognizes it from its durable World name.
    pub fn with_workspace_name(mut self, name: super::WorthQueryWorkspaceBranchName) -> Self {
        self.name = Some(ForkName::Workspace(name));
        self
    }

    /// Name the fork as the branch its owner declared.
    pub fn with_declared_name(mut self, name: String) -> Self {
        self.name = Some(ForkName::Declared(name));
        self
    }

    /// Name the fork with a name that becomes free again when it ends. Its
    /// component branches are named apart, because theirs never do.
    pub fn with_reusable_name(mut self, name: String) -> Self {
        self.name = Some(ForkName::Reusable(name));
        self
    }

    pub fn create(
        self,
        phase: &crate::domain_computation::primary_graph::WorthQueryAdvancementPhase<'_>,
    ) -> Result<WorthQueryProductBranch, WorthQueryProductBranchCreateError> {
        self.create_retaining_source(phase)
            .map(|(branch, _)| branch)
    }

    pub fn create_retaining_source(
        self,
        phase: &crate::domain_computation::primary_graph::WorthQueryAdvancementPhase<'_>,
    ) -> Result<
        (WorthQueryProductBranch, super::WorthQueryProductBranchLease),
        WorthQueryProductBranchCreateError,
    > {
        let phase_request = phase.execution_request_for(self.runtime).map_err(|_| {
            WorthQueryProductBranchCreateError::SourceAdmission(
                super::WorthQueryProductBranchAdmissionDenial::Refused(
                    AdmissionRefusal::ForeignPhase,
                ),
            )
        })?;
        let execution = &phase_request;
        let Self {
            runtime,
            source,
            intent,
            reserved_ordinal,
            name,
            output_lineage,
            commit_coordination,
            source_program_resolver,
        } = self;
        let occurrence = source.branch().occurrence();
        let _gesture_turn =
            matches!(name, Some(ForkName::Workspace(_))).then(|| runtime.workspace_gesture_turn());
        let run = || -> Result<
            (WorthQueryProductBranch, super::WorthQueryProductBranchLease),
            WorthQueryProductBranchCreateError,
        > {
            let components = intent
                .ok_or(WorthQueryProductBranchCreateError::ComponentsIncomplete)?
                .components();
            let relational = component_plan(components.relational())?;
            let signal = component_plan(components.signal())?;
            let ordinal = match reserved_ordinal {
                Some(ordinal) => ordinal,
                None => runtime
                    .reserve_public_branch_ordinal()
                    .map_err(WorthQueryProductBranchCreationDenial::World)
                    .map_err(WorthQueryProductBranchCreateError::Creation)?,
            };
            // Both ordinals are u64. The ASCII prefix, bounded hexadecimal digits,
            // and the fixed component suffixes fit both native name grammars/bounds.
            let product_name = match &name {
                Some(ForkName::Workspace(name)) => name.with_ordinals(occurrence.ordinal(), ordinal),
                Some(ForkName::Declared(name) | ForkName::Reusable(name)) => {
                    if super::WorthQueryWorkspaceBranchName::is_reserved(name) {
                        return Err(WorthQueryProductBranchCreateError::Creation(
                            WorthQueryProductBranchCreationDenial::ReservedWorkspaceName,
                        ));
                    }
                    name.clone()
                }
                None => format!("query-product-{ordinal}"),
            };
            let component_name = match &name {
                Some(ForkName::Reusable(_)) => format!("query-product-{ordinal}"),
                _ => product_name.clone(),
            };
            let relational = match relational {
                WorthQueryProductBranchComponentPosture::ReuseExact => {
                    RelationalBranchCreationPlan::ReuseExact
                }
                WorthQueryProductBranchComponentPosture::Fork => {
                    RelationalBranchCreationPlan::ForkExact {
                        target: worth_relational::facade::history::BranchId(format!(
                            "{component_name}{RELATIONAL_SUFFIX}"
                        )),
                    }
                }
            };
            let signal = match signal {
                WorthQueryProductBranchComponentPosture::ReuseExact => {
                    SignalBranchCreationPlan::ReuseExact
                }
                WorthQueryProductBranchComponentPosture::Fork => SignalBranchCreationPlan::ForkExact {
                    target: worth_signal::facade::branch::validate_signal_branch_name(format!(
                        "{component_name}-signal"
                    ))
                    .expect("generated Query product branch names are valid Signal names"),
                },
            };
            let intent = ProductBranchCreationIntent::from_source(
                product_name,
                ProductBranchCreationPlans::new(relational, signal),
            )
            .expect("generated Query product branch names satisfy World limits");
            let expected = matches!(&source, ForkSource::Expected(_));
            let source = source
                .admit(runtime)
                .map_err(WorthQueryProductBranchCreateError::SourceAdmission)?;
            let source_program = source_program_resolver
                .map(|resolver| {
                    let _read = runtime.enter_named_read(
                        crate::domain_computation::execution_runtime::product_world::read_consult::NamedRead::SourceProgramResolution,
                    );
                    resolver.source_program(execution, &source)
                })
                .transpose()
                .map_err(WorthQueryProductBranchCreateError::SourceAdmission)?
                .flatten();
            let cancellation = RuntimeWorldCancellationSource::new();
            match runtime
                .create_product_branch(
                    execution,
                    &source,
                    source_program.as_ref(),
                    intent,
                    &cancellation.token(),
                    output_lineage,
                )
                .map_err(WorthQueryProductBranchCreateError::Creation)?
            {
                WorthQueryProductBranchCreationOutcome::NoEffect(actual) => {
                    Err(WorthQueryProductBranchCreateError::NoEffect(actual))
                }
                WorthQueryProductBranchCreationOutcome::ReleasedOriginal(actual) => {
                    Err(WorthQueryProductBranchCreateError::ReleasedOriginal(actual))
                }
                WorthQueryProductBranchCreationOutcome::Performed(observation) => Ok((
                    WorthQueryProductBranch::from_occurrence(observation.lifecycle_incarnation()),
                    source,
                )),
                WorthQueryProductBranchCreationOutcome::ProductUnpublished(recovery) => {
                    let recovery = if expected {
                        recovery.retain_expected_source(source, components)
                    } else {
                        recovery
                    };
                    Err(WorthQueryProductBranchCreateError::ProductUnpublished(
                        recovery,
                    ))
                }
            }
        };
        if let Some(coord) = commit_coordination {
            let mut run = Some(run);
            let mut outcome = None;
            coord.with_occurrence_coordination(occurrence, &mut || {
                outcome = Some((run.take().expect("run once"))());
            });
            outcome.expect("coordination executes body once")
        } else {
            run()
        }
    }
}

fn component_plan(
    posture: Option<WorthQueryProductBranchComponentPosture>,
) -> Result<WorthQueryProductBranchComponentPosture, WorthQueryProductBranchCreateError> {
    posture.ok_or(WorthQueryProductBranchCreateError::ComponentsIncomplete)
}

worth_query_admission::query_denial_report!(WorthQueryProductBranchCreateError, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::ComponentsIncomplete => description!(
            "query.runtime.product_branch_create.components_incomplete",
            InvalidInput,
            "Product branch create: components incomplete.",
        ),
        Self::NoEffect(..) => description!(
            "query.runtime.product_branch_create.no_effect",
            InvalidInput,
            "Product branch create: no effect.",
        ),
        Self::ReleasedOriginal(..) => description!(
            "query.runtime.product_branch_create.released_original",
            InvalidInput,
            "Product branch create: released original.",
        ),
        Self::SourceAdmission(cause) => description!(
            "query.runtime.product_branch_create.source_admission",
            from cause,
            "Product branch create: source admission.",
        ),
        Self::Creation(cause) => description!(
            "query.runtime.product_branch_create.creation",
            from cause,
            "Product branch create: creation.",
        ),
        Self::ProductUnpublished(..) => description!(
            "query.runtime.product_branch_create.product_unpublished",
            Indeterminate,
            "Product branch create: product unpublished.",
        ),
    }
});

impl std::error::Error for WorthQueryProductBranchCreateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::SourceAdmission(cause) => Some(cause),
            Self::Creation(cause) => Some(cause),
            Self::ComponentsIncomplete
            | Self::NoEffect(..)
            | Self::ReleasedOriginal(..)
            | Self::ProductUnpublished(..) => None,
        }
    }
}
