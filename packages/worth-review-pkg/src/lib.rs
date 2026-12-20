//! Userland change review over the public front door alone: the author
//! proposes the branch their session is on to land on the reviewer's
//! branch; the candidate lists its conflicts as rows, takes one resolution
//! per conflict, seals the merge plan's digest, collects an approval the
//! approver's own session mints (never the author's) and lands the merge
//! compare-and-swap on the sealed digest. The review keeps its state in
//! memory: the home records nothing for it until the merge itself.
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
    Approval, ApprovalDigest, BranchId, ConflictKind, EntityId, MergeConflict, MergeResolutions,
    MergeReview, PrincipalId, Receipt, Session, Side,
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
    conflicts: Vec<(MergeConflict, Option<&'static str>, Option<Side>)>,
    sealed: Option<worth_query_host::ApprovalProposal>,
    approval: Option<Approval>,
}

impl<P: WorthProgram> ReviewCandidate<P> {
    /// Opens a review of the branch `author`'s session is on landing on
    /// `reviewer`'s branch; the author is that session's principal.
    pub fn open<A>(reviewer: &Session<P>, author: &Session<A>) -> Result<Self, Error> {
        let source = author.branch()?;
        let preview = reviewer.branches().preview_merge(source, None)?;
        let program = reviewer.program();
        let conflicts = (preview.conflicts().iter().cloned())
            .map(|conflict| {
                let table = conflict.entity().table();
                let row = program
                    .parts()
                    .entities
                    .iter()
                    .find(|entity| entity.table() == table)
                    .map(|entity| entity.name());
                (conflict, row, None)
            })
            .collect();
        Ok(Self {
            review: preview,
            target: reviewer.branch()?,
            source,
            author: author.principal(),
            conflicts,
            sealed: None,
            approval: None,
        })
    }

    pub fn target(&self) -> BranchId {
        self.target
    }

    pub fn source(&self) -> BranchId {
        self.source
    }

    /// Every conflict, with its chosen resolution.
    pub fn conflicts(&self) -> Vec<ConflictRow> {
        (self.conflicts.iter())
            .map(|(conflict, row, resolution)| ConflictRow {
                entity: conflict.entity(),
                row: *row,
                kind: conflict.kind(),
                resolution: *resolution,
            })
            .collect()
    }

    /// Keeps `side`'s version of every conflicting row of `entity`. Any
    /// seal and approval lapse: the plan changed.
    pub fn resolve(&mut self, entity: EntityId, side: Side) -> Result<(), Error> {
        let mut found = false;
        for (conflict, _, resolution) in &mut self.conflicts {
            if conflict.entity() == entity {
                *resolution = Some(side);
                found = true;
            }
        }
        (self.sealed, self.approval) = (None, None);
        match found {
            true => Ok(()),
            false => Err(Error::NoSuchConflict(entity)),
        }
    }

    fn resolutions(&self) -> Result<MergeResolutions<P>, Error> {
        let mut choices = self.review.resolutions();
        let remaining = self
            .conflicts
            .iter()
            .filter(|(_, _, side)| side.is_none())
            .count();
        if remaining > 0 {
            return Err(Error::Unresolved { remaining });
        }
        let side = |entity| {
            self.conflicts
                .iter()
                .find(|(c, _, _)| c.entity() == entity)
                .and_then(|(_, _, side)| *side)
                .ok_or(Error::NoSuchConflict(entity))
        };
        for field in self.review.field_conflicts() {
            self.review
                .choose(&mut choices, field, side(field.entity)?)?;
        }
        for life in self.review.lifecycle_conflicts() {
            self.review
                .choose_lifecycle(&mut choices, life, side(life.entity())?)?;
        }
        for edge in self.review.edge_conflicts() {
            self.review
                .choose_edge(&mut choices, edge, side(edge.entity())?)?;
        }
        Ok(choices)
    }

    /// Seals the plan every resolution makes: the digest the merge must
    /// still have when it lands.
    pub fn seal(&mut self, reviewer: &Session<P>) -> Result<ApprovalDigest, Error> {
        let preview = reviewer
            .branches()
            .preview_merge(self.source, Some(&self.resolutions()?))?;
        let remaining = preview.conflicts().len();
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
        let resolutions = self.resolutions()?;
        Ok(merger.branches().merge_branch(
            self.source,
            Some(&resolutions),
            Some(digest),
            Some(approval),
        )?)
    }
}
