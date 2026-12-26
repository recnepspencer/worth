//! One authorization policy for every branch operation.

use worth_id::{BranchId, EntityId, ScopeKey};

use super::merge::require_on_branch;
use super::{BranchOperation, BranchProtection, QuorumExpr, RebacMergeGate, RuleId};
use crate::facts::{Ability, FactReader, Rights, RowRef};
use crate::rebac::{Access, Audience, Authorizer, RebacPolicy};
use crate::Error;

/// How every branch operation is authorized: reads, direct writes, merges and
/// approvals all derive their rights from relationship-based grants under one
/// policy, and branch protection adds what rights alone cannot express.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BranchAuthorization {
    policy: RebacPolicy,
}

impl BranchAuthorization {
    /// Authorizes every branch operation from grants under `policy`.
    pub fn all_from(policy: RebacPolicy) -> Self {
        Self { policy }
    }

    pub fn policy(&self) -> &RebacPolicy {
        &self.policy
    }

    /// Admits a direct write by `request`'s actor to its rows, or refuses it:
    /// commit on the branch itself, write on every row it changes, and on
    /// every row it only links to the ability the linking relation names,
    /// which only the rows' own grants give.
    pub fn authorize_write(
        &self,
        facts: &dyn FactReader,
        request: &WriteRequest<'_>,
    ) -> Result<WriteAdmission, Error> {
        let actor = self.active_access(facts, request.actor)?;
        let branch = request.actor.branch();
        (request.protection).require(BranchOperation::DirectWrite, branch)?;
        Self::proposal_rights(&actor, request)?;
        Ok(WriteAdmission {
            actor: request.actor.principal(),
            branch,
            rows: request.rows.len().saturating_add(request.linked.len()),
        })
    }

    /// Check the rights to propose these edits, even on a protected branch.
    /// This does not issue a write admission.
    pub fn check_proposal(
        &self,
        facts: &dyn FactReader,
        request: &WriteRequest<'_>,
    ) -> Result<(), Error> {
        Self::proposal_rights(&self.active_access(facts, request.actor)?, request)
    }

    fn proposal_rights(actor: &Access<'_>, request: &WriteRequest<'_>) -> Result<(), Error> {
        require_on_branch(actor, Ability::Commit, request.actor.branch())?;
        require_on_rows(actor, Ability::Write, request.rows)?;
        require_writes(actor, request.linked.iter().copied())
    }

    /// Admits `probe`'s actor writing a row it has yet to name into the
    /// probe's scope, or refuses it: commit on the branch under the probe's
    /// protection, and write on the scope as a row holding no grant, edge
    /// or path of its own would have it ([`Access::check_scope`]). A probe
    /// names no row, so a writer refused here learns nothing of what the
    /// scope holds; the row it then writes is judged in full as its commit
    /// seals.
    pub fn authorize_scope_write(
        &self,
        facts: &dyn FactReader,
        probe: &ScopeWriteProbe,
    ) -> Result<(), Error> {
        let ScopeWriteProbe {
            actor,
            protection,
            scope,
        } = *probe;
        let access = self.active_access(facts, actor)?;
        let branch = actor.branch();
        protection.require(BranchOperation::DirectWrite, branch)?;
        require_on_branch(&access, Ability::Commit, branch)?;
        if access.check_scope(Ability::Write, scope).is_allowed() {
            return Ok(());
        }
        Err(Error::RowsOutOfReach {
            ability: Ability::Write,
            branch,
            unreachable: 1,
        })
    }

    /// Admits `reader` taking `rows` out of its branch into another, as a
    /// merge or a replay does, or refuses it: enter on the branch and read
    /// on every row, decided on `facts` as that branch holds them.
    pub fn authorize_source_read(
        &self,
        facts: &dyn FactReader,
        reader: Audience,
        rows: &[RowRef],
    ) -> Result<(), Error> {
        self.read_access(facts, reader, rows).map(drop)
    }

    fn read_access<'a>(
        &'a self,
        facts: &'a dyn FactReader,
        reader: Audience,
        rows: &[RowRef],
    ) -> Result<Access<'a>, Error> {
        let access = self.active_access(facts, reader)?;
        require_on_branch(&access, Ability::Enter, reader.branch())?;
        require_on_rows(&access, Ability::Read, rows)?;
        Ok(access)
    }

    /// Recording requires subject access and one clause's branch ability.
    /// Author separation is evaluated when the approval is counted.
    pub fn authorize_action_approval(
        &self,
        facts: &dyn FactReader,
        actor: Audience,
        row: RowRef,
        (rule, quorum): (RuleId, QuorumExpr),
    ) -> Result<(), Error> {
        let access = self.read_access(facts, actor, &[row])?;
        let branch = actor.branch();
        if access
            .rights_on_branch(branch)
            .intersect(quorum.abilities())
            .is_empty()
        {
            return Err(Error::QuorumUnmet { branch, rule });
        }
        Ok(())
    }

    /// Admits `approver` recording an approval of a merge from `source`
    /// into its audience's branch touching `rows`, or refuses it: an active
    /// principal holding approve on the branch and read on every touched
    /// row there, and taking the rows out of the source as a merge does —
    /// enter on it and read of every row, decided on `source`'s facts — so
    /// no approval stands behind a change its approver cannot see.
    pub fn authorize_approval(
        &self,
        facts: &dyn FactReader,
        approver: Audience,
        (source, source_facts): (BranchId, &dyn FactReader),
        rows: &[RowRef],
    ) -> Result<(), Error> {
        let access = self.active_access(facts, approver)?;
        require_on_branch(&access, Ability::Approve, approver.branch())?;
        require_on_rows(&access, Ability::Read, rows)?;
        self.authorize_source_read(source_facts, approver.on_branch(source), rows)
    }

    /// The gate that admits merges under this policy.
    pub fn merge_gate(&self) -> RebacMergeGate<'_> {
        RebacMergeGate::new(self)
    }

    /// `audience`'s access, refused if its principal is inactive.
    pub(crate) fn active_access<'a>(
        &'a self,
        facts: &'a dyn FactReader,
        audience: Audience,
    ) -> Result<Access<'a>, Error> {
        let access = Authorizer::new(facts, &self.policy)
            .access(audience)?
            .acting();
        if !access.is_active() {
            return Err(Error::PrincipalInactive {
                principal: audience.principal(),
            });
        }
        Ok(access)
    }
}

/// Ordinary writes and relation targets are independent requirements:
/// editing a linked row in the same change must satisfy both.
pub(super) fn require_writes(
    access: &Access<'_>,
    rows: impl Iterator<Item = (RowRef, Ability)>,
) -> Result<(), Error> {
    let mut denied = std::collections::BTreeMap::new();
    for (row, ability) in rows {
        if !access.allows(row, Rights::NONE.with(ability))? {
            *denied.entry(ability).or_insert(0) += 1;
        }
    }
    if let Some((ability, unreachable)) = denied.into_iter().next() {
        return Err(Error::RowsOutOfReach {
            ability,
            branch: access.audience().branch(),
            unreachable,
        });
    }
    Ok(())
}

/// Refuses unless `access` holds `ability` on every one of `rows`, counting
/// the rows out of reach.
pub(crate) fn require_on_rows(
    access: &Access<'_>,
    ability: Ability,
    rows: &[RowRef],
) -> Result<(), Error> {
    let needed = Rights::NONE.with(ability);
    let mut unreachable = 0;
    for &row in rows {
        if !access.allows(row, needed)? {
            unreachable += 1;
        }
    }
    if unreachable > 0 {
        return Err(Error::RowsOutOfReach {
            ability,
            branch: access.audience().branch(),
            unreachable,
        });
    }
    Ok(())
}

/// A direct write: who writes, to which branch (the audience's) at which
/// instant, under which protection, changing which rows, and which rows it
/// only links to, each with the ability its linking relation names.
#[derive(Clone, Copy, Debug)]
pub struct WriteRequest<'a> {
    actor: Audience,
    protection: BranchProtection,
    rows: &'a [RowRef],
    linked: &'a [(RowRef, Ability)],
}

impl<'a> WriteRequest<'a> {
    pub fn new(actor: Audience, protection: BranchProtection, rows: &'a [RowRef]) -> Self {
        Self {
            actor,
            protection,
            rows,
            linked: &[],
        }
    }

    /// The write also links to `linked` rows: each needs the ability
    /// paired with it there instead of write.
    #[must_use]
    pub fn linking(self, linked: &'a [(RowRef, Ability)]) -> Self {
        Self { linked, ..self }
    }
}

/// A write into a scope before the row it writes has an identity the
/// decision may read: who writes, under which protection, into which
/// scope. It holds no row, so a decision on it cannot depend on, or
/// disclose, any fact of a row whose identity the writer chose or guessed.
#[derive(Clone, Copy, Debug)]
pub struct ScopeWriteProbe {
    actor: Audience,
    protection: BranchProtection,
    scope: ScopeKey,
}

impl ScopeWriteProbe {
    pub fn new(actor: Audience, protection: BranchProtection, scope: ScopeKey) -> Self {
        Self {
            actor,
            protection,
            scope,
        }
    }
}

/// A direct write the policy admitted. It records the decision; it carries no
/// authority to write.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct WriteAdmission {
    actor: EntityId,
    branch: BranchId,
    rows: usize,
}

impl WriteAdmission {
    pub fn actor(&self) -> EntityId {
        self.actor
    }

    pub fn branch(&self) -> BranchId {
        self.branch
    }

    pub fn rows(&self) -> usize {
        self.rows
    }
}
