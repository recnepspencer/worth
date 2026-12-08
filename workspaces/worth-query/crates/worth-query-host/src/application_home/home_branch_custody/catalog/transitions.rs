//! The transitions callers record: reviews, settlements, promotions,
//! provenance and audit.
use super::super::record::CustodyRecord;
use super::super::vocabulary::{
    HomeBranchAudit, HomeCommitProvenance, HomeCustodyPrincipal, HomePromotionIntent,
    HomePromotionKey, HomeReviewChoice, HomeReviewId,
};
use super::super::HomeBranchCustodyDenial as Denial;
use super::HomeBranchCustody;
use worth_execution::ExecutionRequest;

impl HomeBranchCustody {
    /// Record one conflict's side, chosen by `author`. Answers the review's
    /// next revision. The author joins the review's authors.
    pub fn resolve(
        &self,
        request: &ExecutionRequest<'_, '_>,
        (review, revision): (HomeReviewId, u64),
        (conflict, choice): (u32, HomeReviewChoice),
        author: HomeCustodyPrincipal,
    ) -> Result<u64, Denial> {
        let resolved = CustodyRecord::ReviewResolved {
            review,
            revision,
            conflict,
            choice,
            author,
        };
        self.transition(request, review, resolved)
    }

    /// Fix the review's draft as `author` sealed it. The author joins the
    /// review's authors.
    pub fn seal(
        &self,
        request: &ExecutionRequest<'_, '_>,
        (review, revision): (HomeReviewId, u64),
        digest: [u8; 32],
        author: HomeCustodyPrincipal,
    ) -> Result<u64, Denial> {
        let sealed = CustodyRecord::ReviewSealed {
            review,
            revision,
            digest,
            author,
        };
        self.transition(request, review, sealed)
    }

    /// Propose the sealed draft as `author`, who joins the review's authors.
    pub fn submit(
        &self,
        request: &ExecutionRequest<'_, '_>,
        (review, revision): (HomeReviewId, u64),
        author: HomeCustodyPrincipal,
    ) -> Result<u64, Denial> {
        let submitted = CustodyRecord::ReviewSubmitted {
            review,
            revision,
            author,
        };
        self.transition(request, review, submitted)
    }

    pub fn cancel(
        &self,
        request: &ExecutionRequest<'_, '_>,
        (review, revision): (HomeReviewId, u64),
    ) -> Result<u64, Denial> {
        let cancelled = CustodyRecord::ReviewCancelled { review, revision };
        self.transition(request, review, cancelled)
    }

    /// Record that an approval under `key` is about to move the target. Its
    /// fate is the target's to tell until it lands or is voided.
    pub fn begin_settlement(
        &self,
        request: &ExecutionRequest<'_, '_>,
        (review, revision): (HomeReviewId, u64),
        (key, expected_revision): ([u8; 32], u64),
        approver: HomeCustodyPrincipal,
    ) -> Result<u64, Denial> {
        let begun = CustodyRecord::SettlementBegun {
            review,
            revision,
            key,
            expected_revision,
            approver,
        };
        self.transition(request, review, begun)
    }

    pub fn land_settlement(
        &self,
        request: &ExecutionRequest<'_, '_>,
        review: HomeReviewId,
        (revision, commit): (u64, u64),
        audit: HomeBranchAudit,
    ) -> Result<(), Denial> {
        let landed = CustodyRecord::SettlementLanded {
            review,
            revision,
            commit,
            audit,
        };
        self.record(request, landed).map(drop)
    }

    /// The target certainly did not move: the review is proposed again.
    pub fn void_settlement(
        &self,
        request: &ExecutionRequest<'_, '_>,
        review: HomeReviewId,
    ) -> Result<(), Denial> {
        self.record(request, CustodyRecord::SettlementVoided { review })
            .map(drop)
    }

    pub fn allocate_promotion(
        &self,
        request: &ExecutionRequest<'_, '_>,
        intent: HomePromotionIntent,
    ) -> Result<HomePromotionKey, Denial> {
        let position = self.record(request, CustodyRecord::PromotionAllocated(intent))?;
        self.read(|ledger| ledger.promotion_at(position))
    }

    /// Record that `promoter` is about to import the promotion. Its fate is
    /// the target's to tell until it lands or is released.
    pub fn begin_promotion(
        &self,
        request: &ExecutionRequest<'_, '_>,
        key: HomePromotionKey,
        promoter: HomeCustodyPrincipal,
    ) -> Result<(), Denial> {
        let promotion = self.promotion(key)?.ordinal;
        let begun = CustodyRecord::PromotionBegun {
            promotion,
            promoter,
        };
        self.record(request, begun).map(drop)
    }

    pub fn land_promotion(
        &self,
        request: &ExecutionRequest<'_, '_>,
        key: HomePromotionKey,
        (revision, commit): (u64, u64),
    ) -> Result<(), Denial> {
        let promotion = self.promotion(key)?.ordinal;
        let landed = CustodyRecord::PromotionLanded {
            promotion,
            revision,
            commit,
        };
        self.record(request, landed).map(drop)
    }

    /// Withdraw the promotion: nothing of it is committed, and the key's fate is
    /// final.
    pub fn void_promotion(
        &self,
        request: &ExecutionRequest<'_, '_>,
        key: HomePromotionKey,
    ) -> Result<(), Denial> {
        let promotion = self.promotion(key)?.ordinal;
        self.record(request, CustodyRecord::PromotionVoided { promotion })
            .map(drop)
    }

    /// The import certainly did not land: the key stays allocated and may settle.
    pub fn release_promotion(
        &self,
        request: &ExecutionRequest<'_, '_>,
        key: HomePromotionKey,
    ) -> Result<(), Denial> {
        let promotion = self.promotion(key)?.ordinal;
        self.record(request, CustodyRecord::PromotionReleased { promotion })
            .map(drop)
    }

    /// Record that `branch`'s history was read for provenance through `revision`.
    pub fn mark_reconciled(
        &self,
        request: &ExecutionRequest<'_, '_>,
        branch: u64,
        revision: u64,
    ) -> Result<(), Denial> {
        self.record(
            request,
            CustodyRecord::ProvenanceReconciled { branch, revision },
        )
        .map(drop)
    }

    pub fn record_provenance(
        &self,
        request: &ExecutionRequest<'_, '_>,
        provenance: HomeCommitProvenance,
    ) -> Result<(), Denial> {
        self.record(request, CustodyRecord::Provenance(provenance))
            .map(drop)
    }

    pub fn record_audit(
        &self,
        request: &ExecutionRequest<'_, '_>,
        audit: HomeBranchAudit,
    ) -> Result<(), Denial> {
        self.record(request, CustodyRecord::Audit(audit)).map(drop)
    }

    /// Project one committed World's move into the branch audit, once per
    /// reference incarnation and revision.
    pub fn record_navigation_audit(
        &self,
        request: &ExecutionRequest<'_, '_>,
        incarnation: u64,
        audit: HomeBranchAudit,
    ) -> Result<(), Denial> {
        let revision = audit.revision.ok_or(Denial::Malformed)?;
        self.record(
            request,
            CustodyRecord::NavigationAudit {
                incarnation,
                revision,
                audit,
            },
        )
        .map(drop)
    }
}
