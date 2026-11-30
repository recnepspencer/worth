//! Diffing two commits of a Home, and merging one branch into another.
//!
//! World answers for ancestry, Relational for what each commit touched and what
//! it holds, and `worth_merge_algebra` for what both sides' changes make.

mod change;
mod conflict;
mod correspondence;
mod counters;
mod denial;
mod describe;
mod diff;
mod draft;
mod entities;
mod entity_draft;
mod intents;
mod policies;
mod records;
mod regions;
mod relation_draft;
mod relations;
mod settlement;

pub use change::{WorthQueryRecordChange, WorthQuerySemanticChange};
pub use conflict::{
    WorthQueryConflictKind, WorthQueryConflictSubject, WorthQueryMergeConflict,
    WorthQueryMergedColumn, WorthQueryMergedEntity, WorthQueryViolatedRule,
};
pub use denial::WorthQueryBranchMergeDenial;
pub use diff::{WorthQueryDiffCursor, WorthQueryDiffPage, WorthQuerySemanticDiff};
pub use policies::{
    WorthQueryComparedValues, WorthQueryCustomPolicyIdentity, WorthQueryMergeComparator,
    WorthQueryMergePolicies, WorthQuerySetDiscipline,
};
pub use worth_merge_algebra::reconciler::{ComparatorVerdict, ConcurrentRule, CustomPolicyLaws};

use worth_execution::ExecutionRequest;
use worth_proof::AdmittedReferenceMove;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    ProductPublicationBindingInternalPort as _, ProductRuntimeInternalPort as _,
};
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::mvcc::ValidatedRelationalProposal;
use worth_runtime_world::facade::{
    CompositeCommitIdentity, CompositeRuntimeWorldCommit, ProductBranchObservation,
};

use self::draft::DraftBasis;
use self::regions::MergeRegions;
use self::settlement::JudgedMerge;
use self::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::home_branch_catalog::admit_reference_move;
use crate::domain_computation::primary_graph::home_environments::home_product_branch;
use crate::domain_computation::primary_graph::home_world_management::home_world_ports;
use crate::domain_computation::primary_graph::{
    WorthQueryAdvancementPhase, WorthQueryPrimaryGraphApplicationRuntime,
};

/// What a merge would do. Nothing is written.
#[derive(Debug)]
pub struct WorthQueryMergePreview {
    changes: Vec<WorthQuerySemanticChange>,
    conflicts: Vec<WorthQueryMergeConflict>,
    bases: Vec<CompositeCommitIdentity>,
    records_read: usize,
    commits_walked: usize,
}

impl WorthQueryMergePreview {
    /// What the merge changes on the target.
    pub fn changes(&self) -> &[WorthQuerySemanticChange] {
        &self.changes
    }

    /// A merge with a conflict is not published.
    pub fn conflicts(&self) -> &[WorthQueryMergeConflict] {
        &self.conflicts
    }

    /// Every maximal common ancestor. More than one is a criss-cross, where
    /// each of them has to give the same result.
    pub fn bases(&self) -> &[CompositeCommitIdentity] {
        &self.bases
    }

    /// Records the merge read because a commit since a base touched them.
    pub const fn records_read(&self) -> usize {
        self.records_read
    }

    pub const fn commits_walked(&self) -> usize {
        self.commits_walked
    }
}

#[derive(Debug)]
pub enum WorthQueryPreviewOutcome {
    /// The target already holds everything the source does.
    AlreadyCurrent,
    Preview(WorthQueryMergePreview),
}

#[derive(Debug)]
pub enum WorthQueryMergeOutcome {
    AlreadyCurrent,
    /// Nothing was published.
    Conflicted(WorthQueryMergePreview),
    /// One commit of the target, whose second parent is the source's head.
    Merged {
        revision: u64,
        merged: WorthQueryMergePreview,
    },
}

/// One decided merge, ready to publish.
enum Decided {
    AlreadyCurrent,
    Conflicted(WorthQueryMergePreview),
    Clean(WorthQueryMergePreview, ValidatedRelationalProposal),
}

/// The net changes from one commit to another.
pub fn diff_commits<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    from: &ProductBranchObservation,
    to: &ProductBranchObservation,
) -> Result<WorthQuerySemanticDiff, Denial> {
    let provider = application.inner.runtime.primary_provider_ref();
    let graph = provider.graph_ref();
    let port = home_world_ports(application).branch_port();
    let regions = MergeRegions::find(&port, execution, from, to)?;
    graph.with_runtime(execution, |runtime| {
        diff::DiffBasis {
            runtime,
            execution,
            layout: &graph.layout_ref(),
        }
        .between(&regions, from, to)
    })
}

/// What merging `source` into `target` would do.
pub fn preview_branch_merge<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    policies: &WorthQueryMergePolicies<Schema>,
    target: &ProductBranchObservation,
    source: &ProductBranchObservation,
) -> Result<WorthQueryPreviewOutcome, Denial> {
    Ok(
        match decide(application, phase, policies, target, source)? {
            Decided::AlreadyCurrent => WorthQueryPreviewOutcome::AlreadyCurrent,
            Decided::Conflicted(preview) | Decided::Clean(preview, _) => {
                WorthQueryPreviewOutcome::Preview(preview)
            }
        },
    )
}

/// The target's head about to record a merge of the source's.
pub fn merging_head(
    target: &ProductBranchObservation,
    source: &ProductBranchObservation,
) -> Result<ProductBranchObservation, Denial> {
    target
        .clone()
        .merging(source.clone())
        .map_err(Denial::Merge)
}

/// Merge `source` into `target` while `target` is still its branch's head.
/// `admitted` was decided for that head and this move.
pub fn merge_branch<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    scope: &WorthQueryRequestScope,
    policies: &WorthQueryMergePolicies<Schema>,
    (target, source): (&ProductBranchObservation, &ProductBranchObservation),
    admitted: &AdmittedReferenceMove,
) -> Result<WorthQueryMergeOutcome, Denial> {
    let (merged, proposal) = match decide(application, phase, policies, target, source)? {
        Decided::AlreadyCurrent => return Ok(WorthQueryMergeOutcome::AlreadyCurrent),
        Decided::Conflicted(preview) => return Ok(WorthQueryMergeOutcome::Conflicted(preview)),
        Decided::Clean(merged, proposal) => (merged, proposal),
    };
    let decided = admit_reference_move(application, merging_head(target, source)?, admitted)?;
    let mut binding = application
        .inner
        .runtime
        .product_runtime_ref()
        .publication_binding(decided);
    let program = selected_program(application, phase, target)?;
    if let Some(program) = &program {
        binding
            .retain_selected_program_source(program)
            .map_err(|_| Denial::ProgramMismatch)?;
    }
    let execution =
        phase.checked_execution_request_for(application.inner.runtime.product_runtime_ref())?;
    let revision = settlement::publish(application, &binding, proposal, scope, execution)?;
    Ok(WorthQueryMergeOutcome::Merged { revision, merged })
}

fn decide<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    policies: &WorthQueryMergePolicies<Schema>,
    target: &ProductBranchObservation,
    source: &ProductBranchObservation,
) -> Result<Decided, Denial> {
    if target.selected_commit() == source.selected_commit() {
        return Ok(Decided::AlreadyCurrent);
    }
    let execution =
        &phase.checked_execution_request_for(application.inner.runtime.product_runtime_ref())?;
    let provider = application.inner.runtime.primary_provider_ref();
    let graph = provider.graph_ref();
    let layout = graph.layout_ref();
    if layout.declares_persistent_names() {
        return Err(Denial::NamingMergeNotYetAdmitted);
    }
    let program = |observed| selected_program(application, phase, observed);
    if program(target)? != program(source)? {
        return Err(Denial::ProgramMismatch);
    }
    let policies = policies.install(&layout)?;
    let port = home_world_ports(application).branch_port();
    let regions = MergeRegions::find(&port, execution, target, source)?;
    let mut bases = regions.bases().map(CompositeRuntimeWorldCommit::identity);
    if bases.any(|base| base == source.selected_commit()) {
        return Ok(Decided::AlreadyCurrent);
    }
    graph.with_runtime(execution, |runtime| {
        DraftBasis {
            graph,
            runtime,
            execution,
            layout: &layout,
            policies: &policies,
            regions: &regions,
            target,
            source,
        }
        .decide()
    })
}

impl DraftBasis<'_> {
    /// Draft the merge, and judge it where nothing in it conflicts.
    fn decide(&self) -> Result<Decided, Denial> {
        let draft = self.draft()?;
        if draft.source_unchanged {
            return Ok(Decided::AlreadyCurrent);
        }
        let bases = self.regions.bases();
        let mut preview = WorthQueryMergePreview {
            changes: draft.changes,
            conflicts: draft.conflicts,
            bases: bases.map(|base| *base.identity()).collect(),
            records_read: draft.touched,
            commits_walked: self.regions.walked(),
        };
        if !preview.conflicts.is_empty() {
            return Ok(Decided::Conflicted(preview));
        }
        let basis = self.target.basis().relational_basis();
        let batch = draft.intents.into_batch();
        match settlement::judge(self.runtime, self.execution, basis, batch)? {
            JudgedMerge::Admitted(proposal) => Ok(Decided::Clean(preview, proposal)),
            JudgedMerge::Violates(conflict) => {
                preview.conflicts.push(conflict);
                Ok(Decided::Conflicted(preview))
            }
        }
    }
}

/// The program a branch runs, where the Home rosters its programs.
fn selected_program<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    observed: &ProductBranchObservation,
) -> Result<
    Option<crate::domain_computation::primary_graph::WorthQuerySelectedProgramInspection>,
    Denial,
> {
    use crate::domain_computation::primary_graph::WorthQuerySelectedProgramInspectionDenial as Inspection;
    let branch = home_product_branch(observed.lifecycle_incarnation());
    let selected = application
        .on_branch(branch)
        .select(phase)
        .map_err(|_| Denial::Moved)?;
    match selected.inspect_selected_program() {
        Ok(program) => Ok(Some(program)),
        Err(Inspection::ProgramSupportUnavailable) => Ok(None),
        Err(_) => Err(Denial::RecordUnreadable),
    }
}
