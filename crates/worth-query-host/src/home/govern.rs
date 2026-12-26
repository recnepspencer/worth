//! Atomic governance: one home-plane transaction that changes principals,
//! memberships, grants, author links, approval groups, durable keyed
//! records and spent nonces together, deciding on standing read through
//! its own read set. A commit that moved a row it read runs it again on the
//! new rows, so no process lock is needed to read standing and write on it:
//! a front door acting for a steward checks the steward's right in the
//! same attempt ([`GovernanceTx::require_branch_right`]), so a revocation
//! landing before the commit refuses it, and two stewards each adding an
//! approval group both land.

use std::marker::PhantomData;
use std::num::NonZeroU8;

use worth_authz::{Ability, BranchProtection, Grant, GrantTarget, PrincipalStatus, PurposeId};
use worth_home::{CommitOutcome, HomeRecords};
use worth_id::{BranchId, EntityId};
use worth_query_decl::{Declares, Record, RowScope, WorthRecord};
use worth_relational::{ConflictReason, Tx};
use worth_value::{Timestamp, Value};

use super::{read_keyed, write_keyed, Core, Home, PrincipalId};
use crate::lifecycle::FrontDoorOp;
use crate::schema::HomeLayout;
use crate::Error;

/// How many times an action or a governance change runs before it gives up
/// on a contended head.
pub(crate) const ATTEMPTS: u8 = 8;

/// Whether a refused commit lost the branch to another commit, so the
/// write may run again on the new head.
pub(crate) fn lost_race(error: &worth_relational::Error) -> bool {
    matches!(
        error,
        worth_relational::Error::HeadMoved { .. }
            | worth_relational::Error::Conflict(
                ConflictReason::ReadSetChanged
                    | ConflictReason::WriteWrite
                    | ConflictReason::Rewound
            )
    )
}

/// A branch whose protection is not open, as governance answers for it
/// whoever may enter it: its name, if it has one, its enforced protection
/// and its approval group thresholds in group order.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProtectedBranch {
    pub branch: BranchId,
    pub name: Option<String>,
    pub protection: BranchProtection,
    pub approval_groups: Vec<(EntityId, NonZeroU8)>,
}

/// One attempt on the home's owner authority. [`Home::govern_read`]
/// exposes only the read methods. Enumerations read the opening root,
/// ignoring this attempt's writes unless a method says otherwise.
pub struct GovernanceTx<'a, P, const WRITE: bool = true> {
    pub(super) tx: &'a mut Tx,
    core: &'a Core,
    program: PhantomData<fn() -> P>,
}

impl<P> Home<P> {
    /// Reads one governance snapshot exactly once, without a commit or WAL
    /// write. Use [`Self::govern`] for decisions that must still hold at publication.
    ///
    /// ```compile_fail,E0599
    /// use worth_query_host::{Error, Home};
    /// fn change<P>(home: &Home<P>) -> Result<(), Error> {
    ///     home.govern_read(|g| {
    ///         g.set_principal(b"reader", true)?;
    ///         Ok(())
    ///     })
    /// }
    /// ```
    pub fn govern_read<R, E: From<Error>>(
        &self,
        read: impl FnOnce(&mut GovernanceTx<'_, P, false>) -> Result<R, E>,
    ) -> Result<R, E> {
        let mut tx = self.core.open_home_tx(FrontDoorOp::Governance)?;
        read(&mut GovernanceTx {
            tx: &mut tx,
            core: &self.core,
            program: PhantomData,
        })
    }

    /// Runs `write` as one governance transaction on the home's owner
    /// authority: all of it lands or none does. Reads join its read set,
    /// so a commit that moves one runs `write` again on the new rows;
    /// [`Error::Contended`] after repeated losses.
    pub fn govern<R, E: From<Error>>(
        &self,
        write: impl FnMut(&mut GovernanceTx<'_, P>) -> Result<R, E>,
    ) -> Result<R, E> {
        self.govern_with_receipt(write).map(|(answer, _)| answer)
    }

    /// As [`Self::govern`], returning the durable publication receipt.
    pub fn govern_with_receipt<R, E: From<Error>>(
        &self,
        write: impl FnMut(&mut GovernanceTx<'_, P>) -> Result<R, E>,
    ) -> Result<(R, worth_home::Receipt), E> {
        transact(&self.core, write)
    }
}

/// [`Home::govern`]'s loop, shared with each single governance change.
pub(super) fn transact<P, R, E: From<Error>>(
    core: &Core,
    mut write: impl FnMut(&mut GovernanceTx<'_, P>) -> Result<R, E>,
) -> Result<(R, worth_home::Receipt), E> {
    for _ in 0..ATTEMPTS {
        let mut tx = core.open_home_tx(FrontDoorOp::Governance)?;
        let program = PhantomData;
        let answer = write(&mut GovernanceTx {
            tx: &mut tx,
            core,
            program,
        })?;
        let outcome = core.rel.commit(tx);
        if let CommitOutcome::ProvenNoEffect(error) = &outcome
            && lost_race(error)
        {
            continue;
        }
        return Ok((answer, outcome.into_result().map_err(Error::from)?));
    }
    Err(Error::Contended { attempts: ATTEMPTS }.into())
}

impl<P, const WRITE: bool> GovernanceTx<'_, P, WRITE> {
    /// Fence an external worker's right to read its live dispatch on the
    /// original line, including branch deletion and rewind.
    /// Returns the claim generation tracked through this commit.
    pub fn require_current_effect(
        &mut self,
        effect: u64,
        origin: BranchId,
        agent: PrincipalId,
        purpose: PurposeId,
    ) -> Result<u64, Error> {
        Ok(self
            .tx
            .require_effect_access(effect, origin, agent, Some(purpose), self.now()?)?)
    }

    /// The home's clock, read afresh; rely on it only through
    /// [`Self::require_before`].
    pub fn now(&self) -> Result<Timestamp, Error> {
        self.core.now()
    }

    /// Refuses with [`Error::LeaseChanged`] once `deadline` has passed, now
    /// and again when the commit seals.
    pub fn require_before(&mut self, deadline: Timestamp) -> Result<(), Error> {
        if deadline.is_expired_at(self.now()?) {
            return Err(Error::LeaseChanged);
        }
        self.tx.require_before(deadline);
        Ok(())
    }

    /// The principal `key` names; the same key always names the same one.
    pub fn principal_id(&self, key: &[u8]) -> PrincipalId {
        self.core.lowered.schema.principal_named(key)
    }

    /// `principal`'s standing as committed when this attempt began, never
    /// as its own writes leave it.
    pub fn principal_status(&mut self, principal: PrincipalId) -> Result<PrincipalStatus, Error> {
        Ok(self.tx.principal_status(principal)?)
    }

    /// Refuses unless `principal` is active, as [`Self::principal_status`]
    /// reads it.
    pub fn require_principal_active(&mut self, principal: PrincipalId) -> Result<(), Error> {
        Ok(self.tx.require_principal_active(principal)?)
    }

    /// Every installed grant on this target in grant-id order, including
    /// grants outside their validity windows.
    pub fn list_grants(&mut self, target: GrantTarget) -> Result<Vec<Grant>, Error> {
        Ok(self.tx.list_grants(target)?)
    }

    /// Transitive groups in ascending order, excluding the principal even on a cycle.
    pub fn principal_groups(&mut self, principal: PrincipalId) -> Result<Vec<PrincipalId>, Error> {
        Ok(self.tx.principal_groups(principal)?)
    }

    /// Direct grants on all targets, including inherited branch grants,
    /// in (target, id) order, whether or not they stand.
    pub fn grants_held_by(&mut self, principal: PrincipalId) -> Result<Vec<Grant>, Error> {
        Ok(self.tx.grants_held_by(principal)?)
    }

    /// Installed grants held by this principal or any transitive group,
    /// in (target, id) order, whether or not they stand.
    pub fn grants_reaching(&mut self, principal: PrincipalId) -> Result<Vec<Grant>, Error> {
        Ok(self.tx.grants_reaching(principal)?)
    }

    /// All other identities linked to this author, transitively, in id order.
    pub fn linked_principals(&mut self, principal: PrincipalId) -> Result<Vec<PrincipalId>, Error> {
        Ok(self.tx.linked_principals(principal)?)
    }

    /// Whether the branch is a feature fork, fenced against deletion.
    pub fn is_feature(&mut self, branch: BranchId) -> Result<bool, Error> {
        Ok(self.tx.is_feature(branch)?)
    }

    /// The branch's enforced protection.
    pub fn protection(&mut self, branch: BranchId) -> Result<BranchProtection, Error> {
        Ok(self.tx.protection(branch)?)
    }

    /// Refuses unless grant `grant` on `target`, held by `subject`, stands
    /// for `purpose` as committed when this attempt began, and again if it
    /// lapses before the commit seals. A change that lands after the attempt
    /// began reruns it.
    pub fn require_grant_stands(
        &mut self,
        subject: PrincipalId,
        target: GrantTarget,
        grant: EntityId,
        purpose: Option<PurposeId>,
    ) -> Result<(), Error> {
        let now = self.now()?;
        Ok(self
            .tx
            .require_grant_stands((target, grant), subject, now, purpose)?)
    }

    /// Refuses unless `principal` holds `ability` on `branch` itself, as
    /// committed when this attempt began: an active principal, through its
    /// own grants or its groups', within their windows. The facts join the
    /// read set and the commit is fenced to the next grant boundary, so a
    /// revocation, suspension or lapse landing before the commit seals
    /// runs the attempt again, which refuses.
    pub fn require_branch_right(
        &mut self,
        principal: PrincipalId,
        branch: BranchId,
        ability: Ability,
    ) -> Result<(), Error> {
        let at = self.now()?;
        Ok(self
            .tx
            .require_branch_ability((principal, at), branch, ability)?)
    }

    /// `branch`'s approval group thresholds as this attempt leaves them,
    /// in group order.
    pub fn approval_groups(
        &mut self,
        branch: BranchId,
    ) -> Result<Vec<(EntityId, NonZeroU8)>, Error> {
        Ok(self.tx.approval_groups(branch)?)
    }

    /// Every branch whose protection is not open, in branch order, with
    /// its name, protection and approval groups, for `steward`: refused
    /// unless it holds [`Ability::Protect`] on `MAIN`, the right that
    /// governs the home, checked in this attempt. It lists each such
    /// branch whether or not `steward` may enter it, read through this
    /// attempt's read set, so a protection, name or group change landing
    /// meanwhile runs it again.
    pub fn protected_branches(
        &mut self,
        steward: PrincipalId,
    ) -> Result<Vec<ProtectedBranch>, Error> {
        self.require_branch_right(steward, worth_relational::MAIN, Ability::Protect)?;
        let mut answer = Vec::new();
        for held in self.tx.protected_branches()? {
            answer.push(ProtectedBranch {
                branch: held.branch,
                name: HomeRecords::name_in(self.tx, held.branch)?,
                protection: held.protection,
                approval_groups: held.approval_groups,
            });
        }
        Ok(answer)
    }

    /// Durable keyed record `R` under `key`, as this attempt leaves it.
    pub fn record<R: WorthRecord>(&mut self, key: &[Value]) -> Result<Option<R>, Error>
    where
        P: Declares<Record, R>,
    {
        let home = self.durable(R::ROW_NAME)?;
        let row = read_keyed(self.tx, &home, key)?;
        Ok(row
            .map(|row| R::from_slots(&home.decode(&row)))
            .transpose()?)
    }

    /// Whether `digest` is spent in nonce space `space`, as this attempt
    /// leaves it.
    pub fn nonce_spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        Ok(self.tx.program_nonce_spent(space, digest)?)
    }

    pub(super) fn durable(&self, name: &'static str) -> Result<HomeLayout, Error> {
        let home = self.core.lowered.home(name)?;
        if home.scope != RowScope::Home {
            return Err(Error::unsupported(name, "a volatile row is never governed"));
        }
        Ok(home.clone())
    }
}

impl<P> GovernanceTx<'_, P> {
    /// Registers the principal `key` names, active or deactivated.
    pub fn set_principal(&mut self, key: &[u8], active: bool) -> Result<PrincipalId, Error> {
        let principal = self.principal_id(key);
        self.tx.set_principal(principal, active)?;
        Ok(principal)
    }

    pub fn add_member(&mut self, member: PrincipalId, group: PrincipalId) -> Result<(), Error> {
        Ok(self.tx.add_member(member, group)?)
    }

    pub fn remove_member(&mut self, member: PrincipalId, group: PrincipalId) -> Result<(), Error> {
        Ok(self.tx.remove_member(member, group)?)
    }

    pub fn grant(&mut self, grant: &Grant) -> Result<(), Error> {
        Ok(self.tx.grant(grant)?)
    }

    pub fn revoke(&mut self, target: GrantTarget, grant: EntityId) -> Result<(), Error> {
        Ok(self.tx.revoke(target, grant)?)
    }

    /// The permanent attestation that two registered principals share
    /// authorship ([`Governance::link_principals`](crate::Governance::link_principals)).
    pub fn link_principals(&mut self, a: PrincipalId, b: PrincipalId) -> Result<(), Error> {
        Ok(self.tx.link_principals(a, b)?)
    }

    /// Requires `threshold` approvers from `group` for a `BranchGroups`
    /// quorum on `branch`, replacing only that group's threshold: every
    /// other group stays, and a racing change to the branch's groups runs
    /// this attempt again on its result.
    pub fn add_approval_group(
        &mut self,
        branch: BranchId,
        group: EntityId,
        threshold: NonZeroU8,
    ) -> Result<(), Error> {
        Ok(self.tx.set_approval_group(branch, group, Some(threshold))?)
    }

    /// Drops `group` from `branch`'s approval groups, keeping the rest; a
    /// branch left with none leaves its group quorum unmet.
    pub fn remove_approval_group(
        &mut self,
        branch: BranchId,
        group: EntityId,
    ) -> Result<(), Error> {
        Ok(self.tx.set_approval_group(branch, group, None)?)
    }

    /// Writes durable keyed record `record`, replacing the one under its key.
    pub fn put_record<R: WorthRecord>(&mut self, record: R) -> Result<(), Error>
    where
        P: Declares<Record, R>,
    {
        let home = self.durable(R::ROW_NAME)?;
        let slots = record.into_slots()?;
        let key = home.key_of(&slots)?;
        write_keyed(self.tx, &home, &key, Some(home.encode(slots)?))
    }

    /// Deletes the durable keyed record of `R` under `key`.
    pub fn delete_record<R: WorthRecord>(&mut self, key: &[Value]) -> Result<(), Error>
    where
        P: Declares<Record, R>,
    {
        let home = self.durable(R::ROW_NAME)?;
        write_keyed(self.tx, &home, key, None)
    }

    /// Spends `digest` in nonce space `space`; `false` when already spent.
    pub fn spend_nonce(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        Ok(self.tx.spend_program_nonce(space, digest)?)
    }
}
