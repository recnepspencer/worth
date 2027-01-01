//! Immutable approval inputs. The fence rebuilds the digest from the actual
//! edits, including tag comparisons and every protection bit.
use crate::Error;
use std::collections::BTreeSet;
use worth_authz::{
    ApprovalFreshness, ApprovalSubject, BranchProtection, IntentDigest, PublicationEdit,
    PublicationEdits, RefOrigin,
};
pub use worth_authz::{BranchIntent, ExtraClauses};
use worth_id::{BranchMergePair, CommitId, Derivation, Domain, EntityId, HomeId, Stamp};
use worth_merge::ApprovalDigest;
use worth_relational::{
    ActionPlan, ApprovalDecl, ApprovalTouch, BranchSharingRow, Reader, Resolutions, RowKey,
    RowSpace,
};

/// Home-owned record writes computed on the exact publication root and landed
/// commit inside the same WAL frame as a ref publication or branch deletion.
pub type PublicationWrite = std::sync::Arc<
    dyn Fn(&worth_relational::DbRoot, CommitId) -> Result<Vec<worth_relational::LoggedWrite>, Error>
        + Send
        + Sync,
>;

/// What one publication applies beside its landing, and the row stamps on
/// the target it rests on.
#[derive(Clone)]
pub(crate) struct Edits {
    pub(crate) reader: Reader,
    pub(crate) edits: Vec<PublicationEdit>,
    pub(crate) expected: Vec<(EntityId, Option<Stamp>)>,
    pub(crate) effects: Vec<worth_relational::EffectFence>,
    pub(crate) commit_writes: Vec<PublicationWrite>,
}
#[derive(Clone, Debug)]
pub(crate) struct Publication {
    pub terms: BranchIntent,
    /// What the target's gates read of this publication.
    pub edits: PublicationEdits,
    sealed: [u8; 32],
    pub route: Route,
}
#[derive(Debug)]
pub(crate) struct Terms {
    pub basis: [u8; 32],
    pub reader: Reader,
    pub effect: [u8; 32],
    pub touched: Vec<worth_authz::RowRef>,
    pub aspects: BTreeSet<worth_id::SchemaAspectId>,
}
#[derive(Clone, Debug)]
pub(crate) enum Route {
    Merge(Option<[u8; 32]>),
    Refs,
    Direct(ActionPlan),
    Signed(ActionPlan, std::sync::Arc<Terms>),
}

impl Route {
    fn refs_only(&self) -> bool {
        matches!(self, Self::Refs | Self::Direct(_))
    }
}
fn origin(value: RefOrigin) -> u64 {
    match value {
        RefOrigin::BranchHead => 0,
        RefOrigin::LandedCommit => 1,
    }
}
impl Publication {
    pub fn new(terms: &BranchIntent, asked: Option<&Edits>, route: Route) -> Self {
        let (edits, expected) = asked.map_or((&[][..], &[][..]), |e| (&e.edits, &e.expected));
        let mut hash = Derivation::new(Domain::MergePlan)
            .framed(b"edits")
            .u64(u64::from(route.refs_only()));
        for edit in edits {
            hash = match edit {
                PublicationEdit::Pin {
                    name,
                    origin: at,
                    protection,
                } => hash
                    .framed(b"pin")
                    .framed(name.as_bytes())
                    .u64(origin(*at))
                    .u64(BranchSharingRow::of(*protection).bits()),
                PublicationEdit::Tag {
                    slot,
                    expected,
                    origin: at,
                } => {
                    let hash = hash.framed(b"tag").u64(u64::from(*slot)).u64(origin(*at));
                    match expected {
                        None => hash.u64(0),
                        Some(id) => hash.u64(1).fixed(&id.to_bytes()),
                    }
                }
                PublicationEdit::Share { branch, protection } => hash
                    .framed(b"share")
                    .u64(branch.get())
                    .u64(u64::from(protection.is_some()))
                    .u64(
                        BranchSharingRow::of(protection.unwrap_or(BranchProtection::open())).bits(),
                    ),
                PublicationEdit::CloseMergedSource {
                    source,
                    merged_into,
                } => hash
                    .framed(b"close-merged-source")
                    .u64(source.get())
                    .u64(merged_into.get()),
            };
        }
        for (entity, stamp) in expected {
            hash = hash.framed(b"expect").fixed(&entity.to_le_bytes());
            hash = match stamp {
                None => hash.u64(0),
                Some(at) => hash
                    .u64(1)
                    .u64(u64::from(at.epoch().get()))
                    .u64(at.seq().get()),
            };
        }
        Self {
            terms: terms.clone(),
            edits: edits.into(),
            sealed: hash.finish(),
            route,
        }
    }
    /// Whether the landing also edits other refs.
    pub fn composed(&self) -> bool {
        !self.edits.is_empty() || self.signed().is_some()
    }
    pub fn action(&self) -> Option<ActionPlan> {
        match self.route {
            Route::Direct(a) | Route::Signed(a, _) => Some(a),
            Route::Refs | Route::Merge(_) => None,
        }
    }
    pub fn signed(&self) -> Option<&Terms> {
        if let Route::Signed(_, terms) = &self.route {
            Some(terms)
        } else {
            None
        }
    }
    pub fn refs_only(&self) -> bool {
        self.route.refs_only()
    }
    pub fn extra_rules(&self) -> impl Iterator<Item = ApprovalDecl> + '_ {
        self.terms
            .extra
            .rules()
            .map(|(id, q)| ApprovalDecl::new(id, ApprovalTouch::Always, q))
    }
    pub fn additional(&self) -> Vec<ApprovalDecl> {
        let mut rules: Vec<_> = self.extra_rules().collect();
        rules.extend(self.action().map(|a| a.rule()));
        rules
    }
    pub fn proposal(
        &self,
        home: HomeId,
        BranchMergePair { target, source }: BranchMergePair,
        (target_head, source_head): (CommitId, CommitId),
        resolutions: &Resolutions,
        contribution: Option<(&[CommitId], &RowSpace, &BTreeSet<RowKey>)>,
    ) -> Result<ApprovalProposal, Error> {
        let choices = resolutions
            .plan(home, target_head, source_head, &[])?
            .resolutions_digest();
        let mut hash = Derivation::new(Domain::MergePlan)
            .framed(b"publication")
            .u64(target.get())
            .u64(source.get())
            .fixed(&source_head.to_bytes())
            .fixed(choices.as_bytes())
            .fixed(&self.sealed);
        let freshness = if self.terms.source_pinned {
            hash = hash.framed(b"source");
            // Rewinding the target can introduce authors without moving the
            // source. Unrelated advances leave this common frontier intact.
            if target != source {
                let (bases, head, keys) = contribution.ok_or(Error::MergePlanChanged)?;
                for base in bases.iter().collect::<BTreeSet<_>>() {
                    hash = hash.framed(b"base").fixed(&base.to_bytes());
                }
                // A choice cannot silently resolve a new conflict after
                // an edit to its target. Preview uses only disclosed keys.
                for key in keys.iter().filter(|key| resolutions.choice(key).is_some()) {
                    hash = hash
                        .framed(b"resolution")
                        .framed(worth_value::encode_column(key)?.as_bytes());
                    if let Some(row) = head.get(key)? {
                        hash = hash
                            .u64(1)
                            .framed(worth_value::encode_column(row.cell())?.as_bytes());
                    } else {
                        hash = hash.u64(0);
                    }
                }
            }
            ApprovalFreshness::SourcePinned
        } else {
            hash = hash.framed(b"exact").fixed(&target_head.to_bytes());
            ApprovalFreshness::ExactHeads { target_head }
        };
        if let Some(action) = self.action() {
            hash = hash.framed(b"action").fixed(&action.input_digest());
        }
        hash = self.terms.bind(hash);
        if let Some(signed) = self.signed() {
            hash = Derivation::new(Domain::MergePlan)
                .framed(b"signed-merge/v1")
                .fixed(&signed.basis)
                .fixed(&hash.finish())
                .fixed(&signed.effect);
        }
        let review = hash.finish();
        let digest = self.action().map_or(review, |action| {
            ActionPlan::reviewed_digest(action.input_digest(), review)
        });
        Ok(ApprovalProposal {
            subject: ApprovalSubject::BranchSource {
                target,
                source,
                source_head,
                freshness,
            },
            digest: ApprovalDigest::from_bytes(digest),
            operation: Operation::Branch(self.clone(), resolutions.clone()),
        })
    }
}
impl Default for Publication {
    fn default() -> Self {
        Self::new(&BranchIntent::default(), None, Route::Merge(None))
    }
}
#[derive(Clone, Debug)]
pub(crate) enum Operation {
    Action(std::sync::Arc<worth_relational::CaseReview>),
    Branch(Publication, Resolutions),
}

/// A previewed operation. Votes and proof challenges share the same digest.
#[derive(Clone)]
pub struct ApprovalProposal {
    subject: ApprovalSubject,
    digest: ApprovalDigest,
    pub(crate) operation: Operation,
}
impl std::fmt::Debug for ApprovalProposal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApprovalProposal { .. }")
    }
}
impl ApprovalProposal {
    pub fn action(case: worth_relational::CaseReview) -> Self {
        Self {
            subject: case.action().subject(case.branch()),
            digest: ApprovalDigest::from_bytes(case.digest()),
            operation: Operation::Action(std::sync::Arc::new(case)),
        }
    }
    pub fn review_output(&self) -> Option<&[Option<worth_value::Value>]> {
        self.reviewed_case()
            .map(worth_relational::CaseReview::output)
    }
    pub fn case_deadline(&self) -> Option<worth_value::Timestamp> {
        self.reviewed_case()
            .and_then(worth_relational::CaseReview::deadline)
    }
    pub(crate) fn reviewed_case(&self) -> Option<&worth_relational::CaseReview> {
        match &self.operation {
            Operation::Action(case) => Some(case),
            Operation::Branch(..) => None,
        }
    }
    pub fn with_case(mut self, case: worth_relational::CaseReview) -> Self {
        self.operation = Operation::Action(std::sync::Arc::new(case));
        self
    }
    pub(crate) fn merge_source(&self) -> Result<(BranchMergePair, CommitId), Error> {
        match self.subject {
            ApprovalSubject::BranchSource {
                target,
                source,
                source_head,
                ..
            } => Ok((BranchMergePair { target, source }, source_head)),
            _ => Err(Error::MergePlanChanged),
        }
    }
    pub(crate) fn publication(&self) -> Result<&Publication, Error> {
        match &self.operation {
            Operation::Branch(publication, _) => Ok(publication),
            Operation::Action(..) => Err(Error::StalePlan(
                worth_relational::StalePlanReason::EvidenceChanged,
            )),
        }
    }
    pub fn subject(&self) -> ApprovalSubject {
        self.subject
    }
    pub fn digest(&self) -> ApprovalDigest {
        self.digest
    }
    pub fn intent(&self) -> IntentDigest {
        IntentDigest::new(self.digest.to_bytes())
    }
}
