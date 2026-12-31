use super::{
    keys::Unsealed,
    program::{Identity, IdentityStore},
    revocation::Login,
    sessions::{check_refresh, family_claims, Refresh},
    subjects::standing,
    KeyCustody,
};
use crate::{codec::verify_with, Error, RefreshTokenSecret, TokenClaims, TokenPolicy};
use worth_query_host::{GovernanceTx, Precondition, PrincipalStatus};
use worth_query_open::IsolatedHome;
use worth_query_ops::OpsGovernanceTxExt;

/// Trusted authentication against the selected identity snapshot. Open a
/// fresh directory snapshot for each command to see later revocations.
///
/// ```compile_fail,E0599
/// fn rotate(home: &worth_sso::IsolatedIdentityHome, token: &worth_sso::RefreshTokenSecret) {
///     home.rotate_refresh(token, "app");
/// }
/// ```
/// ```compile_fail,E0599
/// fn revoke(home: &worth_sso::IsolatedIdentityHome) {
///     home.logout([0; 16]);
/// }
/// ```
/// ```compile_fail,E0599
/// fn register(home: &worth_sso::IsolatedIdentityHome, subject: worth_sso::SubjectId) {
///     home.register_subject(subject);
/// }
/// ```
/// ```compile_fail,E0599
/// fn grant(home: &worth_sso::IsolatedIdentityHome, grant: &worth_query_host::Grant) {
///     home.grant(grant);
/// }
/// ```
/// ```compile_fail,E0599
/// fn checkpoint(home: &worth_sso::IsolatedIdentityHome) {
///     home.checkpoint();
/// }
/// ```
pub struct IsolatedIdentityHome(IsolatedHome<Identity>);

impl IsolatedIdentityHome {
    pub fn new(snapshot: IsolatedHome<Identity>) -> Self {
        Self(snapshot)
    }

    fn govern_read<R>(
        &self,
        read: impl FnOnce(&mut GovernanceTx<'_, IdentityStore, false>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        self.0.behind()?.govern_read(read)
    }

    /// Authenticate the current local or federated refresh grant without
    /// spending it. The claims expire at the family's refresh deadline.
    pub fn authenticate_refresh(
        &self,
        presented: &RefreshTokenSecret,
        audience: &str,
    ) -> Result<TokenClaims, Error> {
        let digest = presented.digest().to_bytes();
        self.govern_read(|g| {
            let now = g.now()?;
            match check_refresh(
                g,
                &digest,
                audience,
                now,
                |g, space, grant| Ok(!g.nonce_spent(space, grant)?),
                |g, key| Ok(g.require(Precondition::PrincipalActive(g.principal_id(key)))?),
            )? {
                Refresh::Current(family) => Ok(family_claims(&family, family.refresh_expires_at)),
                Refresh::Reused(_) => Err(Error::CredentialRefused),
            }
        })
        .map_err(|_| Error::CredentialRefused)
    }

    /// Verify a raw hybrid access token against the stored ring and family.
    /// Custody opens the sealed keys only for this call.
    pub fn verify_bearer(
        &self,
        token: &str,
        audience: &str,
        custody: &KeyCustody,
    ) -> Result<TokenClaims, Error> {
        self.govern_read(|g| {
            let now = g.now()?;
            let claims = verify_with(token, TokenPolicy::HybridPqOnly, audience, now, |id| {
                Unsealed::new(custody.clone()).keys(g)?.verifying(id)
            })?;
            if !Login::Bearer(&claims).stands(g, now, |g, key| {
                Ok(standing(g, key)?.1 == PrincipalStatus::Active)
            })? {
                return Err(Error::FamilyRevoked);
            }
            Ok(claims)
        })
        .map_err(|_| Error::CredentialRefused)
    }
}
