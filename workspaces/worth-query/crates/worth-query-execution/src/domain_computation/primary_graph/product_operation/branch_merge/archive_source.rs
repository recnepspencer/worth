//! Exact performed native artifacts for the retained source of a merge review.

use std::mem::size_of;

use worth_execution::{
    ExecutionAllocationDenialClass, ExecutionArray, ExecutionMemoryReservation,
    ExecutionOrderedMap, ExecutionOrderedMapDenial, ExecutionRequest, ExecutionRequestArrayBuilder,
    ExecutionRequestArrayDenial,
};
use worth_foundational::facade::{ContentRefId, HomeIncarnationDomain};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_installation::facade::{
    ApplicationSchema, WORTH_QUERY_PORTABLE_PACKAGE_MAX_LOGICAL_EXPORT_BYTES,
};
use worth_relational::facade::content::{
    RelationalContentDenial, RelationalContentFrame, MAXIMUM_STAGED_CONTENT_BYTES,
};
use worth_relational::facade::durability::{
    RelationalCanonicalCommitArtifact, RelationalCanonicalCommitArtifactEncodeDenial,
    RelationalCanonicalCommitArtifactRefusal,
};
use worth_relational::facade::history::CommitId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::RelationalExecutionDenialCause;
use worth_runtime_world::facade::{
    CompositeCommitIdentity, CompositeRuntimeWorldCommit, ProductBranchObservation,
    RetainedCommitRange,
};

use super::archive_change::{
    portable_change, unportable, WorthQueryUnportableSource as Unportable,
};
use super::archive_frontier::retained_fingerprint;
use super::emergency_elevation::ElevationKinds;
use super::{custody, regions::WALKED_COMMITS, Denial, WorthQueryAdmittedDisclosure};
use crate::domain_computation::primary_graph::home_world_management::home_world_ports;
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use {
    crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

/// Retained history outside an archive, as this Home sealed it.
pub struct WorthQueryReviewArchiveFrontier {
    pub ordinal: u64,
    pub fingerprint: [u8; 32],
}

pub struct WorthQueryReviewArchiveSource {
    pub epoch: [u8; 32],
    pub home: HomeIncarnationDomain,
    /// The head the review merges into.
    pub target: WorthQueryReviewArchiveFrontier,
    /// The parents the source's commits stand on, which the target holds.
    pub frontiers: ExecutionArray<WorthQueryReviewArchiveFrontier>,
    pub commits: ExecutionArray<WorthQueryReviewArchiveCommit>,
    pub content: ExecutionOrderedMap<ContentRefId, RelationalContentFrame>,
}

pub struct WorthQueryReviewArchiveCommit {
    pub ordinal: u64,
    pub mainline: u64,
    pub merged_source: Option<u64>,
    /// The sealed bodies it authored, oldest first. A branch's creation has none.
    pub artifacts: ExecutionArray<RelationalCanonicalCommitArtifact>,
}

/// Capture every commit the source has and the target does not. Callers must
/// first admit full disclosure of both sides and check the packet against its
/// review custody. `imported` are the Native commits this Home's imports
/// authored: what another Home authored leaves only in its own archive.
pub fn capture_review_archive_source<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    disclosure: &WorthQueryAdmittedDisclosure,
    (target, source): (&ProductBranchObservation, &ProductBranchObservation),
    imported: &ExecutionOrderedMap<u64, ()>,
) -> Result<WorthQueryReviewArchiveSource, Denial> {
    if !disclosure.0.is_whole() {
        return Err(Denial::DisclosureInsufficient);
    }
    let target_program = custody::selected_program(application, phase, target)?;
    let source_program = custody::selected_program(application, phase, source)?;
    custody::admit_programs(&target_program, &source_program)?;
    let program = source_program.ok_or(Denial::ProgramVersionMismatch)?;
    let epoch = *program.revision().as_bytes();
    let execution = phase.checked_execution_request_for(application.product_runtime())?;
    let port = home_world_ports(application).branch_port();
    let itself = port.merge_bases(&execution, target, target)?;
    let below = itself.commits().next().ok_or(Denial::HistoryUnavailable)?;
    let range = port.exclusive_range(&execution, source, below, WALKED_COMMITS)?;
    let closure = Closure::of(&range, &execution)?;
    let home = range
        .commits()
        .first()
        .ok_or(Denial::HistoryUnavailable)?
        .event(0)
        .origin_home;
    let provider = application.inner.runtime.primary_provider_ref();
    let graph = provider.graph_ref();
    let portable = Portable {
        layout: &graph.layout_ref(),
        elevation: &ElevationKinds::installed(application),
        imported,
    };
    graph.with_runtime(&execution, |runtime| {
        let frontier = |observed: &ProductBranchObservation| {
            Ok::<_, Denial>(WorthQueryReviewArchiveFrontier {
                ordinal: observed.selected_commit().ordinal(),
                fingerprint: retained_fingerprint(runtime, &execution, observed)?,
            })
        };
        let mut frontiers =
            ExecutionRequestArrayBuilder::allocate(execution, closure.outside.len())
                .map_err(array_denial)?;
        for parent in closure.outside.keys() {
            let observed = port.observe_ancestor(&execution, target, parent)?;
            frontiers.push(frontier(&observed)?).map_err(array_denial)?;
        }
        let (commits, content) = portable.capture(runtime, &execution, &closure)?;
        Ok(WorthQueryReviewArchiveSource {
            epoch,
            home,
            target: frontier(target)?,
            frontiers: frontiers.seal().map_err(array_denial)?,
            commits,
            content: content.frames,
        })
    })
}

/// The source's own commits, parents before children, and its external parents.
struct Closure<'range> {
    commits: Vec<(
        usize,
        &'range CompositeRuntimeWorldCommit,
        &'range CompositeRuntimeWorldCommit,
    )>,
    outside: ExecutionOrderedMap<CompositeCommitIdentity, ()>,
    _memory: Option<ExecutionMemoryReservation>,
}

impl<'range> Closure<'range> {
    fn of(
        range: &'range RetainedCommitRange,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, Denial> {
        let mut commits = Vec::new();
        let count = range.commits().len();
        let memory = reserve_vec(execution, &mut commits, count)?;
        let mut depths = ExecutionOrderedMap::<CompositeCommitIdentity, usize>::default();
        let mut outside = ExecutionOrderedMap::default();
        for entry in range.commits().iter().rev() {
            let commit = entry.commit();
            let mainline = entry.mainline();
            let mut depth = 0;
            for parent in [Some(mainline.identity()), commit.parent().merged_source()]
                .into_iter()
                .flatten()
            {
                match depths.get(parent) {
                    Some(prior) => depth = depth.max(*prior),
                    None if !outside.contains_key(parent) => outside
                        .insert_cloned_native_for_request(parent, &(), *execution)
                        .map_err(map_denial)?,
                    None => {}
                }
            }
            let depth = depth.checked_add(1).ok_or(Denial::HistoryUnavailable)?;
            depths
                .insert_cloned_native_for_request(commit.identity(), &depth, *execution)
                .map_err(map_denial)?;
            commits.push((depth, commit, mainline));
        }
        commits.sort_unstable_by_key(|(depth, commit, _)| (*depth, commit.identity().ordinal()));
        Ok(Self {
            commits,
            outside,
            _memory: memory,
        })
    }
}

/// What judges that another Home can author a commit again.
struct Portable<'a> {
    layout: &'a WorthQueryPrimaryGraphLayout,
    elevation: &'a ElevationKinds,
    imported: &'a ExecutionOrderedMap<u64, ()>,
}

impl Portable<'_> {
    fn capture(
        &self,
        runtime: &RelationalRuntime,
        execution: &ExecutionRequest<'_, '_>,
        closure: &Closure<'_>,
    ) -> Result<
        (
            ExecutionArray<WorthQueryReviewArchiveCommit>,
            ArchiveContent,
        ),
        Denial,
    > {
        let mut commits = ExecutionRequestArrayBuilder::allocate(*execution, closure.commits.len())
            .map_err(array_denial)?;
        let mut content = ArchiveContent::default();
        let mut authored_bytes = 0_u64;
        for (_, commit, mainline) in &closure.commits {
            let artifacts = self.span(
                runtime,
                execution,
                (commit, mainline),
                &mut content,
                &mut authored_bytes,
            )?;
            commits
                .push(WorthQueryReviewArchiveCommit {
                    ordinal: commit.identity().ordinal(),
                    mainline: mainline.identity().ordinal(),
                    merged_source: commit
                        .parent()
                        .merged_source()
                        .map(CompositeCommitIdentity::ordinal),
                    artifacts,
                })
                .map_err(array_denial)?;
        }
        Ok((commits.seal().map_err(array_denial)?, content))
    }

    /// Recover the complete native span even when World has spliced an ordinary
    /// commit out. Branch creation alone has an empty native span. A World
    /// patch travels as the Native change it actually published. The importer
    /// reauthors that change and the review packet seals the resulting delta.
    fn span(
        &self,
        runtime: &RelationalRuntime,
        execution: &ExecutionRequest<'_, '_>,
        (commit, mainline): (&CompositeRuntimeWorldCommit, &CompositeRuntimeWorldCommit),
        content: &mut ArchiveContent,
        authored_bytes: &mut u64,
    ) -> Result<ExecutionArray<RelationalCanonicalCommitArtifact>, Denial> {
        if commit.relational_publication_identity().is_none()
            && commit.relational_fork_target_identity().is_none()
        {
            return Err(Denial::HistoryUnavailable);
        }
        let basis = commit.basis().relational_basis();
        let after = mainline
            .basis()
            .relational_basis()
            .observation()
            .commit_id();
        let through = basis.observation().commit_id();
        let (Some(after), Some(through)) = (after, through) else {
            return Err(Denial::HistoryUnavailable);
        };
        let feed = runtime.publication().commit_touches();
        let route = feed
            .first_parent_commits(execution, after, through)?
            .ok_or(Denial::HistoryUnavailable)?;
        let mut artifacts =
            ExecutionRequestArrayBuilder::allocate(*execution, route.as_ref().len())
                .map_err(array_denial)?;
        for &id in route.as_ref() {
            let artifact = self.checked_body(runtime, execution, id)?;
            *authored_bytes = authored_bytes
                .checked_add(artifact.as_bytes().len() as u64)
                .filter(|&bytes| bytes <= WORTH_QUERY_PORTABLE_PACKAGE_MAX_LOGICAL_EXPORT_BYTES)
                .ok_or(Denial::Read(RelationalExecutionDenialCause::WorkExhausted))?;
            let frames = runtime
                .durability()
                .canonical_commit_content(execution, id, basis)
                .map_err(Denial::Content)?;
            content.add(execution, frames)?;
            artifacts.push(artifact).map_err(array_denial)?;
        }
        artifacts.seal().map_err(array_denial)
    }

    fn checked_body(
        &self,
        runtime: &RelationalRuntime,
        execution: &ExecutionRequest<'_, '_>,
        id: CommitId,
    ) -> Result<RelationalCanonicalCommitArtifact, Denial> {
        if self.imported.contains_key(&id.0) {
            return Err(unportable(Unportable::Imported));
        }
        let artifact = runtime
            .durability()
            .canonical_commit_artifact_of(execution, id)
            .ok_or(Denial::HistoryUnavailable)?
            .map_err(|cause| match cause {
                RelationalCanonicalCommitArtifactEncodeDenial::Request(cause) => {
                    Denial::Read(cause)
                }
                RelationalCanonicalCommitArtifactEncodeDenial::Allocation(cause) => {
                    allocation_denial(cause)
                }
                _ => Denial::HistoryUnavailable,
            })?;
        let readmitted = artifact
            .readmit_framed(execution)
            .map_err(|cause| match cause {
                RelationalCanonicalCommitArtifactRefusal::Request(cause) => Denial::Read(cause),
                RelationalCanonicalCommitArtifactRefusal::Content(cause) => Denial::Content(cause),
                _ => Denial::HistoryUnavailable,
            })?;
        portable_change(runtime, execution, self.layout, self.elevation, &readmitted)?;
        Ok(artifact)
    }
}

#[derive(Default)]
struct ArchiveContent {
    frames: ExecutionOrderedMap<ContentRefId, RelationalContentFrame>,
    bytes: usize,
}

impl ArchiveContent {
    fn add(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        frames: ExecutionArray<RelationalContentFrame>,
    ) -> Result<(), Denial> {
        for frame in frames {
            let id = frame.identity();
            if let Some(prior) = self.frames.get(&id) {
                if !prior
                    .same_content(execution, &frame)
                    .map_err(Denial::Content)?
                {
                    return Err(Denial::Content(RelationalContentDenial::IntegrityMismatch));
                }
                continue;
            }
            let bytes = self
                .bytes
                .checked_add(frame.bytes().len())
                .ok_or(Denial::Read(RelationalExecutionDenialCause::MemoryOverflow))?;
            if bytes > MAXIMUM_STAGED_CONTENT_BYTES {
                return Err(Denial::Content(RelationalContentDenial::SizeLimit {
                    observed: bytes,
                    maximum: MAXIMUM_STAGED_CONTENT_BYTES,
                }));
            }
            self.frames
                .insert_cloned_native_for_request(&id, &frame, *execution)
                .map_err(map_denial)?;
            self.bytes = bytes;
        }
        Ok(())
    }
}

fn reserve_vec<T>(
    execution: &ExecutionRequest<'_, '_>,
    rows: &mut Vec<T>,
    count: usize,
) -> Result<Option<ExecutionMemoryReservation>, Denial> {
    let bytes = count
        .checked_mul(size_of::<T>())
        .ok_or(Denial::Read(RelationalExecutionDenialCause::MemoryOverflow))?;
    let memory = execution
        .reserve_retained_memory(bytes as u64)
        .map_err(|cause| Denial::Read(cause.into()))?;
    rows.try_reserve_exact(count)
        .map_err(|_| Denial::Read(RelationalExecutionDenialCause::AllocationFailed))?;
    Ok(memory)
}

pub(super) fn array_denial(cause: ExecutionRequestArrayDenial) -> Denial {
    match cause {
        ExecutionRequestArrayDenial::Request(cause) => Denial::Read(cause.into()),
        ExecutionRequestArrayDenial::Allocation(cause) => allocation_denial(cause),
    }
}

pub(super) fn map_denial(cause: ExecutionOrderedMapDenial) -> Denial {
    match cause {
        ExecutionOrderedMapDenial::Request(cause) => Denial::Read(cause.into()),
        ExecutionOrderedMapDenial::Allocation(cause) => allocation_denial(cause),
        ExecutionOrderedMapDenial::CapacityOverflow => {
            Denial::Read(RelationalExecutionDenialCause::MemoryOverflow)
        }
    }
}

fn allocation_denial(cause: worth_execution::ExecutionAllocationDenial) -> Denial {
    match cause.classify() {
        ExecutionAllocationDenialClass::Request(cause) => Denial::Read(cause.into()),
        _ => Denial::Read(RelationalExecutionDenialCause::AllocationFailed),
    }
}
