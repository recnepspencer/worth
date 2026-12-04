//! Replace an application head only while the candidate's exact source is current.
use super::*;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_runtime_world::facade::{
    CompositeCommitIdentity, ProductBranchCurrentnessFailure, ProductBranchObservation,
};

use worth_relational::facade::branch::RelationalBranchBasisDenial;
use worth_runtime_world::facade::{RuntimeWorldBranchAdmissionDenial, RuntimeWorldServiceDenial};

#[derive(Debug)]
pub enum WorthQueryExpectedProductBranchAdoptionDenial {
    ForeignPhase,
    Stopped(WorthQueryAdvancementDenial),
    /// The application's actual head slot no longer names the selected source.
    HeadReplaced,
    CandidateAdmission(crate::basis::WorthQueryProductBranchAdmissionDenial),
    SourceBasis(RelationalBranchBasisDenial),
    CandidateBasis(RelationalBranchBasisDenial),
    HeadAdmission(RuntimeWorldServiceDenial<RuntimeWorldBranchAdmissionDenial>),
    HeadMoved,
    /// The candidate moved after the adoption was decided.
    CandidateMoved,
    Merge(crate::facade::branch_merge::WorthQueryBranchMergeDenial),
    ProductRoot(worth_runtime_world::facade::ProductRootAdoptionDenial),
}

worth_query_admission::query_denial_report!(
    WorthQueryExpectedProductBranchAdoptionDenial,
    "query.host.branch_adoption", "The branch adoption was refused.",
    match {
        Self::ForeignPhase => (InvalidInput),
        Self::Stopped(cause) => (from cause),
        Self::HeadReplaced
        | Self::HeadMoved
        | Self::CandidateMoved
        | Self::SourceBasis(_)
        | Self::CandidateBasis(_) => (Conflict),
        Self::CandidateAdmission(cause) => (from cause),
        Self::HeadAdmission(cause) => (from cause),
        Self::ProductRoot(cause) => (from cause),
        Self::Merge(cause) => (from cause),
    }
);

enum AdoptionTarget<'head> {
    ApplicationHead(&'head mut WorthQueryProductBranch),
    ProductRoot(Option<&'head str>),
    /// The root, if the candidate still selects the decided commit.
    ProductRootAt(&'head CompositeCommitIdentity),
}

type AdoptedProductRoot = (WorthQueryProductBranch, CompositeCommitIdentity);

/// Holds the admitted candidate until the caller releases its root-slot guard.
#[must_use]
pub struct WorthQueryProductRootAdoption {
    outcome: Result<AdoptedProductRoot, WorthQueryExpectedProductBranchAdoptionDenial>,
    lease: Option<WorthQueryProductBranchLease>,
}

impl WorthQueryProductRootAdoption {
    /// The candidate observation World accepted as the new root.
    pub fn adopted_head(&self) -> Option<&ProductBranchObservation> {
        self.outcome.as_ref().ok()?;
        self.lease.as_ref().map(|lease| lease.observation())
    }

    pub fn into_outcome(
        self,
    ) -> Result<AdoptedProductRoot, WorthQueryExpectedProductBranchAdoptionDenial> {
        self.outcome
    }
}

/// Adoption did not change the supplied head. Candidate effects still exist;
/// the returned continuation retains their ordinary close/recovery custody.
#[must_use = "retain or close the candidate returned by failed adoption"]
pub struct WorthQueryExpectedProductBranchAdoptionFailure<'runtime, Schema> {
    candidate: WorthQueryExpectedProductBranch<'runtime, Schema>,
    denial: WorthQueryExpectedProductBranchAdoptionDenial,
}

impl<'runtime, Schema: ApplicationSchema> WorthQueryExpectedProductBranch<'runtime, Schema> {
    /// Replace the application's actual head slot with this candidate.
    ///
    /// This synchronizes with ordinary commits and closes on both branches.
    /// Native validates their component bases and World holds both exact heads
    /// current across the slot replacement. The original request's liveness is
    /// checked inside those guards. No authored operation runs here.
    /// On success, close the returned previous branch through ordinary lifecycle
    /// handling after updating any application metadata. A later close refusal
    /// does not undo the already adopted head.
    pub fn adopt(
        self,
        head: &mut WorthQueryProductBranch,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> Result<
        WorthQueryProductBranch,
        WorthQueryExpectedProductBranchAdoptionFailure<'runtime, Schema>,
    > {
        let mut lease = None;
        let expected = self.source.observation().clone();
        self.adopt_into(
            AdoptionTarget::ApplicationHead(head),
            &expected,
            phase,
            &mut lease,
        )
        .map(|(previous, _)| previous)
        .map_err(|denial| WorthQueryExpectedProductBranchAdoptionFailure {
            candidate: self,
            denial,
        })
    }

    /// Adopt at the serving World's root. A Directory World acknowledges the
    /// new root selection in its journal before making it visible.
    #[doc(hidden)]
    pub fn adopt_product_root(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        group_label: Option<&str>,
    ) -> WorthQueryProductRootAdoption {
        let mut lease = None;
        let outcome = self.adopt_into(
            AdoptionTarget::ProductRoot(group_label),
            self.source.observation(),
            phase,
            &mut lease,
        );
        WorthQueryProductRootAdoption { outcome, lease }
    }

    /// Adopt the decided commit at the serving World's root, under the decision
    /// its authorization owner made for the root's head.
    pub(super) fn adopt_decided_product_root(
        &self,
        expected_source: &ProductBranchObservation,
        decided: &CompositeCommitIdentity,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> WorthQueryProductRootAdoption {
        let mut lease = None;
        let outcome = self.adopt_into(
            AdoptionTarget::ProductRootAt(decided),
            expected_source,
            phase,
            &mut lease,
        );
        WorthQueryProductRootAdoption { outcome, lease }
    }

    fn adopt_into(
        &self,
        target: AdoptionTarget<'_>,
        expected_source: &ProductBranchObservation,
        phase: &WorthQueryAdvancementPhase<'_>,
        retained_lease: &mut Option<WorthQueryProductBranchLease>,
    ) -> Result<AdoptedProductRoot, WorthQueryExpectedProductBranchAdoptionDenial> {
        use WorthQueryExpectedProductBranchAdoptionDenial as Denial;
        let application = self.application;
        let execution =
            execution_request_for(phase, application.inner.runtime.product_runtime_ref())
                .map_err(|_foreign| Denial::ForeignPhase)?;
        execution.check_live().map_err(adoption_stopped)?;
        let selected = match &target {
            AdoptionTarget::ApplicationHead(head) => **head,
            AdoptionTarget::ProductRoot(_) | AdoptionTarget::ProductRootAt(_) => {
                application.current_world()
            }
        };
        if selected != self.source.product_branch() {
            return Err(Denial::HeadReplaced);
        }
        let mut occurrences = [
            self.source.product_branch().occurrence(),
            self.branch.occurrence(),
        ];
        occurrences.sort_unstable();
        let lanes = occurrences.map(|occurrence| {
            application
                .inner
                .runtime
                .primary_provider_ref()
                .application_branch_commit_lane_for_occurrence(occurrence)
        });
        let _first = lanes[0].enter();
        let _second = (occurrences[0] != occurrences[1]).then(|| lanes[1].enter());
        let candidate = application
            .inner
            .runtime
            .product_runtime_ref()
            .admit_product_occurrence(self.branch.occurrence())
            .map_err(Denial::CandidateAdmission)?;
        let candidate = retained_lease.insert(candidate);
        if let AdoptionTarget::ProductRootAt(decided) = &target {
            if candidate.observation().selected_commit() != *decided {
                return Err(Denial::CandidateMoved);
            }
        }
        let _custody = if matches!(
            target,
            AdoptionTarget::ProductRoot(_) | AdoptionTarget::ProductRootAt(_)
        ) {
            super::super::super::branch_merge::obligation_custody::lock_admitted(
                application,
                &execution,
                expected_source,
                candidate.observation(),
            )
            .map_err(Denial::Merge)?
        } else {
            None
        };
        if matches!(
            target,
            AdoptionTarget::ProductRoot(_) | AdoptionTarget::ProductRootAt(_)
        ) {
            crate::domain_computation::primary_graph::product_operation::branch_merge::emergency_elevation::check_root_advance(
                application, &execution, expected_source, candidate.observation(),
            ).map_err(Denial::Merge)?;
        }
        application
            .inner
            .runtime
            .primary_provider_ref()
            .graph_ref()
            .with_runtime(&execution, |native| {
                let basis = native.owner_component_services().basis_port();
                basis
                    .compare_current_exact(self.source.relational_basis())
                    .map_err(Denial::SourceBasis)?;
                basis
                    .compare_current_exact(candidate.relational_basis())
                    .map_err(Denial::CandidateBasis)?;
                self.adopt_while_heads_current(target, candidate, expected_source, &execution)
            })
    }

    fn adopt_while_heads_current(
        &self,
        target: AdoptionTarget<'_>,
        candidate: &WorthQueryProductBranchLease,
        expected: &ProductBranchObservation,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<AdoptedProductRoot, WorthQueryExpectedProductBranchAdoptionDenial> {
        use WorthQueryExpectedProductBranchAdoptionDenial as Denial;
        let application = self.application;
        let world = application.inner.runtime.product_runtime_ref().owner_ref();
        let head = match target {
            AdoptionTarget::ProductRoot(_) | AdoptionTarget::ProductRootAt(_) => {
                use worth_runtime_world::facade::ProductRootAdoptionDenial as World;
                let group_label = match target {
                    AdoptionTarget::ProductRoot(label) => label,
                    _ => None,
                };
                return match world.branch_port().adopt_workspace_root(
                    execution,
                    expected,
                    candidate.observation(),
                    group_label,
                ) {
                    Ok(()) => {
                        crate::domain_computation::execution_runtime::product_world::commit_pulse::note_publication();
                        Ok((
                            self.source.product_branch(),
                            candidate.observation().selected_commit().clone(),
                        ))
                    }
                    Err(World::Stopped(cause)) => Err(adoption_stopped(cause)),
                    Err(cause) => Err(match cause {
                        World::RootReplaced => Denial::HeadReplaced,
                        World::HeadMoved => Denial::HeadMoved,
                        cause => Denial::ProductRoot(cause),
                    }),
                };
            }
            AdoptionTarget::ApplicationHead(head) => head,
        };
        let world = world.observation_port();
        match world.while_product_branches_current(
            expected,
            candidate.observation(),
            (),
            |(), _source, _candidate_branch| {
                execution.check_live()?;
                Ok((
                    std::mem::replace(head, self.branch),
                    candidate.observation().selected_commit().clone(),
                ))
            },
        ) {
            Ok(adopted) => adopted.map_err(adoption_stopped),
            Err(ProductBranchCurrentnessFailure::ExpectedHeadUnavailable(())) => {
                Err(Denial::HeadMoved)
            }
            Err(ProductBranchCurrentnessFailure::AdmissionDenied { denial, .. }) => {
                Err(Denial::HeadAdmission(denial))
            }
        }
    }
}

fn adoption_stopped(
    stop: worth_execution::MapKernelStop,
) -> WorthQueryExpectedProductBranchAdoptionDenial {
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_contribution::advancement_kernel_stop;

    WorthQueryExpectedProductBranchAdoptionDenial::Stopped(advancement_kernel_stop(stop))
}

impl<'runtime, Schema> WorthQueryExpectedProductBranchAdoptionFailure<'runtime, Schema> {
    pub fn denial(&self) -> &WorthQueryExpectedProductBranchAdoptionDenial {
        &self.denial
    }

    pub fn into_parts(
        self,
    ) -> (
        WorthQueryExpectedProductBranch<'runtime, Schema>,
        WorthQueryExpectedProductBranchAdoptionDenial,
    ) {
        (self.candidate, self.denial)
    }
}

impl<Schema> std::fmt::Debug for WorthQueryExpectedProductBranchAdoptionFailure<'_, Schema> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryExpectedProductBranchAdoptionFailure")
            .field("branch", &self.candidate.branch)
            .field("denial", &self.denial)
            .finish()
    }
}
