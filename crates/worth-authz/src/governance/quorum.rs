//! Approval quorums: who must have approved a merge before it lands, and
//! whose approval counts. An approval counts only from an active principal
//! other than the merging one, who reads every row the merge touches and
//! holds the clause's ability on the target branch at the instant the merge
//! is decided; a clause separating approvers from authors also refuses
//! every principal that authored a commit the merge carries, and refuses
//! outright when those authors are not known.

use std::collections::BTreeSet;
use std::num::NonZeroU8;

use worth_id::EntityId;

use super::branch::require_on_rows;
use super::MergeRequest;
use crate::facts::{Ability, AbilityId, FactReader, Rights, RowRef};
use crate::rebac::{Access, Audience, Authorizer};
use crate::{BranchAuthorization, Error};

/// How many approvals, holding what, a merge needs.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum QuorumExpr {
    /// Every clause holds.
    All(&'static [QuorumExpr]),
    /// At least one clause holds; an empty list never does.
    Any(&'static [QuorumExpr]),
    /// At least `count` counted approvers hold `ability` on the target
    /// branch; with `distinct_from_authors`, none of them authored a
    /// commit the merge carries.
    AtLeast {
        count: NonZeroU8,
        ability: Ability,
        distinct_from_authors: bool,
    },
}

/// The principals who authored what a merge carries: every commit's
/// recorded actor between its bases and the source head, and transitively
/// the authors of each commit a carried commit replayed.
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
    /// It approves another plan of the same merge: the plan changed since.
    PlanChanged,
    /// The approver is the principal landing the merge, whose own approval
    /// never counts.
    Lander,
    /// The approver is no longer an active principal.
    Inactive,
    /// The approver cannot read every row the merge touches on the target,
    /// or take them out of the source as the merge does.
    OutOfReach,
    /// The approver holds no clause's ability on the target.
    LacksAbility,
    /// The approver authored a commit the merge carries, and each clause
    /// whose ability it holds separates approvers from authors.
    Author,
    /// Each clause whose ability the approver holds separates approvers
    /// from authors, and some carried commit records no author.
    AuthorsUnknown,
}

/// How far a merge's recorded approvals go toward the quorums it demands.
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
    fn excludes(&self, principal: EntityId) -> Option<bool> {
        match self {
            Self::Known(authors) => Some(!authors.contains(&principal)),
            Self::Unknown => None,
        }
    }
}

/// The approvers who count for `request`, refused when a triggered rule's
/// quorum is unmet or an approver is named twice. Only an approver some
/// clause of a demanded quorum counts is answered: one revoked since, an
/// author, or any approver of a merge demanding no quorum (none triggered,
/// or every one bypassed) is recorded nowhere.
pub(super) fn require_quorum(
    authorization: &BranchAuthorization,
    facts: &dyn FactReader,
    request: &MergeRequest<'_>,
) -> Result<Vec<EntityId>, Error> {
    let target = request.actor.branch();
    let (counted, _) = counted(authorization, facts, request)?;
    for &(rule, quorum) in request.quorum {
        match satisfied(quorum, &counted, request) {
            Some(true) => {}
            Some(false) => {
                return Err(Error::QuorumUnmet {
                    branch: target,
                    rule,
                })
            }
            None => return Err(Error::AuthorsUnknown { branch: target }),
        }
    }
    Ok(answered(&counted, request).0)
}

/// Whether a clause holds: `None` when it turns on authors that are
/// unknown, so it neither holds nor fails.
type Verdict = Option<bool>;

/// `Some(true)` when any verdict holds, else unknown when any is.
fn any_of(verdicts: impl Iterator<Item = Verdict>) -> Verdict {
    let mut unknown = false;
    for verdict in verdicts {
        match verdict {
            Some(true) => return Some(true),
            Some(false) => {}
            None => unknown = true,
        }
    }
    (!unknown).then_some(false)
}

/// `Some(false)` when any verdict fails, else unknown when any is.
fn all_of(verdicts: impl Iterator<Item = Verdict>) -> Verdict {
    let mut unknown = false;
    for verdict in verdicts {
        match verdict {
            Some(true) => {}
            Some(false) => return Some(false),
            None => unknown = true,
        }
    }
    (!unknown).then_some(true)
}

/// Approvers paired with their access on the target.
type Counted<'a> = Vec<(EntityId, Access<'a>)>;
/// Approvers paired with why they count toward no clause.
type Discarded = Vec<(EntityId, ApprovalDiscard)>;

/// Every recorded approver of `request` whose approval counts at all, and
/// every other one with why not; refused when one is named twice.
fn counted<'a>(
    authorization: &'a BranchAuthorization,
    facts: &'a dyn FactReader,
    request: &MergeRequest<'_>,
) -> Result<(Counted<'a>, Discarded), Error> {
    let mut seen = BTreeSet::new();
    let (mut counted, mut discarded) = (Vec::new(), Vec::new());
    for &approver in request.approvers {
        if !seen.insert(approver) {
            return Err(Error::ApproverRepeated { approver });
        }
        match counting(authorization, facts, request, approver)? {
            Ok(access) => counted.push((approver, access)),
            Err(discard) => discarded.push((approver, discard)),
        }
    }
    Ok((counted, discarded))
}

/// The counted approvers some clause of a demanded quorum counts, and
/// every other one with why it holds none; authors unknown to a clause
/// only leave the approver out of it.
fn answered(
    counted: &[(EntityId, Access<'_>)],
    request: &MergeRequest<'_>,
) -> (Vec<EntityId>, Discarded) {
    let (mut answered, mut unheld) = (Vec::with_capacity(counted.len()), Vec::new());
    for (approver, access) in counted {
        let mut quorums = request.quorum.iter();
        let holds_any =
            quorums.any(|&(_, quorum)| holds(quorum, (*approver, access), request) == Some(true));
        match holds_any {
            true => answered.push(*approver),
            false => {
                let quorums = request.quorum.iter().map(|&(_, quorum)| quorum);
                let why = quorums
                    .filter_map(|quorum| separated(quorum, (*approver, access), request))
                    .min()
                    .unwrap_or(ApprovalDiscard::LacksAbility);
                unheld.push((*approver, why));
            }
        }
    }
    (answered, unheld)
}

/// Why `approver`, who holds no clause of `quorum`, was left out of a
/// clause whose ability it holds: it authored the merge or its authors are
/// unknown. `None` when it holds no clause's ability at all.
fn separated(
    quorum: QuorumExpr,
    (approver, access): (EntityId, &Access<'_>),
    request: &MergeRequest<'_>,
) -> Option<ApprovalDiscard> {
    match quorum {
        QuorumExpr::All(clauses) | QuorumExpr::Any(clauses) => clauses
            .iter()
            .filter_map(|clause| separated(*clause, (approver, access), request))
            .min(),
        QuorumExpr::AtLeast {
            ability,
            distinct_from_authors,
            ..
        } => {
            let target = request.actor.branch();
            if !distinct_from_authors || !access.check_branch(ability, target).is_allowed() {
                return None;
            }
            match request
                .authors
                .and_then(|authors| authors.excludes(approver))
            {
                Some(true) => None,
                Some(false) => Some(ApprovalDiscard::Author),
                None => Some(ApprovalDiscard::AuthorsUnknown),
            }
        }
    }
}

/// `approver`'s access on the target, when its approval counts at all: a
/// principal other than the actor, active, reading every touched row on
/// the target and taking it out of the source as a merge does (enter on
/// the source and read there, on the source's facts); otherwise why not.
fn counting<'a>(
    authorization: &'a BranchAuthorization,
    facts: &'a dyn FactReader,
    request: &MergeRequest<'_>,
    approver: EntityId,
) -> Result<Result<Access<'a>, ApprovalDiscard>, Error> {
    if approver == request.actor.principal() {
        return Ok(Err(ApprovalDiscard::Lander));
    }
    let audience = Audience::new(approver, request.actor.branch(), request.actor.at());
    let access = Authorizer::new(facts, authorization.policy()).access(audience)?;
    if !access.is_active() {
        return Ok(Err(ApprovalDiscard::Inactive));
    }
    match require_on_rows(&access, Ability::Read, request.touched) {
        Ok(()) => {}
        Err(Error::RowsOutOfReach { .. }) => return Ok(Err(ApprovalDiscard::OutOfReach)),
        Err(other) => return Err(other),
    }
    let source_facts = request.source_facts.unwrap_or(facts);
    let at_source = audience.on_branch(request.source);
    match authorization.authorize_source_read(source_facts, at_source, request.touched) {
        Ok(()) => Ok(Ok(access)),
        Err(Error::RowsOutOfReach { .. } | Error::MissingRight { .. }) => {
            Ok(Err(ApprovalDiscard::OutOfReach))
        }
        Err(Error::PrincipalInactive { .. }) => Ok(Err(ApprovalDiscard::Inactive)),
        Err(other) => Err(other),
    }
}

/// Whether `quorum` is met by the `counted` approvers.
fn satisfied(
    quorum: QuorumExpr,
    counted: &[(EntityId, Access<'_>)],
    request: &MergeRequest<'_>,
) -> Verdict {
    match quorum {
        QuorumExpr::All(clauses) => all_of(
            clauses
                .iter()
                .map(|clause| satisfied(*clause, counted, request)),
        ),
        QuorumExpr::Any(clauses) => any_of(
            clauses
                .iter()
                .map(|clause| satisfied(*clause, counted, request)),
        ),
        QuorumExpr::AtLeast { count, .. } => {
            let (mut holding, mut unknown) = (0usize, false);
            for (approver, access) in counted {
                match holds(quorum, (*approver, access), request) {
                    Some(true) => holding += 1,
                    Some(false) => {}
                    None => unknown = true,
                }
            }
            match holding >= usize::from(count.get()) {
                true => Some(true),
                false => (!unknown).then_some(false),
            }
        }
    }
}

/// Whether one counted approver satisfies some `AtLeast` clause of
/// `quorum`: holding its ability on the target and, when it separates
/// approvers from authors, known not to be one. A clause whose ability it
/// lacks fails whatever the authors; one turning on unknown authors leaves
/// every other clause to decide.
fn holds(
    quorum: QuorumExpr,
    (approver, access): (EntityId, &Access<'_>),
    request: &MergeRequest<'_>,
) -> Verdict {
    match quorum {
        QuorumExpr::All(clauses) | QuorumExpr::Any(clauses) => any_of(
            clauses
                .iter()
                .map(|clause| holds(*clause, (approver, access), request)),
        ),
        QuorumExpr::AtLeast {
            ability,
            distinct_from_authors,
            ..
        } => {
            if !access
                .check_branch(ability, request.actor.branch())
                .is_allowed()
            {
                return Some(false);
            }
            if !distinct_from_authors {
                return Some(true);
            }
            request
                .authors
                .and_then(|authors| authors.excludes(approver))
        }
    }
}

/// Refuses unless the actor holds each resolution's domain ability on the
/// row it resolves, from the row's own grants.
pub(super) fn require_resolutions(
    actor: &Access<'_>,
    resolving: &[(RowRef, AbilityId)],
) -> Result<(), Error> {
    for &(row, ability) in resolving {
        let needed = Rights::NONE.with(Ability::Custom(ability));
        if !actor.allows(row, needed)? {
            return Err(Error::RowsOutOfReach {
                ability: Ability::Custom(ability),
                branch: actor.audience().branch(),
                unreachable: 1,
            });
        }
    }
    Ok(())
}

impl BranchAuthorization {
    /// How far `request`'s recorded approvals go toward the quorums it
    /// demands: whether every one is met now, the approvers some clause
    /// counts, and why each other one does not. Judges only the approvals,
    /// never the merging actor's own rights, so a readiness report can show
    /// progress before anyone tries to land; unknown authors leave a
    /// separating clause unmet.
    pub fn quorum_progress(
        &self,
        facts: &dyn FactReader,
        request: &MergeRequest<'_>,
    ) -> Result<QuorumProgress, Error> {
        let (counted, mut discarded) = counted(self, facts, request)?;
        let mut quorums = request.quorum.iter();
        let met = quorums.all(|&(_, quorum)| satisfied(quorum, &counted, request) == Some(true));
        let (counted, unheld) = answered(&counted, request);
        discarded.extend(unheld);
        Ok(QuorumProgress {
            met,
            counted,
            discarded,
        })
    }
}
