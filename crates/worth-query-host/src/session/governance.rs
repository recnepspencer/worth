//! Self-service governance: grants and group memberships a session's
//! principal changes on its own authority, next to the home owner's
//! [`Governance`](crate::Governance), which stays the root of every grant.
//! Each change is one home transaction bound to the session's principal on
//! [`MAIN`], where the session must stand: the home rows it changes reach
//! every branch, so a row's protection is judged on `MAIN`'s head, never on
//! a fork whose edges or placements the actor may have made itself. The
//! spine judges it against the authority as it stood when the transaction
//! began, and a revocation landing since refuses it at the fence. What a
//! refused change named, existing or not, refuses alike.

use worth_authz::{Grant, GrantTarget};
use worth_id::EntityId;
use worth_relational::{DelegatedChange, MAIN};

use super::Session;
use crate::home::PrincipalId;
use crate::Error;

/// The governance a session's principal may exercise itself: only a
/// [`Session`] makes one, so every change is bound to its principal.
pub struct DelegatedGovernance<'s, P> {
    session: &'s Session<P>,
}

impl<'s, P: worth_query_decl::WorthProgram> DelegatedGovernance<'s, P> {
    pub(super) fn new(session: &'s Session<P>) -> Self {
        Self { session }
    }

    /// Makes `change` as the session's principal on [`MAIN`].
    fn change(&self, change: DelegatedChange) -> Result<(), Error> {
        let session = self.session;
        session.inner.core.require_live(session.branch()?)?;
        for _ in 0..crate::DEFAULT_RACE_RETRY_LIMIT {
            let mut tx = session.inner.core.open_tx(MAIN, session.reader())?;
            tx.govern(change)?;
            let outcome = session.inner.core.rel.commit(tx);
            if let worth_home::CommitOutcome::ProvenNoEffect(error) = &outcome
                && error.is_lost_race()
            {
                continue;
            }
            return outcome.into_result().map(drop).map_err(Error::from);
        }
        Err(Error::Contended {
            attempts: crate::DEFAULT_RACE_RETRY_LIMIT,
        })
    }

    /// The grant id `label` names in this home, as
    /// [`Governance::grant_id`](crate::Governance::grant_id) names it.
    pub fn grant_id(&self, label: &[u8]) -> EntityId {
        worth_relational::grant_named(label)
    }

    /// Installs `grant`, delegated from a live, delegable allow the
    /// principal holds as its subject on the same target: refused unless
    /// it only attenuates its whole parent chain (rights, window, purpose
    /// and ceiling within, at most
    /// [`MAX_DELEGATION_DEPTH`](crate::MAX_DELEGATION_DEPTH) deep),
    /// is an allow and no emergency elevation, and replaces no grant but
    /// one the principal delegated itself.
    pub fn grant(&self, grant: &Grant) -> Result<(), Error> {
        self.change(DelegatedChange::Delegate(*grant))
    }

    /// Revokes grant `grant` on `target`: the principal holds
    /// [`Ability::Protect`](crate::Ability::Protect) on the target (a scope,
    /// a branch, or a row as [`MAIN`]'s head holds it, the principal able
    /// to enter `MAIN`), or delegated
    /// the grant itself. Every grant delegated from it grants nothing from
    /// then on, and the live views it disclosed to move. A grant the
    /// principal may not revoke refuses exactly as one that does not exist.
    pub fn revoke(&self, target: GrantTarget, grant: EntityId) -> Result<(), Error> {
        self.change(DelegatedChange::Revoke { target, grant })
    }

    /// Adds `member` to `group`: the principal holds
    /// [`Ability::Protect`](crate::Ability::Protect) on the group's row,
    /// as [`MAIN`]'s head holds it, and the group is no registered
    /// principal: a member would hold its every grant.
    pub fn add_member(&self, member: PrincipalId, group: EntityId) -> Result<(), Error> {
        self.change(DelegatedChange::AddMember { member, group })
    }

    /// Removes `member` from `group`, admitted as [`Self::add_member`].
    pub fn remove_member(&self, member: PrincipalId, group: EntityId) -> Result<(), Error> {
        self.change(DelegatedChange::RemoveMember { member, group })
    }
}
