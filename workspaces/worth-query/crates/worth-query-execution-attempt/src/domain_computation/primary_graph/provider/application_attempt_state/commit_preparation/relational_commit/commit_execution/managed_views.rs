//! Optional managed-view work is admitted against the sealed candidate before World effect.

use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
use worth_relational::facade::{
    branch::AdmittedRelationalBranchBasis,
    history::CommitId,
    identity::VersionId,
    mvcc::{PreparedRelationalChangeSummaryBudget, PreparedRelationalCommitCandidate},
    transactions::CommitResult,
};
use worth_runtime_world::facade::CompositeCommitIdentity;

use crate::domain_computation::{
    execution_runtime::product_world::{
        WorthQueryProductPublicationBinding, WorthQueryProductPublicationReceipt,
    },
    primary_graph::provider::WorthQueryPrimaryGraphProvider,
};
use crate::ports::{PreparedManagedViewPublicationPort, ViewPublicationBasis};

const MAXIMUM_CHANGED_RECORDS: usize = 100_000;
const MAXIMUM_ASPECT_SCOPES: usize = 100_000;
const MAXIMUM_VIEW_CHANGES: usize = 500_000;
const MAXIMUM_VIEW_WORK_UNITS: usize = 1_000_000;

pub struct PreparedViewPublication {
    plan: Box<dyn PreparedManagedViewPublicationPort>,
    expected_after: Option<(u64, VersionId, CommitId)>,
}

pub fn prepare(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    provider: &WorthQueryPrimaryGraphProvider,
    product: &WorthQueryProductPublicationBinding,
    candidate: &PreparedRelationalCommitCandidate,
) -> Option<PreparedViewPublication> {
    let registry = provider.managed_views_execution()?;
    let observation = product.observation();
    let relational = observation.basis().relational_basis();
    let descriptor = relational.descriptor();
    let basis = ViewPublicationBasis {
        before: observation.selected_commit(),
        relational_branch: relational.identity().branch_id(),
        product_branch: observation.branch_identity(),
        incarnation: observation.lifecycle_incarnation(),
    };
    let summary = provider.graph.with_runtime(execution, |runtime| {
        runtime.preparation_port().summarize_prepared_candidate(
            candidate,
            PreparedRelationalChangeSummaryBudget {
                max_records: MAXIMUM_CHANGED_RECORDS,
                max_aspect_scopes: MAXIMUM_ASPECT_SCOPES,
            },
        )
    });
    let admissible = summary.ok().filter(|summary| {
        summary.runtime_instance_id == descriptor.runtime_instance_id()
            && &summary.branch_id == descriptor.branch_id()
            && summary.before_commit_id
                == relational
                    .observation()
                    .commit_receipt()
                    .map(|receipt| receipt.commit_id)
            && summary.before_root_identity == descriptor.root_identity()
    });
    let (plan, has_changes) = registry.prepare_view_publication(
        basis,
        admissible.as_ref(),
        MAXIMUM_VIEW_CHANGES,
        MAXIMUM_VIEW_WORK_UNITS,
    )?;
    let expected_after = admissible.filter(|_| has_changes).map(|summary| {
        (
            summary.after_root_identity,
            summary.after_version,
            summary.after_commit_id,
        )
    });
    Some(PreparedViewPublication {
        plan,
        expected_after,
    })
}

impl PreparedViewPublication {
    pub fn apply(
        self,
        committed: Option<&CommitResult>,
        next_basis: &AdmittedRelationalBranchBasis,
        product: &WorthQueryProductPublicationReceipt,
    ) {
        let after: &CompositeCommitIdentity = product.publication().commit().identity();
        let exact = self.expected_after.zip(committed).is_some_and(
            |((root, version, commit), committed)| {
                next_basis.descriptor().root_identity() == root
                    && committed.snapshot.version_id() == version
                    && committed.commit.commit_id == commit
            },
        );
        if exact {
            self.plan.apply(after);
        } else {
            self.plan.apply_cold(after);
        }
    }
}
