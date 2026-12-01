//! Cert-only reconstruction of Native images from portable review sections.

use std::collections::BTreeSet;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::ContentRefId;
use worth_query_installation::facade::WORTH_QUERY_PORTABLE_PACKAGE_MAX_RECORDS;
use worth_relational::facade::content::{
    RelationalContentDenial, RelationalContentRecord, MAXIMUM_STAGED_CONTENT_BYTES,
};
use worth_relational::facade::durability::{
    canonical_commit_content_references, ReadmittedCanonicalCommit,
    RelationalCanonicalCommitArtifact, RelationalCanonicalCommitArtifactRefusal,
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
    pub content: Vec<RelationalContentRecord>,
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
    let mut references = BTreeSet::new();
    for commit in native.iter().flatten() {
        references.extend(
            canonical_commit_content_references(execution, commit).map_err(Denial::Content)?,
        );
    }
    let content = readmit_content(execution, references, frames).map_err(Denial::Content)?;
    Ok(ReplayedReviewArchive { native, content })
}

fn readmit_content<'a>(
    execution: &ExecutionRequest<'_, '_>,
    mut references: BTreeSet<ContentRefId>,
    frames: impl ExactSizeIterator<Item = (ContentRefId, &'a [u8])>,
) -> Result<Vec<RelationalContentRecord>, RelationalContentDenial> {
    use RelationalContentDenial as Denial;
    let mut content = Vec::with_capacity(frames.len());
    let mut bytes = 0_usize;
    for (identity, frame) in frames {
        if !references.remove(&identity) {
            return Err(Denial::UnreferencedAttachment { identity });
        }
        bytes = bytes
            .checked_add(frame.len())
            .ok_or(Denial::ArithmeticOverflow)?;
        if bytes > MAXIMUM_STAGED_CONTENT_BYTES {
            return Err(Denial::SizeLimit {
                observed: bytes,
                maximum: MAXIMUM_STAGED_CONTENT_BYTES,
            });
        }
        content.push(RelationalContentRecord::readmit_transport(
            execution, identity, frame,
        )?);
    }
    if !references.is_empty() {
        return Err(Denial::MissingContent);
    }
    Ok(content)
}
