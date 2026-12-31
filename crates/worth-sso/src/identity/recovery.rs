//! Recovery codes: drawn in sets, kept only as SHA-384 digests, each
//! redeemed once. Drawing a new set voids every code of the last.
use super::{
    ledger::Chain,
    records::{bytes, key, RecoveryGrant, USED_RECOVERY},
    subjects::require_active,
    IdentityHome, SubjectId,
};
use crate::{grant::RecoveryCode, Error};
use worth_query_ops::OpsDraftAdvancedExt;

/// The most codes one set holds.
pub(crate) const MAX_RECOVERY_CODES: usize = 16;

/// Each new set of `subject`'s codes adds one; only the latest redeems.
fn sets(subject: &[u8]) -> Chain<'_> {
    Chain::new("worth.sso.recovery-set", subject)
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
        self.act(|w| {
            require_active(w, &principal_key)?;
            let set = sets(&principal_key).bump(w)?;
            for code in &codes {
                w.put_record(RecoveryGrant {
                    digest: bytes(&code.digest())?,
                    subject: bytes(&principal_key)?,
                    set,
                })?;
            }
            Ok(())
        })?;
        Ok(codes)
    }

    /// The active subject `code` recovers, spending it.
    pub fn redeem_recovery_code(&self, code: &RecoveryCode) -> Result<SubjectId, Error> {
        let digest = code.digest();
        let subject = self.act(|w| {
            let grant = w.record::<RecoveryGrant>(&key(&digest)?)?;
            let grant = grant.ok_or(Error::CredentialRefused)?;
            let subject = grant.subject.as_bytes();
            if grant.set != sets(subject).count(w)? || !w.spend_nonce(USED_RECOVERY, &digest)? {
                return Err(Error::CredentialRefused);
            }
            require_active(w, subject)?;
            w.delete_record::<RecoveryGrant>(&key(&digest)?)?;
            Ok(subject.to_vec())
        })?;
        SubjectId::from_principal_key(&subject).ok_or(Error::CredentialRefused)
    }
}
