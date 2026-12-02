//! Exact performed native artifacts for the retained source of a merge review.

use std::collections::{BTreeMap, BTreeSet};

use worth_execution::ExecutionRequest;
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
use worth_relational::facade::durability::RelationalCanonicalCommitArtifact;
use worth_relational::facade::history::CommitId;
use worth_relational::facade::publication::{CommitTouchRange, CommitTouchRangeOutcome};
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
use crate::domain_computation::primary_graph::{
    WorthQueryAdvancementPhase, WorthQueryPrimaryGraphApplicationRuntime,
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
    pub frontiers: Vec<WorthQueryReviewArchiveFrontier>,
    pub commits: Vec<WorthQueryReviewArchiveCommit>,
    pub content: BTreeMap<ContentRefId, RelationalContentFrame>,
}

pub struct WorthQueryReviewArchiveCommit {
    pub ordinal: u64,
    pub mainline: u64,
    pub merged_source: Option<u64>,
    /// The sealed bodies it authored, oldest first. A branch's creation has none.
    pub artifacts: Vec<RelationalCanonicalCommitArtifact>,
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
    imported: &BTreeSet<u64>,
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
    let itself = port.merge_bases(&execution, target, target, WALKED_COMMITS)?;
    let below = itself.commits().next().ok_or(Denial::HistoryUnavailable)?;
    let range = port.exclusive_range(&execution, source, below, WALKED_COMMITS)?;
    let closure = Closure::of(&range)?;
    let home = range
        .commits()
        .first()
        .ok_or(Denial::HistoryUnavailable)?
        .event(0)
        .origin_home;
    let outside = closure
        .outside
        .iter()
        .map(|parent| port.observe_ancestor(&execution, target, parent, WALKED_COMMITS))
        .collect::<Result<Vec<_>, _>>()?;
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
        let (commits, content) = portable.capture(runtime, &execution, &closure)?;
        Ok(WorthQueryReviewArchiveSource {
            epoch,
            home,
            target: frontier(target)?,
            frontiers: outside.iter().map(frontier).collect::<Result<_, _>>()?,
            commits,
            content: content.frames,
        })
    })
}

/// The source's own commits, parents before children, and the parents they name
/// outside themselves, ascending.
struct Closure<'range> {
    /// Each commit and the retained commit its mainline continues.
    commits: Vec<(
        &'range CompositeRuntimeWorldCommit,
        &'range CompositeRuntimeWorldCommit,
    )>,
    outside: BTreeSet<CompositeCommitIdentity>,
}

impl<'range> Closure<'range> {
    fn of(range: &'range RetainedCommitRange) -> Result<Self, Denial> {
        let mut entries = range.commits().iter().collect::<Vec<_>>();
        entries.sort_unstable_by_key(|entry| entry.commit().generation());
        let mut depths = BTreeMap::<CompositeCommitIdentity, u32>::new();
        let mut outside = BTreeSet::new();
        let mut commits = Vec::with_capacity(entries.len());
        let within = entries
            .iter()
            .map(|entry| *entry.commit().identity())
            .collect::<BTreeSet<_>>();
        for entry in entries {
            let commit = entry.commit();
            if entry.patch().is_some() {
                return Err(unportable(Unportable::Patch));
            }
            let mainline = Some(entry.mainline().identity());
            let mut depth = 0;
            for parent in [mainline, commit.parent().merged_source()]
                .into_iter()
                .flatten()
            {
                if !within.contains(parent) {
                    outside.insert(*parent);
                }
                depth = depth.max(depths.get(parent).copied().unwrap_or(0) + 1);
            }
            depths.insert(*commit.identity(), depth);
            commits.push((depth, (commit, entry.mainline())));
        }
        commits.sort_unstable_by_key(|(depth, (commit, _))| (*depth, commit.identity().ordinal()));
        Ok(Self {
            commits: commits.into_iter().map(|(_, commit)| commit).collect(),
            outside,
        })
    }
}

/// What judges that another Home can author a commit again.
struct Portable<'a> {
    layout: &'a WorthQueryPrimaryGraphLayout,
    elevation: &'a ElevationKinds,
    imported: &'a BTreeSet<u64>,
}

impl Portable<'_> {
    fn capture(
        &self,
        runtime: &RelationalRuntime,
        execution: &ExecutionRequest<'_, '_>,
        closure: &Closure<'_>,
    ) -> Result<(Vec<WorthQueryReviewArchiveCommit>, ArchiveContent), Denial> {
        let mut commits = Vec::with_capacity(closure.commits.len());
        let mut content = ArchiveContent::default();
        let mut authored_bytes = 0_u64;
        for (commit, mainline) in &closure.commits {
            let artifacts = self.span(runtime, execution, (commit, mainline))?;
            for (id, artifact) in &artifacts {
                authored_bytes += artifact.as_bytes().len() as u64;
                if authored_bytes > WORTH_QUERY_PORTABLE_PACKAGE_MAX_LOGICAL_EXPORT_BYTES {
                    return Err(Denial::Read(RelationalExecutionDenialCause::WorkExhausted));
                }
                let basis = commit.basis().relational_basis();
                let frames = runtime
                    .durability()
                    .canonical_commit_content(execution, *id, basis)
                    .map_err(Denial::Content)?;
                content.add(execution, frames).map_err(Denial::Content)?;
            }
            commits.push(WorthQueryReviewArchiveCommit {
                ordinal: commit.identity().ordinal(),
                mainline: mainline.identity().ordinal(),
                merged_source: commit
                    .parent()
                    .merged_source()
                    .map(CompositeCommitIdentity::ordinal),
                artifacts: artifacts
                    .into_iter()
                    .map(|(_, artifact)| artifact)
                    .collect(),
            });
        }
        Ok((commits, content))
    }

    /// The sealed bodies `commit` spans since `mainline`, oldest first, once
    /// another Home can author each again. Retirement may have spliced out the
    /// commits between them, behind an authored commit or a branch's creation;
    /// their bodies are the commit's change too.
    fn span(
        &self,
        runtime: &RelationalRuntime,
        execution: &ExecutionRequest<'_, '_>,
        (commit, mainline): (&CompositeRuntimeWorldCommit, &CompositeRuntimeWorldCommit),
    ) -> Result<Vec<(CommitId, RelationalCanonicalCommitArtifact)>, Denial> {
        let authored = commit.relational_publication_identity().is_some();
        if !authored && commit.relational_fork_target_identity().is_none() {
            return Err(Denial::HistoryUnavailable);
        }
        let native = |held: &CompositeRuntimeWorldCommit| {
            held.basis().relational_basis().observation().commit_id()
        };
        let (Some(after), Some(through)) = (native(mainline), native(commit)) else {
            return Err(Denial::HistoryUnavailable);
        };
        // A branch's creation authors nothing, but retirement may have spliced
        // its parent's commits in behind it: those it spans all the same.
        if after == through {
            return Ok(Vec::new());
        }
        let range = CommitTouchRange {
            after,
            through,
            maximum_commits: WALKED_COMMITS.get(),
        };
        let mut spanned = Vec::new();
        let feed = runtime.publication().commit_touches();
        let read = feed.read_span(execution, range, &mut |read| spanned.push(read.commit))?;
        if read != CommitTouchRangeOutcome::Whole {
            return Err(Denial::HistoryUnavailable);
        }
        // Retirement splices out the World commits of a span, never its Native
        // commits: every commit an import authored is read here.
        if spanned.iter().any(|id| self.imported.contains(&id.0)) {
            return Err(unportable(Unportable::Imported));
        }
        spanned.reverse();
        spanned
            .into_iter()
            .map(|id| {
                let artifact = runtime
                    .durability()
                    .canonical_commit_artifact_of(execution, id)
                    .ok_or(Denial::HistoryUnavailable)?
                    .map_err(|_| Denial::HistoryUnavailable)?;
                let readmitted = artifact
                    .readmit_framed(execution)
                    .map_err(|_| Denial::HistoryUnavailable)?;
                portable_change(execution, self.layout, self.elevation, &readmitted)?;
                Ok((id, artifact))
            })
            .collect()
    }
}

#[derive(Default)]
struct ArchiveContent {
    frames: BTreeMap<ContentRefId, RelationalContentFrame>,
    bytes: usize,
}

impl ArchiveContent {
    fn add(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        frames: Vec<RelationalContentFrame>,
    ) -> Result<(), RelationalContentDenial> {
        for frame in frames {
            if let Some(prior) = self.frames.get(&frame.identity()) {
                if !prior.same_content(execution, &frame)? {
                    return Err(RelationalContentDenial::IntegrityMismatch);
                }
                continue;
            }
            self.bytes += frame.bytes().len();
            if self.bytes > MAXIMUM_STAGED_CONTENT_BYTES {
                return Err(RelationalContentDenial::SizeLimit {
                    observed: self.bytes,
                    maximum: MAXIMUM_STAGED_CONTENT_BYTES,
                });
            }
            self.frames.insert(frame.identity(), frame);
        }
        Ok(())
    }
}
