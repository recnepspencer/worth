//! Importing a review archive: its commits authored again here, its review made
//! again here, and both recorded with the importer's audit in one frame.
//!
//! An archive is a delta over history this Home already retains. Its reviewed
//! target and every parent it names outside itself are authenticated against
//! that history; another Home's history never is. What it carries is then
//! authored by the importing principal under this Home's rules, on a branch of
//! its own, and the review drafted from it must be the one that was sealed.
//! Nothing of an archive that is refused is kept.

use std::collections::BTreeMap;

use crate::application_home::{
    HomeBranchAudit, HomeBranchCustodyDenial, HomeReviewImport, HomeReviewOpening, HomeReviewPhase,
};
use worth_foundational::facade::HomeIncarnationDomain;
use worth_foundational::Sha256Digest;
use worth_query_execution::facade::application_home_integration::{
    admit_review_archive_frontier, admit_review_archive_source, archive_program_epoch,
    home_product_branch, WorthQueryAdmittedArchiveSource, WorthQueryArchivedOrigin,
    WorthQueryTransportedCommit,
};
use worth_query_execution::facade::branch_merge::{
    WorthQueryBranchMergeDenial as MergeDenial, WorthQueryReviewPacket, WorthQueryTransportedReview,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_query_package_archive::facade::{
    admit_review_archive, decode_review_archive, decode_review_branch_delta,
    require_review_archive_address, WorthQueryArchiveBranchDelta, WorthQueryArchiveCommitOrigin,
    WorthQueryPackageArchiveLimits,
};
use worth_runtime_world::facade::ProductBranchObservation;

use super::super::audit_trail::{BranchAuditOperation, BranchLabel};
use super::super::decision::{operate, BranchOperation};
use super::super::{BranchAbility, BranchDenial, ProductRevision};
use super::archive::{archive_memory_denial, ReviewArchiveDigest};
use super::import_authoring::{ImportedCommit, ImportedHistory};
use super::pinned::{review_heads, PinnedHeads};
use super::proposal::MergeProposal;
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Import the review archive `bundle`, whose digest the caller learned from a
    /// source it trusts, outside the bundle. This Home must retain the exact
    /// history the archive stands on, at the target head that was reviewed.
    ///
    /// The import needs the abilities to read, create and merge branches. It
    /// answers a proposal to approve here, as any other: approval is admitted
    /// again under its own principal. Importing again under the same digest
    /// answers the same review.
    ///
    /// The source's commits stay on the branch `import-<digest>`. An import its
    /// process did not survive leaves that branch with no review; delete it and
    /// import again.
    pub fn import_review_archive(
        &self,
        bundle: &[u8],
        authenticated: ReviewArchiveDigest,
    ) -> Result<MergeProposal<P::Schema>, BranchDenial> {
        operate(self.session, |operation| {
            let name = import_name(&authenticated);
            let outcome = operation.import_archive(bundle, authenticated, &name);
            let kind = BranchAuditOperation::ImportReviewArchive;
            operation.audit_refusal(kind, BranchLabel::Named(&name), outcome)
        })
    }
}

fn import_name(digest: &ReviewArchiveDigest) -> String {
    use std::fmt::Write as _;
    let mut name = "import-".to_owned();
    for byte in digest.bytes() {
        let _ = write!(name, "{byte:02x}");
    }
    name
}

fn import_key(digest: &ReviewArchiveDigest) -> [u8; 32] {
    let mut key = Sha256Digest::default();
    key.update(b"worth.review-import.v1\0");
    key.update(&digest.bytes());
    key.finish()
}

fn merge(cause: MergeDenial) -> BranchDenial {
    BranchDenial::Merge(cause)
}

fn archived(
    origin: WorthQueryArchiveCommitOrigin,
) -> Result<WorthQueryArchivedOrigin, BranchDenial> {
    Ok(WorthQueryArchivedOrigin {
        home: HomeIncarnationDomain::from_entropy(origin.home_domain)
            .ok_or(merge(MergeDenial::ReviewArchiveForged))?,
        commit: origin.commit,
    })
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    fn import_archive(
        &self,
        bundle: &[u8],
        authenticated: ReviewArchiveDigest,
        name: &str,
    ) -> Result<MergeProposal<P::Schema>, BranchDenial> {
        self.admit_whole()?;
        self.require(BranchAbility::CreateBranch)?;
        let _turn = self.session.home.environments().lifecycle();
        let limits = WorthQueryPackageArchiveLimits::DEFAULT;
        let archive = decode_review_archive(bundle, limits).map_err(BranchDenial::ReviewArchive)?;
        // Nothing an archive says is read, and no earlier import of its digest
        // answers it, until its bytes are the ones the caller trusts.
        require_review_archive_address(&archive, authenticated.bytes())
            .map_err(BranchDenial::ReviewArchive)?;
        self.custody()
            .with_imported_reviews(self.execution, |_| ())?;
        let key = import_key(&authenticated);
        if let Some(entry) = self.custody().requested_review(&key)? {
            return match entry.phase {
                HomeReviewPhase::Cancelled => Err(BranchDenial::ReviewCancelled),
                _ => Ok(MergeProposal::at_revision(entry.id, entry.revision)),
            };
        }
        let forged = || merge(MergeDenial::ReviewArchiveForged);
        let sections = archive.sections();
        // The wire sections are borrowed. Reserve the expanded packet and
        // delta tables before reading either one into owned records.
        let backing =
            worth_query_package_archive::facade::review_archive_decode_backing(sections, limits)
                .map_err(BranchDenial::ReviewArchive)?;
        let _archive_memory = self
            .execution
            .reserve_retained_memory(backing)
            .map_err(archive_memory_denial)?;
        let packet =
            WorthQueryTransportedReview::decode(sections.review_packet).ok_or_else(forged)?;
        let into = home_product_branch(self.occurrence_of(packet.target_branch())?);
        self.refuse_fork_branch(into)?;
        let target = self.observe(into)?;
        let epoch = archive_program_epoch(self.graph, self.phase, &target).map_err(merge)?;
        let archive = admit_review_archive(archive, authenticated.bytes(), epoch)
            .map_err(BranchDenial::ReviewArchive)?;
        let delta = decode_review_branch_delta(archive.sections().branch_delta, limits)
            .map_err(BranchDenial::ReviewArchive)?;
        let topology = super::import_authoring::reserve_topology(
            self.execution,
            delta.frontiers.len(),
            delta.commits.len(),
            delta
                .commits
                .iter()
                .map(|commit| commit.authored_bodies.len())
                .sum(),
        )?;
        let frontiers = self.admit_frontiers(&target, &packet, &delta)?;
        let source = self.admit_source(&delta)?;
        if self.installed(name)?.is_some() {
            return Err(BranchDenial::BranchAlreadyExists);
        }
        drop(target);
        let mut opened = Vec::with_capacity(delta.commits.len());
        let imported = self
            .author_archive(&delta, &source, (frontiers, topology), (name, &mut opened))
            .and_then(|(history, from)| {
                let import = (authenticated, key, *source.root());
                self.record_import(&packet, (into, from), &history, import)
            });
        if let Err(denial) = &imported {
            let unlearned = matches!(
                denial,
                BranchDenial::Custody(
                    HomeBranchCustodyDenial::Execution(_)
                        | HomeBranchCustodyDenial::PublicationUnresolved
                )
            );
            // A record of unknown fate may yet name the branches. They stay, and
            // the next import learns it.
            if !unlearned {
                for branch in opened.into_iter().rev() {
                    self.close_unwanted(branch)?;
                }
            }
        }
        imported
    }

    /// The history the archive stands on, each commit the exact one this Home
    /// retains, while its reviewed target is still this target's head.
    fn admit_frontiers(
        &self,
        target: &ProductBranchObservation,
        packet: &WorthQueryTransportedReview<'_>,
        delta: &WorthQueryArchiveBranchDelta<'_>,
    ) -> Result<BTreeMap<WorthQueryArchiveCommitOrigin, ImportedCommit>, BranchDenial> {
        let admit = |frontier: &worth_query_package_archive::facade::WorthQueryArchiveFrontier| {
            let origin = archived(frontier.origin)?;
            admit_review_archive_frontier(
                self.graph,
                self.phase,
                target,
                origin,
                &frontier.fingerprint,
            )
            .map_err(merge)
        };
        let reviewed = admit(&delta.target)?;
        let current = ProductRevision(target.reference_generation().get());
        if reviewed.selected_commit() != target.selected_commit() {
            return Err(BranchDenial::ReviewedTargetMoved { current });
        }
        let head = delta.commits.last().map(|head| head.origin);
        if packet.target_head() != delta.target.origin.commit
            || packet.target_revision() != current.get()
            || head.map(|head| head.commit) != Some(packet.source_head())
        {
            return Err(merge(MergeDenial::ReviewArchiveForged));
        }
        delta
            .frontiers
            .iter()
            .map(|frontier| {
                let observed = admit(frontier)?;
                let branch = None;
                Ok((frontier.origin, ImportedCommit { observed, branch }))
            })
            .collect()
    }

    fn admit_source(
        &self,
        delta: &WorthQueryArchiveBranchDelta<'_>,
    ) -> Result<WorthQueryAdmittedArchiveSource, BranchDenial> {
        use worth_execution::ExecutionRequestArrayBuilder;
        let mut transported =
            ExecutionRequestArrayBuilder::allocate(*self.execution, delta.commits.len())
                .map_err(super::archive::archive_array_denial)?;
        for commit in &delta.commits {
            transported
                .push(WorthQueryTransportedCommit {
                    origin: archived(commit.origin)?,
                    bodies: &commit.authored_bodies,
                })
                .map_err(super::archive::archive_array_denial)?;
        }
        let source = admit_review_archive_source(
            self.graph,
            self.phase,
            transported.elements(),
            delta
                .content
                .iter()
                .map(|content| (content.identity, content.frame)),
        )
        .map_err(merge)?;
        // Two archives that begin at one commit carry it twice. Its events are
        // counted once here, so only one of them is imported.
        let prior = self
            .custody()
            .with_imported_reviews(self.execution, |imports| {
                let matching = || {
                    imports
                        .iter()
                        .filter(|entry| &entry.import.root == source.root())
                };
                let mut ids =
                    ExecutionRequestArrayBuilder::allocate(*self.execution, matching().count())?;
                for entry in matching() {
                    ids.push(entry.review)?;
                }
                ids.seal()
            })?;
        for &id in prior
            .map_err(super::archive::archive_array_denial)?
            .as_ref()
        {
            let entry = self.custody().review(id)?;
            let abandoned = entry.phase == HomeReviewPhase::Cancelled
                && self.occurrence_of(entry.opening.source_branch).is_err();
            if !abandoned {
                return Err(merge(MergeDenial::ReviewArchiveHeld));
            }
        }
        Ok(source)
    }

    /// Draft the review from what was authored, admit the archived packet as
    /// that draft's own, and record the review with the audit of its import.
    fn record_import(
        &self,
        packet: &WorthQueryTransportedReview<'_>,
        (into, from): (WorthQueryProductBranch, WorthQueryProductBranch),
        history: &ImportedHistory,
        (archive, request_key, root): (ReviewArchiveDigest, [u8; 32], [u8; 32]),
    ) -> Result<MergeProposal<P::Schema>, BranchDenial> {
        let forged = || merge(MergeDenial::ReviewArchiveForged);
        let heads = PinnedHeads {
            target: self.observe(into)?,
            source: self.observe(from)?,
        };
        if heads.target.selected_commit().ordinal() != packet.target_head() {
            return Err(BranchDenial::Moved);
        }
        let sides = packet.resolved();
        let conflicts = u32::try_from(sides.len()).map_err(|_| forged())?;
        let draft = self.sided_draft(&heads, conflicts, sides)?;
        if !packet.seals(&draft.resolved, &history.records) {
            return Err(forged());
        }
        let proposer = self.custody_principal();
        let mut opening = HomeReviewOpening {
            target_branch: into.occurrence_ordinal(),
            target_revision: heads.target.reference_generation().get(),
            target_commit: heads.target.selected_commit().ordinal(),
            source_branch: from.occurrence_ordinal(),
            source_revision: heads.source.reference_generation().get(),
            source_commit: heads.source.selected_commit().ordinal(),
            conflicts,
            proposer: proposer.clone(),
            request_key,
            sealed: None,
        };
        let sealed = WorthQueryReviewPacket::seal(
            review_heads(&opening, &heads, None),
            &draft.resolved,
            sides.iter().cloned(),
        );
        let digest = sealed.ok_or_else(forged)?.digest().bytes();
        opening.sealed = (conflicts == 0).then_some(digest);
        let audit = HomeBranchAudit {
            principal: proposer,
            operation: BranchAuditOperation::ImportReviewArchive.code().to_owned(),
            branch: self.label(BranchLabel::Branch(into)),
            revision: Some(opening.target_revision),
            refusal: None,
        };
        let import = HomeReviewImport {
            archive: archive.bytes(),
            root,
            commits: history.commits.clone(),
            digest,
            resolutions: sides
                .iter()
                .map(|(index, choice)| {
                    let bytes = crate::application_home::HomeReviewChoice::new(choice.bytes())
                        .ok_or_else(forged)?;
                    Ok((*index, bytes))
                })
                .collect::<Result<_, BranchDenial>>()?,
        };
        let custody = self.custody();
        let id = custody.open_imported_review(self.execution, opening, (import, audit))?;
        Ok(MergeProposal::at_revision(id, custody.review(id)?.revision))
    }
}
