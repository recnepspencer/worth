//! Recovery codes: drawn in sets, kept only as SHA-384 digests, each
//! redeemed once. Drawing a new set voids every code of the last.
use super::{
    ledger::Chain,
    program::IdentityStore,
    records::{bytes, Counter, GovCounter, RecoveryGrant, PRINCIPAL_KEY, USED_RECOVERY},
    subjects::require_active,
    IdentityHome, SubjectId,
};
use crate::{grant::RecoveryCode, Error};
use std::collections::BTreeSet;
use worth_query_decl::InlineBytes;
use worth_query_host::{Draft, Run};
use worth_query_ops::OpsDraftAdvancedExt;

/// The most codes one set holds.
pub(crate) const MAX_RECOVERY_CODES: usize = 16;

/// Each new set of `subject`'s codes adds one; only the latest redeems.
fn sets(subject: &[u8]) -> Chain<'_> {
    Chain::new("worth.sso.recovery-set", subject)
}

#[worth_query_host::action(
    name = "worth.sso.issue_recovery_codes",
    reads(GovCounter),
    writes(Counter, RecoveryGrant)
)]
pub(crate) fn issue_recovery_codes_action(
    w: &mut Draft<'_, IdentityStore, IssueRecoveryCodesAction>,
    principal_key: InlineBytes<PRINCIPAL_KEY>,
    digests: BTreeSet<InlineBytes<48>>,
) -> Result<(), Error> {
    require_active(w, principal_key.as_bytes())?;
    let set = sets(principal_key.as_bytes()).bump_action(w)?;
    for digest in digests {
        w.put_record(RecoveryGrant {
            digest,
            subject: principal_key.clone(),
            set,
        })?;
    }
    Ok(())
}

#[worth_query_host::action(
    name = "worth.sso.redeem_recovery_code",
    reads(Counter, GovCounter),
    writes(RecoveryGrant)
)]
pub(crate) fn redeem_recovery_code_action(
    w: &mut Draft<'_, IdentityStore, RedeemRecoveryCodeAction>,
    digest: InlineBytes<48>,
) -> Result<Vec<u8>, Error> {
    let grant = w
        .record::<RecoveryGrant>(&digest)?
        .ok_or(Error::CredentialRefused)?;
    let subject = grant.subject.as_bytes();
    if grant.set != sets(subject).count(w)? || !w.spend_nonce(USED_RECOVERY, digest.as_bytes())? {
        return Err(Error::CredentialRefused);
    }
    require_active(w, subject)?;
    w.delete_record::<RecoveryGrant>(&digest)?;
    Ok(subject.to_vec())
}

impl IdentityHome {
    /// Draws 1 to 16 recovery codes for `subject`, voiding any it held.
    /// Hand them to the subject once: the home keeps only their digests.
    pub fn issue_recovery_codes(
        &self,
        subject: SubjectId,
        count: usize,
    ) -> Result<Vec<RecoveryCode>, Error> {
        if count == 0 || count > MAX_RECOVERY_CODES {
            return Err(Error::SessionRefused);
        }
        let codes = (0..count)
            .map(|_| RecoveryCode::draw())
            .collect::<Result<Vec<_>, _>>()?;
        let principal_key = subject.principal_key();
        let digests = codes
            .iter()
            .map(|c| bytes(&c.digest()))
            .collect::<Result<BTreeSet<_>, _>>()?;
        self.session()?
            .act(Run::fresh(IssueRecoveryCodesAction {
                principal_key: bytes(&principal_key)?,
                digests,
            }))?
            .executed()?;
        Ok(codes)
    }

    /// The active subject `code` recovers, spending it.
    pub fn redeem_recovery_code(&self, code: &RecoveryCode) -> Result<SubjectId, Error> {
        let digest = code.digest();
        let subject = self
            .session()?
            .act(Run::fresh(RedeemRecoveryCodeAction {
                digest: bytes(&digest)?,
            }))?
            .executed()?
            .0;
        SubjectId::from_principal_key(&subject).ok_or(Error::CredentialRefused)
    }
}
