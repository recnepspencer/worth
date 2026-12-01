//! Exact performed native artifacts for the retained source of a merge review.

use std::collections::BTreeMap;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::{ContentRefId, HomeIncarnationDomain};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_installation::facade::{
    ApplicationSchema, WORTH_QUERY_PORTABLE_PACKAGE_MAX_LOGICAL_EXPORT_BYTES,
};
use worth_relational::facade::content::{
    RelationalContentDenial, RelationalContentFrame, MAXIMUM_STAGED_CONTENT_BYTES,
};
use worth_relational::facade::durability::RelationalCanonicalCommitArtifact;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_runtime_world::facade::{
    CompositeRuntimeWorldCommit, ProductBranchObservation, RetainedCommitRange,
};

use super::{custody, regions::WALKED_COMMITS, Denial, WorthQueryAdmittedDisclosure};
use crate::domain_computation::primary_graph::home_world_management::home_world_ports;
use crate::domain_computation::primary_graph::{
    WorthQueryAdvancementPhase, WorthQueryPrimaryGraphApplicationRuntime,
};

pub struct WorthQueryReviewArchiveSource {
    pub epoch: [u8; 32],
    pub home: HomeIncarnationDomain,
    pub base: u64,
    pub base_artifact: RelationalCanonicalCommitArtifact,
    pub commits: Vec<WorthQueryReviewArchiveCommit>,
    pub content: BTreeMap<ContentRefId, RelationalContentFrame>,
}

pub struct WorthQueryReviewArchiveCommit {
    pub ordinal: u64,
    pub mainline: u64,
    pub merged_source: Option<u64>,
    pub artifact: Option<RelationalCanonicalCommitArtifact>,
}

/// Capture the retained source's exact closure. Callers must first admit full
/// disclosure of both sides and check the packet against its review custody.
pub fn capture_review_archive_source<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    disclosure: &WorthQueryAdmittedDisclosure,
    (target, source): (&ProductBranchObservation, &ProductBranchObservation),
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
    let bases = port.merge_bases(&execution, target, source, WALKED_COMMITS)?;
    let mut bases = bases.commits();
    let base = bases.next().ok_or(Denial::HistoryUnavailable)?;
    if bases.next().is_some() {
        return Err(Denial::HistoryUnavailable);
    }
    let range = port.exclusive_range(&execution, source, base, WALKED_COMMITS)?;
    if range
        .commits()
        .iter()
        .any(|commit| commit.patch().is_some())
    {
        return Err(Denial::HistoryUnavailable);
    }
    let home = range
        .commits()
        .first()
        .ok_or(Denial::HistoryUnavailable)?
        .event(0)
        .origin_home;
    let provider = application.inner.runtime.primary_provider_ref();
    provider.graph_ref().with_runtime(&execution, |runtime| {
        let (base_artifact, commits, content) = capture_native(runtime, &execution, base, &range)?;
        Ok(WorthQueryReviewArchiveSource {
            epoch,
            home,
            base: base.identity().ordinal(),
            base_artifact,
            commits,
            content: content.frames,
        })
    })
}

type Artifacts = (
    RelationalCanonicalCommitArtifact,
    Vec<WorthQueryReviewArchiveCommit>,
    ArchiveContent,
);

fn capture_native(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    base: &CompositeRuntimeWorldCommit,
    range: &RetainedCommitRange,
) -> Result<Artifacts, Denial> {
    let durability = runtime.durability();
    let pull = |identity| {
        durability
            .canonical_commit_artifact(execution, identity)
            .ok_or(Denial::HistoryUnavailable)?
            .map_err(|_| Denial::HistoryUnavailable)
    };
    let base_artifact = pull(
        base.relational_publication_identity()
            .ok_or(Denial::HistoryUnavailable)?,
    )?;
    let mut range = range
        .commits()
        .iter()
        .map(|entry| entry.commit())
        .collect::<Vec<_>>();
    range.sort_unstable_by_key(|commit| commit.generation());
    let mut depths = BTreeMap::from([(base.identity().ordinal(), 0_u32)]);
    let mut commits = Vec::with_capacity(range.len());
    let mut content = ArchiveContent::default();
    let mut authored_bytes = 0_u64;
    for commit in range {
        let ordinal = commit.identity().ordinal();
        let mainline = commit
            .parent()
            .mainline()
            .ok_or(Denial::HistoryUnavailable)?
            .ordinal();
        let merged_source = commit
            .parent()
            .merged_source()
            .map(|parent| parent.ordinal());
        let mut depth = 0;
        for parent in [Some(mainline), merged_source].into_iter().flatten() {
            depth = depth.max(*depths.get(&parent).ok_or(Denial::HistoryUnavailable)? + 1);
        }
        depths.insert(ordinal, depth);
        let artifact = if let Some(identity) = commit.relational_publication_identity() {
            let artifact = pull(identity)?;
            authored_bytes += artifact.as_bytes().len() as u64;
            if authored_bytes > WORTH_QUERY_PORTABLE_PACKAGE_MAX_LOGICAL_EXPORT_BYTES {
                return Err(Denial::Read(worth_relational::facade::transactions::RelationalExecutionDenialCause::WorkExhausted));
            }
            let frames = durability
                .canonical_commit_content(execution, identity, commit.basis().relational_basis())
                .map_err(Denial::Content)?;
            content.add(execution, frames).map_err(Denial::Content)?;
            Some(artifact)
        } else if commit.relational_fork_target_identity().is_some() {
            None
        } else {
            return Err(Denial::HistoryUnavailable);
        };
        commits.push((
            depth,
            WorthQueryReviewArchiveCommit {
                ordinal,
                mainline,
                merged_source,
                artifact,
            },
        ));
    }
    commits.sort_unstable_by_key(|(depth, commit)| (*depth, commit.ordinal));
    Ok((
        base_artifact,
        commits.into_iter().map(|(_, commit)| commit).collect(),
        content,
    ))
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
