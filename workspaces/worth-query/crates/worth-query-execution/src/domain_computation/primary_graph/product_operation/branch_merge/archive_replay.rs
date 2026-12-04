//! Cert-only reconstruction of Native images from portable review sections.

use worth_execution::ExecutionRequest;
use worth_foundational::facade::ContentRefId;
use worth_query_installation::facade::WORTH_QUERY_PORTABLE_PACKAGE_MAX_RECORDS;
use worth_relational::facade::content::{RelationalContentDenial, RelationalContentRecord};
use worth_relational::facade::durability::{
    admit_canonical_commit_content, ReadmittedCanonicalCommit, RelationalCanonicalCommitArtifact,
    RelationalCanonicalCommitArtifactRefusal,
};

#[derive(Debug)]
pub enum ReviewArchiveReplayDenial {
    ArchiveRecordBudget,
    Native(RelationalCanonicalCommitArtifactRefusal),
    Content(RelationalContentDenial),
}

/// Reconstructed Native commit images. An empty body represents a World-only
/// branch creation and has no Native image at that position.
pub struct ReplayedReviewArchive {
    pub native: Vec<Option<ReadmittedCanonicalCommit>>,
    pub content: worth_execution::ExecutionArray<RelationalContentRecord>,
}

/// Reconstruct the original Native images of verified archive sections. The
/// package archive owner verifies the transport and parent closure before
/// supplying sections here. Reconstructed images carry no serving authority.
pub fn replay_review_archive<'a>(
    execution: &ExecutionRequest<'_, '_>,
    commits: impl ExactSizeIterator<Item = &'a [u8]>,
    frames: impl ExactSizeIterator<Item = (ContentRefId, &'a [u8])>,
) -> Result<ReplayedReviewArchive, ReviewArchiveReplayDenial> {
    use ReviewArchiveReplayDenial as Denial;
    if commits.len().saturating_add(frames.len())
        > WORTH_QUERY_PORTABLE_PACKAGE_MAX_RECORDS as usize
    {
        return Err(Denial::ArchiveRecordBudget);
    }
    let native = commits
        .map(|body| {
            if body.is_empty() {
                return Ok(None);
            }
            RelationalCanonicalCommitArtifact::readmit(body, execution)
                .map(Some)
                .map_err(Denial::Native)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let content = admit_canonical_commit_content(execution, native.iter().flatten(), frames)
        .map_err(Denial::Content)?;
    Ok(ReplayedReviewArchive { native, content })
}
