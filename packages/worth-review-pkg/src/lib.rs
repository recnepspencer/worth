//! Userland change review over the public front door alone: the author
//! proposes the branch their session is on to land on the reviewer's
//! branch; the candidate lists its conflicts as rows, takes one resolution
//! per conflict, seals the merge plan's digest, collects an approval the
//! approver's own session mints (never the author's) and lands the merge
//! compare-and-swap on the sealed digest. The reviewer can save a partial draft
//! and resume it by opening the same pair again.
//!
//! ```
//! use worth_review_pkg::Error;
//! use worth_query_host::{Resolution, Side};
//! let refused = Error::Unresolved { remaining: 1 };
//! assert!(refused.to_string().contains("1 conflict"));
//! let choice = Resolution::Side(Side::Source);
//! assert_eq!(choice, Resolution::Side(Side::Source));
//! ```
#![forbid(unsafe_code)]

use std::fmt;
use worth_query_decl::{EntityId, WorthProgram};
use worth_query_host::{
    Approval, ApprovalDigest, BranchId, Conflict, ConflictReview, Receipt, RefusalKind, Resolution,
    ReviewTarget, Session, Side,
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
            Self::NoSuchConflict(entity) => {
                write!(
                    f,
                    "no conflict of this review is on {}",
                    entity.diagnostic()
                )
            }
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
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConflictRow {
    pub conflict: Conflict,
    /// The declared entity the row belongs to, when the program declares it.
    pub row: Option<&'static str>,
    pub resolution: Option<Resolution>,
}

impl ConflictRow {
    pub fn entity(&self) -> EntityId {
        self.conflict.entity()
    }
}

/// A change under review: `source` landing on `target`.
pub struct ReviewCandidate<P: WorthProgram> {
    review: ConflictReview<P>,
    target: BranchId,
    source: BranchId,
    author: EntityId,
    conflicts: Vec<ConflictRow>,
    sealed: Option<ConflictReview<P>>,
    approval: Option<Approval>,
}

impl<P: WorthProgram> ReviewCandidate<P> {
    /// Opens a review of the branch `author`'s session is on landing on
    /// `reviewer`'s branch; the author is that session's principal.
    /// Resumes a current draft or starts fresh if either branch moved.
    pub fn open<A: WorthProgram>(
        reviewer: &Session<P>,
        author: &Session<A>,
    ) -> Result<Self, Error> {
        let source = author.branch()?;
        let branches = reviewer.branches();
        let draft = match branches.resume_merge_review(source) {
            Ok(saved) => saved,
            Err(error) if error.kind() == RefusalKind::Stale => None,
            Err(error) => return Err(error.into()),
        };
        let review = match draft {
            Some(saved) => saved,
            None => branches.review(ReviewTarget::Merge(source))?,
        };
        Self::from_review(reviewer, author.principal(), source, review)
    }

    fn from_review(
        reviewer: &Session<P>,
        author: EntityId,
        source: BranchId,
        review: ConflictReview<P>,
    ) -> Result<Self, Error> {
        let program = reviewer.program();
        let mut conflicts = Vec::new();
        for conflict in review.conflicts() {
            let entity = conflict.entity();
            let row = program
                .parts()
                .entities
                .iter()
                .find(|decl| decl.table() == entity.table())
                .map(|decl| decl.name());
            let resolution = review.chosen(conflict)?;
            conflicts.push(ConflictRow {
                conflict: conflict.clone(),
                row,
                resolution,
            });
        }
        Ok(Self {
            review,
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
        let saved = branches.save_merge_review_choices(&self.review)?;
        *self = Self::from_review(reviewer, self.author, self.source, saved)?;
        Ok(())
    }

    pub fn target(&self) -> BranchId {
        self.target
    }

    pub fn source(&self) -> BranchId {
        self.source
    }

    /// Every disclosed conflict, with its chosen resolution.
    pub fn conflicts(&self) -> Vec<ConflictRow> {
        self.conflicts.clone()
    }

    /// Resolve one specific conflict with an explicit [`Resolution`].
    pub fn resolve_conflict(
        &mut self,
        conflict: &Conflict,
        choice: impl Into<Resolution>,
    ) -> Result<(), Error> {
        let choice = choice.into();
        self.review.resolve(conflict, choice)?;
        for row in &mut self.conflicts {
            if &row.conflict == conflict {
                row.resolution = Some(choice);
            }
        }
        (self.sealed, self.approval) = (None, None);
        Ok(())
    }

    /// Keep one side for every disputed row or branch direction on this entity.
    /// A failed choice leaves the previous plan intact.
    pub fn resolve(&mut self, entity: EntityId, side: Side) -> Result<(), Error> {
        let mut updated = self.review.clone_merge()?;
        let mut found = false;
        let items: Vec<Conflict> = self
            .review
            .conflicts()
            .iter()
            .filter(|c| c.entity() == entity && !matches!(c, Conflict::Policy { .. }))
            .cloned()
            .collect();
        for conflict in &items {
            if let Conflict::Relation {
                directions: Some(dirs),
                ..
            } = conflict
            {
                let dir = side.into();
                if dirs.contains(&dir) {
                    updated.resolve(conflict, Resolution::Derived(dir))?;
                    found = true;
                }
            } else {
                updated.resolve(conflict, Resolution::Side(side))?;
                found = true;
            }
        }
        if !found {
            return Err(Error::NoSuchConflict(entity));
        }
        for row in &mut self.conflicts {
            if row.conflict.entity() == entity && !matches!(row.conflict, Conflict::Policy { .. }) {
                row.resolution = Some(Resolution::Side(side));
            }
        }
        self.review = updated;
        (self.sealed, self.approval) = (None, None);
        Ok(())
    }

    /// Seals the plan every resolution makes: the digest the merge must
    /// still have when it lands.
    pub fn seal(&mut self) -> Result<ApprovalDigest, Error> {
        let mut preview = self.review.clone_merge()?;
        let _ = preview.refresh()?;
        let remaining = preview
            .conflicts()
            .iter()
            .filter(|c| matches!(preview.chosen(c), Ok(None)))
            .count();
        if remaining > 0 {
            return Err(Error::Unresolved { remaining });
        }
        let digest = preview.digest()?;
        (self.sealed, self.approval) = (Some(preview), None);
        Ok(digest)
    }

    pub fn sealed(&self) -> Option<ApprovalDigest> {
        self.sealed.as_ref().and_then(|r| r.digest().ok())
    }

    pub fn author(&self) -> EntityId {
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
        let approval = approver.branches().approve(plan.proposal()?)?;
        self.approval = Some(approval);
        Ok(())
    }

    /// Lands the approved plan using the resolutions bound to the reviewer
    /// who opened this candidate. The `merger` session must represent that
    /// same principal on the target branch. Landing also checks the sealed
    /// digest and the approver's right to approve.
    pub fn merge(&self, merger: &Session<P>) -> Result<Receipt, Error> {
        let plan = self.sealed.as_ref().ok_or(Error::NotSealed)?;
        let approval = self.approval.as_ref().ok_or(Error::NotApproved)?;
        Ok(merger
            .branches()
            .ref_transaction()?
            .land(plan.clone_merge()?, Some(approval))?)
    }
}
