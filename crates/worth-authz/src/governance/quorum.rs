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
    let counted = counted(authorization, facts, request)?;
    for &(rule, quorum) in request.quorum {
        if !satisfied(quorum, &counted, request)? {
            return Err(Error::QuorumUnmet {
                branch: target,
                rule,
            });
        }
    }
    answered(&counted, request)
}

/// Every recorded approver of `request` whose approval counts at all,
/// refused when one is named twice.
fn counted<'a>(
    authorization: &'a BranchAuthorization,
    facts: &'a dyn FactReader,
    request: &MergeRequest<'_>,
) -> Result<Vec<(EntityId, Access<'a>)>, Error> {
    let mut seen = BTreeSet::new();
    let mut counted = Vec::new();
    for &approver in request.approvers {
        if !seen.insert(approver) {
            return Err(Error::ApproverRepeated { approver });
        }
        if let Some(access) = counting(authorization, facts, request, approver)? {
            counted.push((approver, access));
        }
    }
    Ok(counted)
}

/// The counted approvers some clause of a demanded quorum counts; authors
/// unknown to a clause only leave the approver out of it.
fn answered(
    counted: &[(EntityId, Access<'_>)],
    request: &MergeRequest<'_>,
) -> Result<Vec<EntityId>, Error> {
    let mut answered = Vec::with_capacity(counted.len());
    for (approver, access) in counted {
        let mut holds_any = false;
        for &(_, quorum) in request.quorum {
            holds_any = holds_any
                || match holds(quorum, (*approver, access), request) {
                    Ok(holds) => holds,
                    Err(Error::AuthorsUnknown { .. }) => false,
                    Err(other) => return Err(other),
                };
        }
        if holds_any {
            answered.push(*approver);
        }
    }
    Ok(answered)
}

/// `approver`'s access on the target, when its approval counts at all: a
/// principal other than the actor, active, reading every touched row on
/// the target and taking it out of the source as a merge does (enter on
/// the source and read there, on the source's facts).
fn counting<'a>(
    authorization: &'a BranchAuthorization,
    facts: &'a dyn FactReader,
    request: &MergeRequest<'_>,
    approver: EntityId,
) -> Result<Option<Access<'a>>, Error> {
    if approver == request.actor.principal() {
        return Ok(None);
    }
    let audience = Audience::new(approver, request.actor.branch(), request.actor.at());
    let access = Authorizer::new(facts, authorization.policy()).access(audience)?;
    if !access.is_active() {
        return Ok(None);
    }
    match require_on_rows(&access, Ability::Read, request.touched) {
        Ok(()) => {}
        Err(Error::RowsOutOfReach { .. }) => return Ok(None),
        Err(other) => return Err(other),
    }
    let source_facts = request.source_facts.unwrap_or(facts);
    let at_source = audience.on_branch(request.source);
    match authorization.authorize_source_read(source_facts, at_source, request.touched) {
        Ok(()) => Ok(Some(access)),
        Err(
            Error::RowsOutOfReach { .. }
            | Error::MissingRight { .. }
            | Error::PrincipalInactive { .. },
        ) => Ok(None),
        Err(other) => Err(other),
    }
}

fn satisfied(
    quorum: QuorumExpr,
    counted: &[(EntityId, Access<'_>)],
    request: &MergeRequest<'_>,
) -> Result<bool, Error> {
    match quorum {
        QuorumExpr::All(clauses) => {
            for clause in clauses {
                if !satisfied(*clause, counted, request)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        QuorumExpr::Any(clauses) => {
            for clause in clauses {
                if satisfied(*clause, counted, request)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        QuorumExpr::AtLeast { count, .. } => {
            let mut holding = 0usize;
            for (approver, access) in counted {
                if holds(quorum, (*approver, access), request)? {
                    holding += 1;
                }
            }
            Ok(holding >= usize::from(count.get()))
        }
    }
}

/// Whether one counted approver satisfies some `AtLeast` clause of
/// `quorum`: holding its ability on the target and, when it separates
/// approvers from authors, known not to be one.
fn holds(
    quorum: QuorumExpr,
    (approver, access): (EntityId, &Access<'_>),
    request: &MergeRequest<'_>,
) -> Result<bool, Error> {
    match quorum {
        QuorumExpr::All(clauses) | QuorumExpr::Any(clauses) => {
            for clause in clauses {
                if holds(*clause, (approver, access), request)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        QuorumExpr::AtLeast {
            ability,
            distinct_from_authors,
            ..
        } => {
            let target = request.actor.branch();
            if distinct_from_authors {
                match request
                    .authors
                    .and_then(|authors| authors.excludes(approver))
                {
                    Some(true) => {}
                    Some(false) => return Ok(false),
                    None => return Err(Error::AuthorsUnknown { branch: target }),
                }
            }
            Ok(access.check_branch(ability, target).is_allowed())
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
    /// demands: whether every one is met now, and the approvers some
    /// clause counts. Judges only the approvals, never the merging actor's
    /// own rights, so a readiness report can show progress before anyone
    /// tries to land; unknown authors leave a separating clause unmet.
    pub fn quorum_progress(
        &self,
        facts: &dyn FactReader,
        request: &MergeRequest<'_>,
    ) -> Result<(bool, Vec<EntityId>), Error> {
        let counted = counted(self, facts, request)?;
        let mut met = true;
        for &(_, quorum) in request.quorum {
            met = met
                && match satisfied(quorum, &counted, request) {
                    Ok(satisfied) => satisfied,
                    Err(Error::AuthorsUnknown { .. }) => false,
                    Err(other) => return Err(other),
                };
        }
        Ok((met, answered(&counted, request)?))
    }
}
