//! Admit the exact set of Native frames named by transported commit bodies.

use worth_execution::{
    ExecutionArray, ExecutionOrderedMap, ExecutionRequest, ExecutionRequestArrayBuilder,
};
use worth_foundational::facade::ContentRefId;

use super::canonical_commit_content_export::{array_denial, extend_content_references, map_denial};
use crate::facade::content::{
    RelationalContentDenial as Denial, RelationalContentRecord, MAXIMUM_STAGED_CONTENT_BYTES,
};
use crate::facade::durability::ReadmittedCanonicalCommit;

/// Verify coverage and the staged byte bound before reading frame contents.
/// The resulting records still need the installed format registry's approval
/// to enter a live transaction.
pub fn admit_canonical_commit_content<'commits, 'frames>(
    execution: &ExecutionRequest<'_, '_>,
    commits: impl IntoIterator<Item = &'commits ReadmittedCanonicalCommit>,
    frames: impl IntoIterator<Item = (ContentRefId, &'frames [u8])>,
) -> Result<ExecutionArray<RelationalContentRecord>, Denial> {
    let mut references = ExecutionOrderedMap::default();
    for commit in commits {
        extend_content_references(execution, commit, &mut references)?;
    }
    let mut content = ExecutionRequestArrayBuilder::allocate(*execution, references.len())
        .map_err(array_denial)?;
    let mut bytes = 0_usize;
    for (identity, frame) in frames {
        if !references
            .remove_for_request(&identity, *execution)
            .map_err(map_denial)?
        {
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
        content
            .push(RelationalContentRecord::readmit_transport(
                execution, identity, frame,
            )?)
            .map_err(array_denial)?;
    }
    if !references.is_empty() {
        return Err(Denial::MissingContent);
    }
    content.seal().map_err(array_denial)
}
