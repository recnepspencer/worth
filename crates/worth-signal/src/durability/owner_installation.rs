//! An installation owner observes actual recovered source before service begins.
use super::SignalReadmittedConditionalContract;
use crate::data::graph::SignalGraph;
use worth_foundational::facade::DurableSignalBranchIdentity;

/// Read-only source from a recovered branch or a private owner fork.
/// This descriptive view grants no serving or publication authority.
pub struct SignalAuthoredBranchInstallation<'a> {
    graph: &'a SignalGraph,
    branch: DurableSignalBranchIdentity,
    contracts: &'a [SignalReadmittedConditionalContract],
    bridge_section: &'a [u8],
}
impl<'a> SignalAuthoredBranchInstallation<'a> {
    pub(crate) fn new(
        graph: &'a SignalGraph,
        branch: DurableSignalBranchIdentity,
        contracts: &'a [SignalReadmittedConditionalContract],
        bridge_section: &'a [u8],
    ) -> Self {
        Self {
            graph,
            branch,
            contracts,
            bridge_section,
        }
    }
    pub fn graph(&self) -> &SignalGraph {
        self.graph
    }
    /// The installation samples the receiving graph's serving clock.
    pub fn time_sampler(&self) -> &worth_execution::time::TimeSampler {
        self.graph.time_sampler()
    }

    pub fn branch(&self) -> DurableSignalBranchIdentity {
        self.branch
    }
    pub fn contracts(&self) -> &[SignalReadmittedConditionalContract] {
        self.contracts
    }
    pub fn bridge_section(&self) -> &[u8] {
        self.bridge_section
    }
}

/// The installing owner retains its own typed reason when it refuses a branch.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct SignalAuthoredInstallationRefused;

/// Rebind another owner's declarations to the actual immutable recovered graph.
/// Signal invokes this once for each live branch, before admitting any service.
pub trait SignalAuthoredOwnerInstallation {
    fn readmit_branch(
        &mut self,
        branch: SignalAuthoredBranchInstallation<'_>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), SignalAuthoredInstallationRefused>;
}

/// A composition whose only authored owner is Signal has no Bridge installation.
pub struct SignalOnlyOwnerInstallation;
impl SignalAuthoredOwnerInstallation for SignalOnlyOwnerInstallation {
    fn readmit_branch(
        &mut self,
        branch: SignalAuthoredBranchInstallation<'_>,
        _execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), SignalAuthoredInstallationRefused> {
        if branch.bridge_section().is_empty() {
            Ok(())
        } else {
            Err(SignalAuthoredInstallationRefused)
        }
    }
}

pub(crate) fn readmit_retained_programme_projection(
    graph: &SignalGraph,
    definition: &super::SignalDefinitionTransitionArtifact,
    contracts: &[crate::data::conditional_execution::InstalledSignalConditionalContract],
    installation: &mut dyn SignalAuthoredOwnerInstallation,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<(), crate::branch::owner_services::SignalDurableSourceDenial> {
    use crate::branch::owner_services::SignalDurableSourceDenial as D;
    let count = definition.conditional_occurrences().len();
    if contracts.len() != count {
        return Err(D::DescriptorMismatch);
    }
    let bytes = count
        .checked_mul(std::mem::size_of::<
            crate::durability::SignalReadmittedConditionalContract,
        >())
        .ok_or_else(|| {
            D::Readmission(Box::new(
                crate::durability::SignalOwnerReadmissionDenial::MetadataCapacity,
            ))
        })?;
    let _memory = execution
        .reserve_retained_memory(bytes as u64)
        .map_err(|cause| {
            D::Readmission(Box::new(
                crate::durability::SignalOwnerReadmissionDenial::Request(cause),
            ))
        })?;
    let mut installed = Vec::with_capacity(count);
    for (occurrence, contract) in definition.conditional_occurrences().zip(contracts) {
        if occurrence.node().index() != contract.node().index()
            || occurrence.node().generation() != contract.node().generation()
        {
            return Err(D::DescriptorMismatch);
        }
        contract
            .bind_for_conditional_service(graph)
            .ok_or(D::DescriptorMismatch)?;
        installed.push(crate::durability::SignalReadmittedConditionalContract::new(
            occurrence,
            contract.clone(),
        ));
    }
    installation
        .readmit_branch(
            crate::durability::SignalAuthoredBranchInstallation::new(
                graph,
                definition.branch(),
                &installed,
                definition.bridge_bytes(),
            ),
            execution,
        )
        .map_err(|_| {
            D::Readmission(Box::new(
                crate::durability::SignalOwnerReadmissionDenial::InstallationRefused(
                    definition.branch(),
                ),
            ))
        })
}
