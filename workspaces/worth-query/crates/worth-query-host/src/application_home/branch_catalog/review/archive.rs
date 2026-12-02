//! Portable export of sealed reviews from the Home that holds their history.

use worth_query_execution::facade::application_home_integration::{
    capture_review_archive_source, WorthQueryReviewArchiveFrontier,
};
use worth_query_package_archive::facade::{
    encode_review_archive, encode_review_branch_delta, review_archive_address,
    WorthQueryArchiveBranchDelta, WorthQueryArchiveCommit, WorthQueryArchiveCommitOrigin,
    WorthQueryArchiveContent, WorthQueryArchiveFrontier, WorthQueryPackageArchiveLimits,
    WorthQueryReviewArchiveSections,
};
use worth_store_application::{HomeBranchAudit, HomeReviewPhase};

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
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewArchive {
    bytes: Vec<u8>,
    digest: ReviewArchiveDigest,
}

impl ReviewArchive {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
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
            operation.tap(&audit, None, true);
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
        let packet = draft
            .packet(&entry, &heads)
            .ok_or(BranchDenial::StaleReview)?;
        if entry.digest != Some(packet.digest().bytes()) {
            return Err(BranchDenial::StaleReview);
        }
        let imported = self
            .custody()
            .imported_reviews(self.execution)?
            .into_iter()
            .flat_map(|prior| prior.import.commits)
            .collect();
        let source = capture_review_archive_source(
            self.graph,
            self.phase,
            &disclosure,
            (&heads.target, &heads.source),
            &imported,
        )
        .map_err(BranchDenial::Merge)?;
        let origin = |commit| WorthQueryArchiveCommitOrigin {
            home_domain: source.home.bytes(),
            commit,
        };
        let frontier = |held: &WorthQueryReviewArchiveFrontier| WorthQueryArchiveFrontier {
            origin: origin(held.ordinal),
            fingerprint: held.fingerprint,
        };
        let delta = WorthQueryArchiveBranchDelta {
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
        };
        let limits = WorthQueryPackageArchiveLimits::DEFAULT;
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
            bytes,
            digest: ReviewArchiveDigest(digest),
        })
    }
}
