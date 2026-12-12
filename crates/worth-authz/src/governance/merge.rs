//! Admitting a merge: the actor's rights on both branches, its reach over
//! every touched row, and the separation of merging from approving.

use std::collections::BTreeMap;
use std::fmt;

use worth_id::{BranchId, EntityId};

use super::branch::require_writes;
use super::{
    require_distinct_recorded_actor, AuthorSet, BranchAuthorization, BranchOperation,
    BranchProtection, QuorumExpr, RuleId,
};
use crate::facts::{Ability, AbilityId, FactReader, GrantTarget, Rights, RowRef};
use crate::rebac::{Access, Audience};
use crate::Error;

/// A merge of `source` into the actor audience's branch.
#[derive(Clone, Copy)]
pub struct MergeRequest<'a> {
    pub(super) actor: Audience,
    pub(super) source: BranchId,
    pub(super) source_facts: Option<&'a dyn FactReader>,
    pub(super) touched: &'a [RowRef],
    target_rights: Option<&'a BTreeMap<RowRef, Rights>>,
    protection: BranchProtection,
    source_protection: BranchProtection,
    required: Rights,
    approver: Option<EntityId>,
    pub(super) approvers: &'a [EntityId],
    pub(super) authors: Option<&'a AuthorSet>,
    pub(super) quorum: &'a [(RuleId, QuorumExpr)],
    resolving: &'a [(RowRef, AbilityId)],
}

impl fmt::Debug for MergeRequest<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MergeRequest")
            .field("actor", &self.actor)
            .field("source", &self.source)
            .field("touched", &self.touched)
            .field("protection", &self.protection)
            .field("source_protection", &self.source_protection)
            .field("required", &self.required)
            .field("approver", &self.approver)
            .field("approvers", &self.approvers)
            .field("authors", &self.authors)
            .field("quorum", &self.quorum)
            .field("resolving", &self.resolving)
            .finish_non_exhaustive()
    }
}

impl<'a> MergeRequest<'a> {
    /// `actor` merges `source` into `actor.branch()`, touching `touched`.
    /// Both branches are unprotected until [`protected_by`](Self::protected_by)
    /// and [`source_protected_by`](Self::source_protected_by).
    pub fn new(actor: Audience, source: BranchId, touched: &'a [RowRef]) -> Self {
        Self {
            actor,
            source,
            source_facts: None,
            touched,
            target_rights: None,
            protection: BranchProtection::open(),
            source_protection: BranchProtection::open(),
            required: Rights::NONE,
            approver: None,
            approvers: &[],
            authors: None,
            quorum: &[],
            resolving: &[],
        }
    }

    /// The combined requirements of every edit and link on each target
    /// row. An omitted or empty entry still requires write. Source reads
    /// and approvals always cover the entire touched set.
    #[must_use]
    pub fn target_rights(mut self, rights: &'a BTreeMap<RowRef, Rights>) -> Self {
        self.target_rights = Some(rights);
        self
    }

    /// The target branch's protection.
    #[must_use]
    pub fn protected_by(mut self, protection: BranchProtection) -> Self {
        self.protection = protection;
        self
    }

    /// The facts as the source branch holds them, which decide reading the
    /// touched rows there: its relations and fields may differ from the
    /// target's. Without them the source is judged on the target's facts,
    /// which is right only where facts do not differ by branch.
    #[must_use]
    pub fn source_facts(mut self, facts: &'a dyn FactReader) -> Self {
        self.source_facts = Some(facts);
        self
    }

    /// The source branch's protection.
    #[must_use]
    pub fn source_protected_by(mut self, protection: BranchProtection) -> Self {
        self.source_protection = protection;
        self
    }

    /// Rights the actor must also hold on the target branch, such as a
    /// domain ability ([`Ability::Custom`]) the application reserves for
    /// landing merges there.
    #[must_use]
    pub fn requiring(mut self, rights: Rights) -> Self {
        self.required = self.required.union(rights);
        self
    }

    #[must_use]
    pub fn approved_by(mut self, approver: EntityId) -> Self {
        self.approver = Some(approver);
        self
    }

    /// The principals whose recorded approvals of this exact plan stand
    /// behind the merge. Each counts toward a [quorum](Self::quorum) only
    /// while it is active, is not the merging actor, reads every touched
    /// row and holds the clause's ability on the target, decided now.
    #[must_use]
    pub fn approved_by_all(mut self, approvers: &'a [EntityId]) -> Self {
        self.approvers = approvers;
        self
    }

    /// Who authored what the merge carries; a clause separating approvers
    /// from authors refuses without it, as it does for [`AuthorSet::Unknown`].
    #[must_use]
    pub fn authored_by(mut self, authors: &'a AuthorSet) -> Self {
        self.authors = Some(authors);
        self
    }

    /// The quorum each approval rule the merge triggers demands; with none
    /// triggered, the merge needs no approval.
    #[must_use]
    pub fn quorum(mut self, rules: &'a [(RuleId, QuorumExpr)]) -> Self {
        self.quorum = rules;
        self
    }

    /// The rows whose escalated conflicts the merge resolves, each with the
    /// domain ability its resolution needs on the row.
    #[must_use]
    pub fn resolving(mut self, resolutions: &'a [(RowRef, AbilityId)]) -> Self {
        self.resolving = resolutions;
        self
    }
}

/// Admits merges under a [`BranchAuthorization`].
#[derive(Clone, Copy, Debug)]
pub struct RebacMergeGate<'a> {
    authorization: &'a BranchAuthorization,
}

impl<'a> RebacMergeGate<'a> {
    pub(crate) fn new(authorization: &'a BranchAuthorization) -> Self {
        Self { authorization }
    }

    /// Admits `request`, or refuses it naming the first unmet requirement:
    /// an active actor; a target that admits merges into it and a source that
    /// may merge into another branch; enter on the source branch, merge and
    /// every [required](MergeRequest::requiring) right on the target; read at
    /// the source and each touched row's required rights at the target
    /// (from its own grants); and, when the target demands it or
    /// an approver is named, an active approver other than the actor holding
    /// approve on the target and reading every touched row at the target
    /// and at the source.
    pub fn admit(
        &self,
        facts: &dyn FactReader,
        request: &MergeRequest<'_>,
    ) -> Result<MergeAdmission, Error> {
        let target = request.actor.branch();
        let at_target = self.authorization.active_access(facts, request.actor)?;
        (request.protection).require(BranchOperation::MergeInto, target)?;
        (request.source_protection).require(BranchOperation::MergeAsSource, request.source)?;
        self.authorization.authorize_source_read(
            request.source_facts.unwrap_or(facts),
            request.actor.on_branch(request.source),
            request.touched,
        )?;
        require_on_branch(&at_target, Ability::Merge, target)?;
        for ability in request.required.iter() {
            require_on_branch(&at_target, ability, target)?;
        }
        require_writes(
            &at_target,
            request.touched.iter().flat_map(|&row| {
                let rights = request.target_rights.and_then(|m| m.get(&row).copied());
                let needed = rights
                    .filter(|rights| !rights.is_empty())
                    .unwrap_or(Rights::NONE.with(Ability::Write));
                needed.iter().map(move |ability| (row, ability))
            }),
        )?;
        require_resolutions(&at_target, request.resolving)?;
        let approver = self.approval(facts, request)?;
        let approvers = self.authorization.require_quorum(facts, request)?;
        Ok(MergeAdmission {
            actor: request.actor.principal(),
            approver,
            approvers,
            source: request.source,
            target,
            touched: request.touched.len(),
        })
    }

    /// The approver standing behind the merge, when one is required or named.
    fn approval(
        &self,
        facts: &dyn FactReader,
        request: &MergeRequest<'_>,
    ) -> Result<Option<EntityId>, Error> {
        let target = request.actor.branch();
        let Some(approver) = request.approver else {
            if request.protection.requires_distinct_approver() {
                return Err(Error::ApproverRequired { branch: target });
            }
            return Ok(None);
        };
        require_distinct_recorded_actor(approver, Some(request.actor.principal()))?;
        let audience = Audience::new(approver, target, request.actor.at());
        // Decided again as the merge lands: approve on the target and read
        // of every touched row at the target and at the source.
        let source = (request.source, request.source_facts.unwrap_or(facts));
        self.authorization
            .authorize_approval(facts, audience, source, request.touched)?;
        Ok(Some(approver))
    }
}

pub(crate) fn require_on_branch(
    access: &Access<'_>,
    ability: Ability,
    branch: BranchId,
) -> Result<(), Error> {
    if access.check_branch(ability, branch).is_allowed() {
        return Ok(());
    }
    Err(Error::MissingRight {
        principal: access.audience().principal(),
        ability,
        target: GrantTarget::Branch(branch),
    })
}

/// A merge the gate admitted. It records the decision; it carries no
/// authority to move a branch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MergeAdmission {
    actor: EntityId,
    approver: Option<EntityId>,
    approvers: Vec<EntityId>,
    source: BranchId,
    target: BranchId,
    touched: usize,
}

impl MergeAdmission {
    pub fn actor(&self) -> EntityId {
        self.actor
    }

    pub fn approver(&self) -> Option<EntityId> {
        self.approver
    }

    /// Every recorded approver whose approval counted, in the order named.
    pub fn approvers(&self) -> &[EntityId] {
        &self.approvers
    }

    pub fn source(&self) -> BranchId {
        self.source
    }

    pub fn target(&self) -> BranchId {
        self.target
    }

    pub fn touched(&self) -> usize {
        self.touched
    }
}

/// Refuses unless the actor holds each resolution's domain ability on the
/// row it resolves, from the row's own grants.
fn require_resolutions(actor: &Access<'_>, resolving: &[(RowRef, AbilityId)]) -> Result<(), Error> {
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
