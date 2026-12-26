//! Approval quorums over committed facts for a merge or a declared action.
//! Each clause checks the current branch ability and author separation.

use std::collections::BTreeSet;

use worth_id::EntityId;

use super::allocation::Allocation;
use super::branch::require_on_rows;
use super::{ApprovalClause, QuorumExpr, QuorumRequest};
use crate::facts::{Ability, FactReader};
use crate::rebac::{Access, Audience, Authorizer};
use crate::{BranchAuthorization, Error};

/// The principals who authored the subject, including replayed commits.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AuthorSet {
    /// Every author is recorded.
    Known(BTreeSet<EntityId>),
    /// Some carried commit records no author: separation from authors
    /// cannot be decided, so a clause needing it refuses.
    Unknown,
}

/// Why a recorded approval counts toward no clause of a quorum.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ApprovalDiscard {
    /// It approves an earlier plan for this subject.
    PlanChanged,
    /// The approver is the principal landing the merge, whose own approval
    /// never counts.
    Lander,
    /// The approver is no longer an active principal.
    Inactive,
    /// The approver cannot read every subject row or access the merge source.
    OutOfReach,
    /// The approver holds no clause's ability on the target.
    LacksAbility,
    /// The approver authored the subject, and each clause
    /// whose ability it holds separates approvers from authors.
    AuthorCannotApprove,
    /// Each clause whose ability the approver holds separates approvers
    /// from authors, and some carried commit records no author.
    AuthorsUnknown,
}

/// How far the recorded approvals go toward the required quorums.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct QuorumProgress {
    /// Whether every demanded quorum is met now.
    pub met: bool,
    /// The approvers some clause counts, in the order they were named.
    pub counted: Vec<EntityId>,
    /// Every other approver named, with why it counts toward no clause.
    pub discarded: Vec<(EntityId, ApprovalDiscard)>,
}

impl AuthorSet {
    pub fn known(authors: impl IntoIterator<Item = EntityId>) -> Self {
        Self::Known(authors.into_iter().collect())
    }

    /// Whether `principal` is known not to be an author.
    pub fn excludes(
        &self,
        principal: EntityId,
        auth: &Authorizer<'_>,
    ) -> Result<Option<bool>, Error> {
        match self {
            Self::Known(authors) => Ok(Some(
                !authors.contains(&principal)
                    && (authors.is_empty()
                        || authors.is_disjoint(&auth.linked_principals(principal)?)),
            )),
            Self::Unknown => Ok(None),
        }
    }
}

/// Whether a clause holds: `None` when it turns on authors that are
/// unknown, so it neither holds nor fails.
type Verdict = Option<bool>;

/// An approval that passed standing, lander and both row checks.
/// Keep the best explanation across *all* leaves, even for a short-circuit
/// result, so progress and the final commit name the same signers.
struct Voter<'a> {
    access: Access<'a>,
    excluded: Verdict,
    may_approve: bool,
    discard: Option<ApprovalDiscard>,
}

impl Voter<'_> {
    fn assess(&mut self, clause: ApprovalClause) -> Verdict {
        let branch = self.access.audience().branch();
        let allowed = self.may_approve
            && clause.group.is_none_or(|g| self.access.member_of(g))
            && self
                .access
                .check_branch(clause.ability, branch)
                .is_allowed();
        let held = crate::kernel::approval_holds(allowed, clause.separate, self.excluded);
        if allowed {
            self.discard = match held {
                Some(true) => None,
                Some(false) => self.discard.map(|_| ApprovalDiscard::AuthorCannotApprove),
                None => self.discard.map(|_| ApprovalDiscard::AuthorsUnknown),
            };
        }
        held
    }
}

fn tally(
    authorization: &BranchAuthorization,
    facts: &dyn FactReader,
    request: &QuorumRequest<'_>,
) -> Result<(QuorumProgress, Option<Error>), Error> {
    let mut seen = BTreeSet::new();
    let mut voters = Vec::new();
    let mut progress = QuorumProgress::default();
    let auth = Authorizer::new(facts, authorization.policy());
    let separates = request.quorum.iter().any(|(_, q)| q.separates_authors());
    for &approver in request.approvers {
        if !seen.insert(approver) {
            return Err(Error::ApproverRepeated { approver });
        }
        match counting(authorization, facts, request, approver)? {
            Ok(access) => {
                let excluded = match request.authors {
                    Some(authors) if separates => authors.excludes(approver, &auth)?,
                    _ => None,
                };
                // Recorded branch votes always require Approve. Holding a
                // clause's additional role cannot revive a revoked vote.
                let may_approve = request.source.is_none()
                    || access
                        .check_branch(Ability::Approve, request.actor.branch())
                        .is_allowed();
                voters.push(Voter {
                    may_approve,
                    access,
                    excluded,
                    discard: Some(ApprovalDiscard::LacksAbility),
                });
            }
            Err(discard) => progress.discarded.push((approver, discard)),
        }
    }
    let branch = request.actor.branch();
    let mut refusal = None;
    for &(rule, quorum) in request.quorum {
        match satisfied(quorum, &mut voters, facts, branch) {
            Some(true) => continue,
            Some(false) => refusal.get_or_insert(Error::QuorumUnmet { branch, rule }),
            None => refusal.get_or_insert(Error::AuthorsUnknown { branch }),
        };
    }
    progress.met = refusal.is_none();
    for voter in voters {
        let who = voter.access.audience().principal();
        match voter.discard {
            Some(why) => progress.discarded.push((who, why)),
            None => progress.counted.push(who),
        }
    }
    Ok((progress, refusal))
}

/// `approver`'s access on the target, when its approval counts at all: an
/// active principal reading every touched row. For a merge the
/// approver also reads the source and differs from the lander.
fn counting<'a>(
    authorization: &'a BranchAuthorization,
    facts: &'a dyn FactReader,
    request: &QuorumRequest<'_>,
    approver: EntityId,
) -> Result<Result<Access<'a>, ApprovalDiscard>, Error> {
    if request.source.is_some() && approver == request.actor.principal() {
        return Ok(Err(ApprovalDiscard::Lander));
    }
    let audience = Audience::new(approver, request.actor.branch(), request.actor.at());
    let access = Authorizer::new(facts, authorization.policy())
        .access(audience)?
        .acting();
    if !access.is_active() {
        return Ok(Err(ApprovalDiscard::Inactive));
    }
    match require_on_rows(&access, Ability::Read, request.touched) {
        Ok(()) => {}
        Err(Error::RowsOutOfReach { .. }) => return Ok(Err(ApprovalDiscard::OutOfReach)),
        Err(other) => return Err(other),
    }
    let Some((source, source_facts)) = request.source else {
        return Ok(Ok(access));
    };
    let source_facts = source_facts.unwrap_or(facts);
    let at_source = audience.on_branch(source);
    match authorization.authorize_source_read(source_facts, at_source, request.touched) {
        Ok(()) => Ok(Ok(access)),
        Err(Error::RowsOutOfReach { .. } | Error::MissingRight { .. }) => {
            Ok(Err(ApprovalDiscard::OutOfReach))
        }
        Err(Error::PrincipalInactive { .. }) => Ok(Err(ApprovalDiscard::Inactive)),
        Err(other) => Err(other),
    }
}

/// Fold three-valued decisions without skipping any voter's explanation.
/// False decides a conjunction, true decides a disjunction.
fn combine(verdicts: impl Iterator<Item = Verdict>, all: bool) -> Verdict {
    let (mut decided, mut unknown) = (false, false);
    for verdict in verdicts {
        decided |= verdict == Some(!all);
        unknown |= verdict.is_none();
    }
    match (decided, unknown) {
        (true, _) => Some(!all),
        (false, true) => None,
        (false, false) => Some(all),
    }
}

fn thresholds(
    clauses: impl IntoIterator<Item = ApprovalClause>,
    voters: &mut [Voter<'_>],
    distinct: bool,
) -> Verdict {
    let mut allocation = Allocation::default();
    let verdict = combine(
        clauses.into_iter().map(|clause| {
            let mut holding = 0;
            let mut unknown = false;
            let mut eligible = Vec::new();
            for (index, voter) in voters.iter_mut().enumerate() {
                match voter.assess(clause) {
                    Some(true) => {
                        holding += 1;
                        if distinct {
                            eligible.push(index);
                        }
                    }
                    Some(false) => {}
                    None => unknown = true,
                }
            }
            let needed = usize::from(clause.count.get());
            if distinct && holding >= needed {
                allocation.require(eligible, needed);
            }
            crate::kernel::quorum_tally(holding, needed, unknown)
        }),
        true,
    );
    verdict.map(|met| met && (!distinct || allocation.possible(voters.len())))
}

fn satisfied(
    quorum: QuorumExpr,
    voters: &mut [Voter<'_>],
    facts: &dyn FactReader,
    branch: worth_id::BranchId,
) -> Verdict {
    match quorum {
        QuorumExpr::All(clauses) | QuorumExpr::Any(clauses) => combine(
            clauses.iter().map(|c| satisfied(*c, voters, facts, branch)),
            matches!(quorum, QuorumExpr::All(_)),
        ),
        QuorumExpr::AtLeast {
            count,
            ability,
            distinct_from_authors,
        } => thresholds(
            [ApprovalClause::ability(
                count,
                ability,
                distinct_from_authors,
            )],
            voters,
            false,
        ),
        QuorumExpr::Group {
            count,
            group,
            distinct_from_authors,
        } => thresholds(
            [ApprovalClause::group(count, group, distinct_from_authors)],
            voters,
            false,
        ),
        QuorumExpr::AllDistinct(clauses) => thresholds(clauses.iter().copied(), voters, true),
        QuorumExpr::BranchGroups {
            distinct_signers,
            distinct_from_authors,
        } => {
            let groups = facts.approval_groups(branch);
            if groups.is_empty() {
                return Some(false);
            }
            let clauses = groups
                .into_iter()
                .map(|(group, count)| ApprovalClause::group(count, group, distinct_from_authors));
            thresholds(clauses, voters, distinct_signers)
        }
    }
}

impl BranchAuthorization {
    /// Refuse an unmet rule or unknown authors, returning the distinct
    /// approvers to record on the commit.
    pub fn require_quorum<'a>(
        &self,
        facts: &dyn FactReader,
        request: impl Into<QuorumRequest<'a>>,
    ) -> Result<Vec<EntityId>, Error> {
        let (progress, refusal) = tally(self, facts, &request.into())?;
        refusal.map_or(Ok(progress.counted), Err)
    }

    /// How far `request`'s recorded approvals go toward the quorums it
    /// demands: whether every one is met now, the approvers some clause
    /// counts, and why each other one does not. Judges only the approvals,
    /// never the merging actor's own rights, so a readiness report can show
    /// progress before anyone tries to land; unknown authors leave a
    /// separating clause unmet.
    pub fn quorum_progress<'a>(
        &self,
        facts: &dyn FactReader,
        request: impl Into<QuorumRequest<'a>>,
    ) -> Result<QuorumProgress, Error> {
        Ok(tally(self, facts, &request.into())?.0)
    }
}
