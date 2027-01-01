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
use std::sync::Arc;

use worth_authz::{Ability, BranchProtection, Grant, GrantTarget, PrincipalStatus};
use worth_home::CommitOutcome;
use worth_id::{BranchId, EntityId};
use worth_query_decl::lowering::{
    Declares, GovernanceWritten, Permanent, Record, RecordWriter, WorthRecord,
};
use worth_relational::{Tx, DEFAULT_RACE_RETRY_LIMIT};
use worth_value::Timestamp;

use super::{durable_layout, read_keyed, write_keyed, Core, Home};
use crate::Error;
use worth_query_settle::HomeLayout;

/// One attempt on the home's owner authority. [`Home::govern_read`]
/// exposes only the read methods. Enumerations read the opening root,
/// ignoring this attempt's writes unless a method says otherwise.
pub struct GovernanceTx<'a, P, const WRITE: bool = true> {
    pub(crate) tx: &'a mut Tx,
    pub(crate) core: &'a Arc<Core>,
    program: PhantomData<fn() -> P>,
}

impl<P: worth_query_decl::WorthProgram> Home<P> {
    /// Reads one governance snapshot exactly once, without a commit or WAL
    /// write. Use [`Self::govern`] for decisions that must still hold at publication.
    ///
    /// ```compile_fail,E0599
    /// use worth_query_host::{Error, Home};
    /// fn change<P: worth_query_decl::WorthProgram>(home: &Home<P>) -> Result<(), Error> {
    ///     home.govern_read(|g| {
    ///         g.set_principal(b"reader", true)?;
    ///         Ok(())
    ///     })
    /// }
    /// ```
    #[inline]
    pub fn govern_read<R, E: From<Error>>(
        &self,
        read: impl FnOnce(&mut GovernanceTx<'_, P, false>) -> Result<R, E>,
    ) -> Result<R, E> {
        let mut tx = self.core.open_home_tx()?;
        read(&mut GovernanceTx {
            tx: &mut tx,
            core: &self.core,
            program: PhantomData,
        })
    }

    /// Runs `write` as one governance transaction on the home's owner
    /// authority: all of it lands or none does. Reads join its read set,
    /// so a commit that moves one runs `write` again on the new rows;
    /// contended after repeated losses (`RefusalKind::Contended`).
    /// Returns the answer and its durable publication receipt.
    #[inline]
    pub fn govern<R, E: From<Error>>(
        &self,
        write: impl FnMut(&mut GovernanceTx<'_, P>) -> Result<R, E>,
    ) -> Result<(R, worth_home::Receipt), E> {
        transact(&self.core, write)
    }
}

/// [`Home::govern`]'s loop, shared with each single governance change.
pub(super) fn transact<P, R, E: From<Error>>(
    core: &Arc<Core>,
    mut write: impl FnMut(&mut GovernanceTx<'_, P>) -> Result<R, E>,
) -> Result<(R, worth_home::Receipt), E> {
    for _ in 0..DEFAULT_RACE_RETRY_LIMIT {
        let mut tx = core.open_home_tx()?;
        let program = PhantomData;
        let answer = write(&mut GovernanceTx {
            tx: &mut tx,
            core,
            program,
        })?;
        let outcome = core.rel.commit(tx);
        if let CommitOutcome::ProvenNoEffect(error) = &outcome
            && error.is_lost_race()
        {
            continue;
        }
        return Ok((answer, outcome.into_result().map_err(Error::from)?));
    }
    Err(
        worth_query_runtime::error_from_inner(worth_query_runtime::ErrorInner::Contended {
            attempts: DEFAULT_RACE_RETRY_LIMIT,
        })
        .into(),
    )
}

impl<P, const WRITE: bool> GovernanceTx<'_, P, WRITE> {
    /// The home's clock, read afresh; rely on it only through
    /// [`Self::require`] (`Precondition::Before`).
    pub fn now(&self) -> Result<Timestamp, Error> {
        self.core.now()
    }

    /// Enforce a governance precondition (`Before`, `PrincipalActive`, or
    /// `GrantStands`), fenced to commit publication.
    pub fn require(&mut self, check: super::Precondition) -> Result<(), Error> {
        match check {
            super::Precondition::Before(deadline) => {
                if deadline.is_expired_at(self.now()?) {
                    return Err(Error::lease_changed());
                }
                self.tx.require_before(deadline);
                Ok(())
            }
            super::Precondition::PrincipalActive(principal) => {
                Ok(self.tx.require_principal_active(principal)?)
            }
            super::Precondition::GrantStands {
                subject,
                target,
                grant,
                purpose,
            } => {
                let now = self.now()?;
                Ok(self
                    .tx
                    .require_grant_stands((target, grant), subject, now, purpose)?)
            }
            crate::Precondition::Stamp { .. } => Err(Error::unsupported(
                "governance",
                "stamp preconditions belong to branch Draft or RefTransaction",
            )),
        }
    }

    /// The principal `key` names; the same key always names the same one.
    pub fn principal_id(&self, key: &[u8]) -> EntityId {
        self.core.lowered.schema().principal_named(key)
    }

    /// `principal`'s standing as committed when this attempt began, never
    /// as its own writes leave it.
    pub fn principal_status(&mut self, principal: EntityId) -> Result<PrincipalStatus, Error> {
        Ok(self.tx.principal_status(principal)?)
    }

    /// The branch's enforced protection.
    pub fn protection(&mut self, branch: BranchId) -> Result<BranchProtection, Error> {
        Ok(self.tx.protection(branch)?)
    }

    /// Refuses unless `principal` holds `ability` on `branch`, fenced to the next grant boundary.
    pub fn require_branch_right(
        &mut self,
        principal: EntityId,
        branch: BranchId,
        ability: Ability,
    ) -> Result<(), Error> {
        let at = self.now()?;
        Ok(self
            .tx
            .require_branch_ability((principal, at), branch, ability)?)
    }

    /// `branch`'s approval group thresholds in group order.
    pub fn approval_groups(
        &mut self,
        branch: BranchId,
    ) -> Result<Vec<(EntityId, NonZeroU8)>, Error> {
        Ok(self.tx.approval_groups(branch)?)
    }

    /// Durable keyed record `R` under `key`, as this attempt leaves it.
    pub fn record<R: WorthRecord>(&mut self, key: &R::Key) -> Result<Option<R>, Error>
    where
        P: Declares<Record, R>,
    {
        let encoded = R::encode_record_key(key)?;
        let home = self.durable(R::ROW_NAME)?;
        let now = self.now()?;
        let row = read_keyed(self.tx, &home, &encoded, now)?;
        Ok(row
            .map(|row| R::from_slots(&home.decode(&row)))
            .transpose()?)
    }

    pub(super) fn durable(&self, name: &'static str) -> Result<HomeLayout, Error> {
        Ok(durable_layout(self.core, name)?.clone())
    }
}

impl<P: worth_query_decl::WorthProgram> GovernanceTx<'_, P> {
    /// Registers the principal `key` names, active or deactivated.
    pub fn set_principal(&mut self, key: &[u8], active: bool) -> Result<EntityId, Error> {
        let principal = self.principal_id(key);
        self.tx.set_principal(principal, active)?;
        Ok(principal)
    }

    /// Adds (`member_of = true`) or removes (`member_of = false`) `member` in `group`.
    pub fn set_member(
        &mut self,
        member: EntityId,
        group: EntityId,
        member_of: bool,
    ) -> Result<(), Error> {
        if member_of {
            Ok(self.tx.add_member(member, group)?)
        } else {
            Ok(self.tx.remove_member(member, group)?)
        }
    }

    pub fn grant(&mut self, grant: &Grant) -> Result<(), Error> {
        Ok(self.tx.grant(grant)?)
    }

    pub fn revoke(&mut self, target: GrantTarget, grant: EntityId) -> Result<(), Error> {
        Ok(self.tx.revoke(target, grant)?)
    }

    /// Sets (`Some(threshold)`) or removes (`None`) `group`'s approval threshold
    /// on `branch`, keeping every other group's threshold intact.
    pub fn set_approval_group(
        &mut self,
        branch: BranchId,
        group: EntityId,
        threshold: Option<NonZeroU8>,
    ) -> Result<(), Error> {
        Ok(self.tx.set_approval_group(branch, group, threshold)?)
    }

    /// Writes permanent durable governed keyed record `record`, replacing the
    /// one under its key. Refuses action-written records.
    pub fn put_record<R: WorthRecord<Expiry = Permanent, Writer = GovernanceWritten>>(
        &mut self,
        record: R,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
    {
        if !worth_query_runtime::admit_record_writer(
            true,
            R::RECORD.writer() == RecordWriter::Governance,
        ) {
            return Err(Error::unsupported(
                R::ROW_NAME,
                "action-written records cannot be written from Home::govern; declare `#[worth(governed)]` or write through an action",
            ));
        }
        let home = self.durable(R::ROW_NAME)?;
        let (key, row) = home.keyed(record.into_slots()?)?;
        write_keyed(self.tx, &home, &key, Some(row))
    }

    /// Deletes the durable governed keyed record of `R` under `key`.
    pub fn delete_record<R: WorthRecord<Writer = GovernanceWritten>>(
        &mut self,
        key: &R::Key,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
    {
        if !worth_query_runtime::admit_record_writer(
            true,
            R::RECORD.writer() == RecordWriter::Governance,
        ) {
            return Err(Error::unsupported(
                R::ROW_NAME,
                "action-written records cannot be deleted from Home::govern; declare `#[worth(governed)]` or write through an action",
            ));
        }
        let encoded = R::encode_record_key(key)?;
        let home = self.durable(R::ROW_NAME)?;
        write_keyed(self.tx, &home, &encoded, None)
    }
}

/// A named grant set, generated by `#[role]` for programs containing its rows.
// v2-guard: law-trait
pub trait Role<P: worth_query_decl::WorthProgram> {
    const NAME: &'static str;
    fn grants(
        &self,
        enroll: impl FnMut(
            &'static str,
            GrantTarget,
            worth_query_decl::Rights,
            bool,
        ) -> Result<(), Error>,
    ) -> Result<(), Error>;
}

impl<P: worth_query_decl::WorthProgram> Home<P> {
    /// Register a principal and every grant of its role in one governance commit.
    pub fn enroll<R: Role<P>>(
        &self,
        subject: impl AsRef<[u8]>,
        role: R,
    ) -> Result<EntityId, Error> {
        self.govern(|tx| {
            let who = tx.set_principal(subject.as_ref(), true)?;
            role.grants(|label, target, rights, delegable| {
                let grant = Grant::allow(Self::role_grant::<R>(who, label), who, rights, target);
                tx.grant(&if delegable { grant.delegable() } else { grant })
            })?;
            Ok(who)
        })
        .map(|(who, _)| who)
    }
    /// Stable grant identity for delegation and revocation.
    pub fn role_grant<R: Role<P>>(who: EntityId, label: &str) -> EntityId {
        crate::grant_named(
            &[
                R::NAME.as_bytes(),
                b"\0",
                label.as_bytes(),
                b"\0",
                &who.to_le_bytes(),
            ]
            .concat(),
        )
    }
}
