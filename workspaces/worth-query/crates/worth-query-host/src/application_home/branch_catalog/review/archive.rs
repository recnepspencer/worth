//! Portable export of sealed reviews from the Home that holds their history.

use worth_query_execution::facade::application_home_integration::capture_review_archive_source;
use worth_query_package_archive::facade::{
    encode_review_archive, encode_review_branch_delta, WorthQueryArchiveBranchDelta,
    WorthQueryArchiveCommit, WorthQueryArchiveCommitOrigin, WorthQueryArchiveContent,
    WorthQueryArchiveFrontier, WorthQueryPackageArchiveLimits, WorthQueryReviewArchiveSections,
};
use worth_store_application::{HomeBranchAudit, HomeReviewPhase};

use super::super::audit_trail::{BranchAuditOperation, BranchLabel};
use super::super::decision::{operate, BranchOperation};
use super::super::BranchDenial;
use super::MergeReviewId;
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Export the canonical packet and retained source closure for a proposed
    /// merge. The export is governed by whole-product disclosure.
    pub fn export_review_archive(&self, id: MergeReviewId) -> Result<Vec<u8>, BranchDenial> {
        operate(self.session, |operation| {
            let label = BranchLabel::Reviewed(id.0);
            let kind = BranchAuditOperation::ExportReviewArchive;
            let bytes = operation.audit_refusal(kind, label, operation.export_archive(id))?;
            operation.custody().record_audit(
                operation.execution,
                HomeBranchAudit {
                    principal: operation.custody_principal(),
                    operation: kind.code().to_owned(),
                    branch: operation.label(label),
                    revision: None,
                    refusal: None,
                },
            )?;
            Ok(bytes)
        })
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    fn export_archive(&self, id: MergeReviewId) -> Result<Vec<u8>, BranchDenial> {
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
        let source = capture_review_archive_source(
            self.graph,
            self.phase,
            &disclosure,
            (&heads.target, &heads.source),
        )
        .map_err(BranchDenial::Merge)?;
        let origin = |commit| WorthQueryArchiveCommitOrigin {
            home_domain: source.home.bytes(),
            commit,
        };
        let delta = WorthQueryArchiveBranchDelta {
            frontiers: vec![WorthQueryArchiveFrontier {
                origin: origin(source.base),
                fingerprint: *source.base_artifact.payload_digest().as_bytes(),
            }],
            commits: source
                .commits
                .iter()
                .map(|commit| WorthQueryArchiveCommit {
                    origin: origin(commit.ordinal),
                    mainline: origin(commit.mainline),
                    merged_source: commit.merged_source.map(origin),
                    authored_body: commit
                        .artifact
                        .as_ref()
                        .map_or(&[], |artifact| artifact.as_bytes()),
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
        encode_review_archive(
            WorthQueryReviewArchiveSections {
                program_epoch: source.epoch,
                review_packet: &packet.canonical_bytes(),
                branch_delta: &branch_delta,
            },
            limits,
        )
        .map_err(BranchDenial::ReviewArchive)
    }
}
