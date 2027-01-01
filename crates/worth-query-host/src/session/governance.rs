//! Self-service governance: grants and group memberships a session's
//! principal changes on its own authority, next to the home owner's
//! [`Home::govern`](crate::Home::govern), which installs root grants.
//! Each change is one home transaction bound to the session's principal on
//! [`MAIN`], where the session must stand: the home rows it changes reach
//! every branch, so a row's protection is judged on `MAIN`'s head, never on
//! a fork whose edges or placements the actor may have made itself. The
//! spine judges it against the authority as it stood when the transaction
//! began, and a revocation landing since refuses it at the fence. What a
//! refused change named, existing or not, refuses alike.

use worth_authz::{Grant, GrantTarget};
use worth_relational::{DelegatedChange, MAIN};

use super::Session;
use crate::Error;
use worth_id::EntityId;

impl<P: worth_query_decl::WorthProgram> Session<P> {
    /// Makes `change` as the session's principal on [`MAIN`].
    fn change(&self, change: DelegatedChange) -> Result<(), Error> {
        self.inner.core.require_live(self.current_branch()?)?;
        for _ in 0..worth_relational::DEFAULT_RACE_RETRY_LIMIT {
            let mut tx = self.inner.core.open_tx(MAIN, self.reader())?;
            tx.govern(change)?;
            let outcome = self.inner.core.rel.commit(tx);
            if let worth_home::CommitOutcome::ProvenNoEffect(error) = &outcome
                && error.is_lost_race()
            {
                continue;
            }
            return outcome.into_result().map(drop).map_err(Error::from);
        }
        Err(worth_query_runtime::error_from_inner(
            worth_query_runtime::ErrorInner::Contended {
                attempts: worth_relational::DEFAULT_RACE_RETRY_LIMIT,
            },
        ))
    }

    pub(crate) fn grant_inner(&self, grant: &Grant) -> Result<(), Error> {
        self.change(DelegatedChange::Delegate(*grant))
    }

    pub(crate) fn revoke_inner(&self, target: GrantTarget, grant: EntityId) -> Result<(), Error> {
        self.change(DelegatedChange::Revoke { target, grant })
    }

    pub(crate) fn add_member_inner(&self, member: EntityId, group: EntityId) -> Result<(), Error> {
        self.change(DelegatedChange::AddMember { member, group })
    }

    pub(crate) fn remove_member_inner(
        &self,
        member: EntityId,
        group: EntityId,
    ) -> Result<(), Error> {
        self.change(DelegatedChange::RemoveMember { member, group })
    }
}
