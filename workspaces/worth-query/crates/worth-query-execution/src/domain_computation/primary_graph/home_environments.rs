//! Host's entrance to the environments its Home's branches belong to.
use crate::basis::{
    WorthQueryProductBranch, WorthQueryProductBranchCreateError,
    WorthQueryProductBranchCreationContinuation, WorthQueryProductBranchCreationRecovery,
};
use crate::domain_computation::execution_runtime::product_world::EnvironmentGovernance;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_execution_contracts::facade::WorthQueryCommittedDispatchOutboxReadDenial;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::history::BranchId;
use worth_runtime_world::facade::{ProductBranchIncarnation, ProductBranchObservation};

/// Install the Home's fork catalog, once, before any recovered effect is read.
pub fn install_home_environments<S>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    environments: Arc<dyn EnvironmentGovernance>,
) -> bool {
    application
        .inner
        .runtime
        .product_runtime_ref()
        .install_environment_governance(environments)
}

/// The branch's current head, observed for as long as the caller keeps it.
pub fn home_branch_observation<S>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    branch: WorthQueryProductBranch,
) -> Result<
    ProductBranchObservation,
    worth_runtime_world::facade::RuntimeWorldServiceDenial<
        worth_runtime_world::facade::RuntimeWorldBranchAdmissionDenial,
    >,
> {
    application
        .inner
        .runtime
        .product_runtime_ref()
        .owner_ref()
        .observation_port()
        .observe_product_branch_occurrence(branch.occurrence())
}

/// The selector of a product branch this Home's World holds.
pub fn home_product_branch(occurrence: ProductBranchIncarnation) -> WorthQueryProductBranch {
    WorthQueryProductBranch::from_occurrence(occurrence)
}

/// Why an environment's branch could not be created.
#[derive(Debug)]
pub enum WorthQueryEnvironmentBranchDenial {
    Fork(Box<WorthQueryProductBranchCreateError>),
    /// Nothing was created.
    NoEffect,
    /// Creation began and its end is not known. Reopen the Home to settle it.
    Unsettled,
}

worth_query_admission::query_denial_report!(
    WorthQueryEnvironmentBranchDenial,
    "query.host.environment_branch", "The Home could not create the environment's branch.",
    match {
        Self::Fork(cause) => (from cause.as_ref()),
        Self::NoEffect => (Conflict),
        Self::Unsettled => (Indeterminate, worth_execution::report::Disposition::Escalate),
    }
);

/// Create the branch an environment declared as `name` from the head of
/// `source`, and drive it to its end. Nothing is copied until it is written.
pub fn create_environment_branch<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    phase: &WorthQueryAdvancementPhase<'_>,
    execution: &ExecutionRequest<'_, '_>,
    source: WorthQueryProductBranch,
    name: &str,
) -> Result<ProductBranchIncarnation, WorthQueryEnvironmentBranchDenial> {
    create_copied_branch(application, phase, execution, source, |fork| {
        fork.with_declared_name(name.to_owned())
    })
}

/// Create the branch `named` names, with its own copy of `source`'s records.
pub(super) fn create_copied_branch<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    phase: &WorthQueryAdvancementPhase<'_>,
    execution: &ExecutionRequest<'_, '_>,
    source: WorthQueryProductBranch,
    named: impl FnOnce(
        crate::basis::WorthQueryProductBranchFork<'_>,
    ) -> crate::basis::WorthQueryProductBranchFork<'_>,
) -> Result<ProductBranchIncarnation, WorthQueryEnvironmentBranchDenial> {
    use WorthQueryEnvironmentBranchDenial as Denial;
    use WorthQueryProductBranchCreateError as Failure;
    let created = named(application.branches().fork(source))
        .components(|owners| owners.fork_relational().reuse_exact_signal_basis())
        .create(phase);
    match created {
        Ok(branch) => Ok(branch.occurrence()),
        Err(Failure::ProductUnpublished(recovery)) => drive_creation(phase, execution, recovery),
        Err(Failure::NoEffect(_) | Failure::ReleasedOriginal(_)) => Err(Denial::NoEffect),
        Err(cause) => Err(Denial::Fork(Box::new(cause))),
    }
}

/// Drive one begun creation to the end its owners decide.
pub(super) fn drive_creation(
    phase: &WorthQueryAdvancementPhase<'_>,
    execution: &ExecutionRequest<'_, '_>,
    mut recovery: WorthQueryProductBranchCreationRecovery,
) -> Result<ProductBranchIncarnation, WorthQueryEnvironmentBranchDenial> {
    use WorthQueryEnvironmentBranchDenial as Denial;
    loop {
        use WorthQueryProductBranchCreationContinuation as Continued;
        match recovery.continue_in_advancement(phase) {
            Ok(Continued::Performed(branch)) => return Ok(branch.occurrence()),
            Ok(Continued::NoEffect(_) | Continued::ReleasedOriginal(_)) => {
                return Err(Denial::NoEffect)
            }
            Err(failure)
                if failure.denial()
                    == crate::basis::WorthQueryProductBranchRecoveryDenial::Busy
                    && execution.consult().is_ok() =>
            {
                recovery = failure.into_recovery();
                std::thread::yield_now();
            }
            Err(_) => return Err(Denial::Unsettled),
        }
    }
}

/// One external effect a branch can see, and the branch that committed it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryBranchOutboundEffect {
    committed_on: BranchId,
    correlation: [u8; 32],
    effect: String,
    protocol: worth_foundational::facade::BoundaryProtocolIdentity,
    protocol_version: worth_foundational::facade::BoundaryProtocolVersion,
    payload: Vec<u8>,
}

impl WorthQueryBranchOutboundEffect {
    pub const fn committed_on(&self) -> &BranchId {
        &self.committed_on
    }

    /// The token every record of this effect carries.
    pub const fn correlation_token(&self) -> &[u8; 32] {
        &self.correlation
    }

    pub fn effect(&self) -> &str {
        &self.effect
    }

    pub const fn protocol(&self) -> &worth_foundational::facade::BoundaryProtocolIdentity {
        &self.protocol
    }

    pub const fn protocol_version(&self) -> worth_foundational::facade::BoundaryProtocolVersion {
        self.protocol_version
    }

    /// Exactly the bytes the effect co-committed.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// Every effect visible on the observed branch, in commit order. The rows are
/// the co-committed outbox itself: nothing else records them.
pub fn home_branch_outbound_effects<S>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
    branch: &ProductBranchObservation,
) -> Result<Vec<WorthQueryBranchOutboundEffect>, WorthQueryCommittedDispatchOutboxReadDenial> {
    Ok(application
        .inner
        .runtime
        .primary_provider_ref()
        .branch_dispatch_rows(execution, branch.basis().relational_basis())?
        .into_iter()
        .map(|(committed_on, row)| WorthQueryBranchOutboundEffect {
            committed_on,
            correlation: *row.correlation.bytes(),
            effect: row.effect,
            protocol: row.protocol_identity,
            protocol_version: row.protocol_version,
            payload: row.payload,
        })
        .collect())
}
