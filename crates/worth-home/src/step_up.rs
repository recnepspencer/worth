//! Branch proof admission. Both publication paths retire a single-use nonce
//! in the same delta as the operation and fence its exclusive deadline.
use crate::{ApprovalProposal, Error, Home};
use worth_authz::{
    Audience, AuthChallenge, FreshAuthAdmission, FreshAuthProof, FreshAuthRefusal, GrantTarget,
};
use worth_relational::{cell, nonce_key, DbRoot, LoggedWrite, Validity};

impl Home {
    pub(crate) fn branch_step(
        &self,
        actor: Audience,
        proposal: &ApprovalProposal,
        proof: Option<&FreshAuthProof>,
    ) -> Result<FreshAuthAdmission, Error> {
        let missing = || worth_authz::Error::from(FreshAuthRefusal::NotAuthenticated);
        let policy = self.shared.config.fresh_auth.ok_or_else(missing)?;
        let challenge = AuthChallenge::new(
            actor.principal(),
            proposal.intent(),
            GrantTarget::Branch(actor.branch()),
        );
        // The atomic spend below (or Tx::spend_fresh_auth) checks non-use.
        Ok(
            policy.admit(proof.ok_or_else(missing)?, &challenge, self.now()?, |_| {
                false
            })?,
        )
    }

    pub(crate) fn step_write(
        &self,
        root: &DbRoot,
        actor: Audience,
        proposal: &ApprovalProposal,
        admission: FreshAuthAdmission,
        limits: &mut Validity,
    ) -> Result<Option<LoggedWrite>, Error> {
        limits.retain(
            admission
                .deadline(actor.principal(), proposal.intent())
                .map_err(worth_authz::Error::from)?,
        );
        let Some(nonce) = admission.spends() else {
            return Ok(None);
        };
        let key = nonce_key(actor.principal(), nonce);
        if root.home_rows.get(&key)?.is_some() {
            return Err(worth_authz::Error::from(FreshAuthRefusal::AlreadySpent).into());
        }
        Ok(Some(LoggedWrite::authored(key, Some(cell(Vec::new())))))
    }
}
