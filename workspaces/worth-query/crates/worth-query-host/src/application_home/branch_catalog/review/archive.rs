//! Portable export of sealed reviews from the Home that holds their history.

use std::sync::Arc;

use crate::application_home::{HomeBranchAudit, HomeReviewPhase};
use worth_execution::{ExecutionMemoryReservation, ExecutionOrderedMap, ExecutionOrderedMapDenial};
use worth_query_execution::facade::application_home_integration::{
    capture_review_archive_source, WorthQueryReviewArchiveFrontier, WorthQueryReviewArchiveSource,
};
use worth_query_package_archive::facade::{
    encode_review_archive, encode_review_branch_delta, review_archive_address,
    review_archive_encoded_len, review_branch_delta_encoded_len, WorthQueryArchiveBranchDelta,
    WorthQueryArchiveCommit, WorthQueryArchiveCommitOrigin, WorthQueryArchiveContent,
    WorthQueryArchiveFrontier, WorthQueryPackageArchiveLimits, WorthQueryReviewArchiveSections,
};

use super::super::audit_trail::{BranchAuditOperation, BranchLabel};
use super::super::decision::{operate, BranchOperation};
use super::super::BranchDenial;
use super::MergeReviewId;
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;

/// The digest an archive is authenticated by. The importer learns it from a
/// source it trusts, never from the bundle.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ReviewArchiveDigest([u8; 32]);

impl ReviewArchiveDigest {
    pub const fn bytes(&self) -> [u8; 32] {
        self.0
    }

    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

/// A portable review: the bytes to carry, and the digest to send by a path the
/// importer trusts.
#[derive(Clone, Debug)]
pub struct ReviewArchive {
    backing: Arc<ReviewArchiveBacking>,
    digest: ReviewArchiveDigest,
}

#[derive(Debug)]
struct ReviewArchiveBacking {
    bytes: Vec<u8>,
    _memory: Option<ExecutionMemoryReservation>,
}

impl PartialEq for ReviewArchive {
    fn eq(&self, other: &Self) -> bool {
        self.digest == other.digest && self.bytes() == other.bytes()
    }
}

impl Eq for ReviewArchive {}

impl ReviewArchive {
    pub fn bytes(&self) -> &[u8] {
        &self.backing.bytes
    }

    pub const fn digest(&self) -> ReviewArchiveDigest {
        self.digest
    }
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Export the canonical packet and retained source closure for a proposed
    /// merge. The export is governed by whole-product disclosure.
    pub fn export_review_archive(&self, id: MergeReviewId) -> Result<ReviewArchive, BranchDenial> {
        operate(self.session, |operation| {
            let label = BranchLabel::Reviewed(id.0);
            let kind = BranchAuditOperation::ExportReviewArchive;
            let archive = operation.audit_refusal(kind, label, operation.export_archive(id))?;
            let audit = HomeBranchAudit {
                principal: operation.custody_principal(),
                operation: kind.code().to_owned(),
                branch: operation.label(label),
                revision: None,
                refusal: None,
            };
            (operation.custody()).record_audit(operation.execution, audit.clone())?;
            Ok(archive)
        })
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    fn export_archive(&self, id: MergeReviewId) -> Result<ReviewArchive, BranchDenial> {
        let disclosure = self.admit_whole()?;
        let entry = self.custody().review(id.0)?;
        if entry.phase != HomeReviewPhase::Proposed {
            return Err(BranchDenial::from_review_phase(entry.phase));
        }
        let heads = self.pinned_heads(&entry)?;
        self.merge_authority(&heads.target, &heads.source)?;
        let draft = self.review_draft(&entry, &heads)?;
        let candidate = self.review_candidate(&entry)?;
        let verified = draft
            .packet(
                &entry,
                &heads,
                candidate.as_ref().map(|head| *head.selected_commit()),
            )
            .ok_or(BranchDenial::StaleReview)?;
        if entry.digest != Some(verified.digest().bytes()) {
            return Err(BranchDenial::StaleReview);
        }
        let packet = match candidate {
            None => verified,
            Some(_) => draft
                .packet(&entry, &heads, None)
                .ok_or(BranchDenial::StaleReview)?,
        };
        let imported = self
            .custody()
            .with_imported_reviews(self.execution, |imports| {
                let mut imported = ExecutionOrderedMap::default();
                for prior in imports {
                    for ordinal in &prior.import.commits {
                        if !imported.contains_key(ordinal) {
                            imported.insert_cloned_native_for_request(
                                ordinal,
                                &(),
                                *self.execution,
                            )?;
                        }
                    }
                }
                Ok(imported)
            })?;
        let imported = imported.map_err(archive_map_denial)?;
        let source = capture_review_archive_source(
            self.graph,
            self.phase,
            &disclosure,
            (&heads.target, &heads.source),
            &imported,
        )
        .map_err(BranchDenial::Merge)?;
        let _transport_memory = self
            .execution
            .reserve_retained_memory(transport_backing(&source)?)
            .map_err(archive_memory_denial)?;
        let delta = transport_delta(&source);
        let limits = WorthQueryPackageArchiveLimits::DEFAULT;
        let delta_bytes =
            review_branch_delta_encoded_len(&delta, limits).map_err(BranchDenial::ReviewArchive)?;
        let packet_bytes = packet.canonical_len();
        let archive_bytes = review_archive_encoded_len(packet_bytes, delta_bytes, limits)
            .map_err(BranchDenial::ReviewArchive)?;
        let _sections = self
            .execution
            .reserve_retained_memory(delta_bytes as u64 + 2 * packet_bytes as u64)
            .map_err(archive_memory_denial)?;
        let memory = self
            .execution
            .reserve_retained_memory(archive_bytes as u64)
            .map_err(archive_memory_denial)?;
        let branch_delta =
            encode_review_branch_delta(&delta, limits).map_err(BranchDenial::ReviewArchive)?;
        let bytes = encode_review_archive(
            WorthQueryReviewArchiveSections {
                program_epoch: source.epoch,
                review_packet: &packet.canonical_bytes(),
                branch_delta: &branch_delta,
            },
            limits,
        )
        .map_err(BranchDenial::ReviewArchive)?;
        let digest = review_archive_address(&bytes).ok_or(BranchDenial::ReviewUnreadable)?;
        Ok(ReviewArchive {
            backing: Arc::new(ReviewArchiveBacking {
                bytes,
                _memory: memory,
            }),
            digest: ReviewArchiveDigest(digest),
        })
    }
}

fn transport_backing(source: &WorthQueryReviewArchiveSource) -> Result<u64, BranchDenial> {
    use std::mem::size_of;
    use worth_query_execution::facade::branch_merge::WorthQueryBranchMergeDenial as MergeDenial;
    use worth_relational::facade::transactions::RelationalExecutionDenialCause;
    let rows = source.commits.len() * size_of::<WorthQueryArchiveCommit<'_>>()
        + source.frontiers.len() * size_of::<WorthQueryArchiveFrontier>()
        + source.content.len() * size_of::<WorthQueryArchiveContent<'_>>();
    // Encoding verifies parent closure with a temporary B-tree. The quote
    // includes node links and unused slots on sparsely occupied nodes.
    let closure = (source.commits.len() + source.frontiers.len())
        .checked_mul(16 * size_of::<(WorthQueryArchiveCommitOrigin, (bool, u32))>());
    let rows = closure.and_then(|closure| rows.checked_add(closure));
    let bytes = rows.and_then(|rows| {
        source.commits.iter().try_fold(rows, |bytes, commit| {
            bytes.checked_add(commit.artifacts.len().checked_mul(size_of::<&[u8]>())?)
        })
    });
    bytes
        .map(|bytes| bytes as u64)
        .ok_or(BranchDenial::Merge(MergeDenial::Read(
            RelationalExecutionDenialCause::MemoryOverflow,
        )))
}

fn transport_delta(source: &WorthQueryReviewArchiveSource) -> WorthQueryArchiveBranchDelta<'_> {
    let origin = |commit| WorthQueryArchiveCommitOrigin {
        home_domain: source.home.bytes(),
        commit,
    };
    let frontier = |held: &WorthQueryReviewArchiveFrontier| WorthQueryArchiveFrontier {
        origin: origin(held.ordinal),
        fingerprint: held.fingerprint,
    };
    WorthQueryArchiveBranchDelta {
        target: frontier(&source.target),
        frontiers: source.frontiers.iter().map(frontier).collect(),
        commits: source
            .commits
            .iter()
            .map(|commit| WorthQueryArchiveCommit {
                origin: origin(commit.ordinal),
                mainline: origin(commit.mainline),
                merged_source: commit.merged_source.map(origin),
                authored_bodies: (commit.artifacts.iter())
                    .map(|artifact| artifact.as_bytes())
                    .collect(),
            })
            .collect(),
        content: source
            .content
            .values()
            .map(|frame| WorthQueryArchiveContent {
                identity: frame.identity(),
                frame: frame.bytes(),
            })
            .collect(),
    }
}

pub(super) fn archive_memory_denial(cause: worth_execution::WorkCeilingDenial) -> BranchDenial {
    use worth_query_execution::facade::branch_merge::WorthQueryBranchMergeDenial;
    BranchDenial::Merge(WorthQueryBranchMergeDenial::Read(cause.into()))
}

pub(super) fn archive_array_denial(
    cause: worth_execution::ExecutionRequestArrayDenial,
) -> BranchDenial {
    use worth_execution::{
        ExecutionAllocationDenialClass as Class, ExecutionRequestArrayDenial as Array,
    };
    use worth_query_execution::facade::branch_merge::WorthQueryBranchMergeDenial as Denial;
    use worth_relational::facade::transactions::RelationalExecutionDenialCause;
    match cause {
        Array::Request(cause) => archive_memory_denial(cause),
        Array::Allocation(cause) => match cause.classify() {
            Class::Request(cause) => archive_memory_denial(cause),
            _ => BranchDenial::Merge(Denial::Read(
                RelationalExecutionDenialCause::AllocationFailed,
            )),
        },
    }
}

fn archive_map_denial(cause: ExecutionOrderedMapDenial) -> BranchDenial {
    use worth_query_execution::facade::branch_merge::WorthQueryBranchMergeDenial as Merge;
    use worth_relational::facade::transactions::RelationalExecutionDenialCause as Read;
    match cause {
        ExecutionOrderedMapDenial::Request(cause) => archive_memory_denial(cause),
        ExecutionOrderedMapDenial::CapacityOverflow => {
            BranchDenial::Merge(Merge::Read(Read::MemoryOverflow))
        }
        ExecutionOrderedMapDenial::Allocation(cause) => archive_array_denial(
            worth_execution::ExecutionRequestArrayDenial::Allocation(cause),
        ),
    }
}
