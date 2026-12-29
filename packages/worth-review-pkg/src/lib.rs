//! Userland change review over the public front door alone: the author
//! proposes the branch their session is on to land on the reviewer's
//! branch; the candidate lists its conflicts as rows, takes one resolution
//! per conflict, seals the merge plan's digest, collects an approval the
//! approver's own session mints (never the author's) and lands the merge
//! compare-and-swap on the sealed digest. The reviewer can save a partial draft
//! and resume it by opening the same pair again.
//!
//! ```
//! use worth_review_pkg::{ConflictRow, Error};
//! use worth_query_host::{ConflictKind, EntityId, Side, TableId};
//! let row = ConflictRow { entity: EntityId::new(TableId::new(1), 1, 0), row: Some("cad.part"), kind: ConflictKind::BothModified, resolution: None };
//! assert!(row.resolution.is_none());
//! let refused = Error::Unresolved { remaining: 1 };
//! assert!(refused.to_string().contains("1 conflict"));
//! let chosen = ConflictRow { resolution: Some(Side::Source), ..row };
//! assert_eq!(chosen.resolution, Some(Side::Source));
//! ```
#![forbid(unsafe_code)]

use std::fmt;
use worth_query_decl::WorthProgram;

use worth_query_host::{
    Approval, ApprovalDigest, BranchId, ConflictKind, DerivedChoice, DerivedConflict, EntityId,
    MergeResolutions, MergeReview, PrincipalId, Receipt, RefusalKind, Session, Side,
};

/// Why a review step refused.
#[derive(Debug)]
pub enum Error {
    /// The front door refused.
    Host(Box<worth_query_host::Error>),
    /// Conflicts remain without a resolution.
    Unresolved { remaining: usize },
    /// The candidate's plan is not sealed, or changed since it was.
    NotSealed,
    /// The author may not approve their own change.
    SelfApproval,
    /// The candidate has no approval yet.
    NotApproved,
    /// No conflict of the candidate is on that entity.
    NoSuchConflict(EntityId),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Host(error) => write!(f, "{error}"),
            Self::Unresolved { remaining } => write!(
                f,
                "{remaining} conflict(s) remain unresolved; resolve each, then seal"
            ),
            Self::NotSealed => {
                f.write_str("the review plan is not sealed; seal it after the last resolution")
            }
            Self::SelfApproval => f.write_str("the author may not approve their own change"),
            Self::NotApproved => f.write_str("the change has no approval yet"),
            Self::NoSuchConflict(entity) => write!(f, "no conflict of this review is on {entity}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<worth_query_host::Error> for Error {
    fn from(error: worth_query_host::Error) -> Self {
        Self::Host(Box::new(error))
    }
}

/// One conflict, as a review lists it.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConflictRow {
    pub entity: EntityId,
    /// The declared entity the row belongs to, when the program declares it.
    pub row: Option<&'static str>,
    pub kind: ConflictKind,
    pub resolution: Option<Side>,
}

/// A change under review: `source` landing on `target`.
pub struct ReviewCandidate<P: WorthProgram> {
    review: MergeReview<P>,
    target: BranchId,
    source: BranchId,
    author: PrincipalId,
    choices: MergeResolutions<P>,
    conflicts: Vec<ConflictRow>,
    sealed: Option<worth_query_host::ApprovalProposal>,
    approval: Option<Approval>,
}

impl<P: WorthProgram> ReviewCandidate<P> {
    /// Opens a review of the branch `author`'s session is on landing on
    /// `reviewer`'s branch; the author is that session's principal.
    /// Resumes a current draft or starts fresh if either branch moved.
    pub fn open<A>(reviewer: &Session<P>, author: &Session<A>) -> Result<Self, Error> {
        let source = author.branch()?;
        let branches = reviewer.branches();
        let draft = match branches.resume_merge_review(source) {
            Ok(saved) => saved,
            Err(error) if error.kind() == RefusalKind::Stale => None,
            Err(error) => return Err(error.into()),
        };
        let review = match draft {
            Some(saved) => saved,
            None => branches.preview_merge(source, None)?,
        };
        Self::from_review(reviewer, author.principal(), source, review)
    }

    fn from_review(
        reviewer: &Session<P>,
        author: PrincipalId,
        source: BranchId,
        review: MergeReview<P>,
    ) -> Result<Self, Error> {
        let choices = review.resolutions();
        let program = reviewer.program();
        let mut conflicts = Vec::new();
        let mut show = |entity: EntityId, kind, resolution| {
            let row = program
                .parts()
                .entities
                .iter()
                .find(|decl| decl.table() == entity.table())
                .map(|decl| decl.name());
            conflicts.push(ConflictRow {
                entity,
                row,
                kind,
                resolution,
            });
        };
        for field in review.field_conflicts() {
            show(field.entity, field.kind, review.chosen(&choices, field)?);
        }
        for life in review.lifecycle_conflicts() {
            show(
                life.entity(),
                ConflictKind::ModifyDelete,
                review.chosen_lifecycle(&choices, life)?,
            );
        }
        for edge in review.edge_conflicts() {
            show(
                edge.entity(),
                edge.kind(),
                review.chosen_edge(&choices, edge)?,
            );
        }
        for law in review
            .conflicts()
            .iter()
            .filter(|c| c.kind() == ConflictKind::Law)
        {
            show(law.entity(), law.kind(), None);
        }
        Ok(Self {
            review,
            choices,
            conflicts,
            target: reviewer.branch()?,
            source,
            author,
            sealed: None,
            approval: None,
        })
    }

    /// Replace the draft and continue with the newly issued handles.
    pub fn save(&mut self, reviewer: &Session<P>) -> Result<(), Error> {
        let branches = reviewer.branches();
        let preview = branches.preview_merge(self.source, Some(&self.choices))?;
        let saved =
            branches.save_merge_review_choices(self.source, &self.choices, preview.digest())?;
        *self = Self::from_review(reviewer, self.author, self.source, saved)?;
        Ok(())
    }

    pub fn target(&self) -> BranchId {
        self.target
    }

    pub fn source(&self) -> BranchId {
        self.source
    }

    /// Every row conflict, with its chosen resolution.
    pub fn conflicts(&self) -> Vec<ConflictRow> {
        self.conflicts.clone()
    }

    /// Producer disputes have directed alternatives instead of row kinds.
    pub fn derived_conflicts(
        &self,
    ) -> Result<Vec<(&DerivedConflict, Option<DerivedChoice>)>, Error> {
        self.review
            .derived_conflicts()
            .iter()
            .map(|d| Ok((d, self.review.chosen_derived(&self.choices, d)?)))
            .collect()
    }

    /// Resolve a single precedence pair using its disclosed directions.
    pub fn resolve_derived(
        &mut self,
        dispute: &DerivedConflict,
        choice: DerivedChoice,
    ) -> Result<(), Error> {
        self.review
            .choose_derived(&mut self.choices, dispute, choice)?;
        (self.sealed, self.approval) = (None, None);
        Ok(())
    }

    /// Keep one side for every disputed row or branch direction on this entity. A failed
    /// choice leaves the previous plan intact.
    pub fn resolve(&mut self, entity: EntityId, side: Side) -> Result<(), Error> {
        let mut choices = self.choices.clone();
        let mut found = false;
        for field in self
            .review
            .field_conflicts()
            .iter()
            .filter(|c| c.entity == entity)
        {
            self.review.choose(&mut choices, field, side)?;
            found = true;
        }
        for life in self
            .review
            .lifecycle_conflicts()
            .iter()
            .filter(|c| c.entity() == entity)
        {
            self.review.choose_lifecycle(&mut choices, life, side)?;
            found = true;
        }
        for edge in self
            .review
            .edge_conflicts()
            .filter(|c| c.entity() == entity)
        {
            self.review.choose_edge(&mut choices, edge, side)?;
            found = true;
        }
        for dispute in self
            .review
            .derived_conflicts()
            .iter()
            .filter(|c| c.subject() == entity && c.directions().contains(&side.into()))
        {
            self.review.choose_derived(&mut choices, dispute, side)?;
            found = true;
        }
        if !found {
            return Err(Error::NoSuchConflict(entity));
        }
        for row in &mut self.conflicts {
            if row.entity == entity && row.kind != ConflictKind::Law {
                row.resolution = Some(side);
            }
        }
        self.choices = choices;
        (self.sealed, self.approval) = (None, None);
        Ok(())
    }

    /// Seals the plan every resolution makes: the digest the merge must
    /// still have when it lands.
    pub fn seal(&mut self, reviewer: &Session<P>) -> Result<ApprovalDigest, Error> {
        let preview = reviewer
            .branches()
            .preview_merge(self.source, Some(&self.choices))?;
        let remaining = preview.conflicts().len() + preview.derived_conflicts().len();
        if remaining > 0 {
            return Err(Error::Unresolved { remaining });
        }
        (self.sealed, self.approval) = (Some(preview.proposal().clone()), None);
        Ok(preview.digest())
    }

    pub fn sealed(&self) -> Option<ApprovalDigest> {
        self.sealed.as_ref().map(|plan| plan.digest())
    }

    pub fn author(&self) -> PrincipalId {
        self.author
    }

    /// Records the approval of the sealed plan `approver`'s own session
    /// mints; the home refuses it unless that principal may approve on
    /// the target.
    pub fn approve(&mut self, approver: &Session<P>) -> Result<(), Error> {
        let plan = self.sealed.as_ref().ok_or(Error::NotSealed)?;
        if approver.principal() == self.author {
            return Err(Error::SelfApproval);
        }
        let approval = approver.branches().approve(plan)?;
        self.approval = Some(approval);
        Ok(())
    }

    /// Lands the approved plan using the resolutions bound to the reviewer
    /// who opened this candidate. The `merger` session must represent that
    /// same principal on the target branch. Landing also checks the sealed
    /// digest and the approver's right to approve.
    pub fn merge(&self, merger: &Session<P>) -> Result<Receipt, Error> {
        let digest = self.sealed().ok_or(Error::NotSealed)?;
        let approval = self.approval.as_ref().ok_or(Error::NotApproved)?;
        Ok(merger.branches().merge_branch(
            self.source,
            Some(&self.choices),
            Some(digest),
            Some(approval),
        )?)
    }
}
