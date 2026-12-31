//! Who a verified credential is, whichever transport verified it: an HTTP
//! authenticator's bearer token and a network peer's certificate answer the
//! same caller, judged by the same rules.
use crate::Error;
use worth_query_decl::{EntityId, PurposeId, Timestamp};
use worth_query_host::{Home, PrincipalStatus};

/// What one verified credential stands for, decided in a single step.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthenticatedCaller {
    /// The stable registration key in the home's directory, at most 256 bytes.
    pub principal_key: Box<[u8]>,
    /// The purpose the credential acts for, in every request and stream
    /// opened under it. Rights bound to a purpose open only under it.
    pub purpose: Option<PurposeId>,
    /// The login this credential belongs to, when one login can end
    /// without suspending the principal.
    pub session_id: Option<[u8; 16]>,
    /// From this instant on the home's clock the credential is refused and
    /// its open streams are revoked.
    pub expires_at: Option<Timestamp>,
    /// What the authenticator that admitted the credential judges again
    /// before each dispatch, carried here so it keeps no copy. The home
    /// never reads it.
    pub standing: Option<Box<CredentialStanding>>,
}

impl AuthenticatedCaller {
    /// Whether the credential has not reached its expiry at `now`. Every
    /// transport asks this before it serves the caller, so an
    /// authenticator need not enforce it again.
    pub fn is_unexpired(&self, now: Timestamp) -> bool {
        self.expires_at.is_none_or(|at| !at.is_expired_at(now))
    }

    /// The principal this caller is in `home` at `now`. Refused with
    /// [`Error::Unauthorized`] when the credential expired, its key is over
    /// 256 bytes, or the directory does not hold it active.
    pub fn principal_in<P: worth_query_decl::WorthProgram>(
        &self,
        home: &Home<P>,
        now: Timestamp,
    ) -> Result<EntityId, Error> {
        if self.principal_key.len() > 256 || !self.is_unexpired(now) {
            return Err(Error::Unauthorized);
        }
        let (id, status) = home.govern_read(|g| {
            let id = g.principal_id(&self.principal_key);
            Ok::<_, worth_query_host::Error>((id, g.principal_status(id)?))
        })?;
        if status != PrincipalStatus::Active {
            return Err(Error::Unauthorized);
        }
        Ok(id)
    }
}

/// The verified facts an authenticator's later standing checks read: the
/// key that signed the credential, and the principal whose sign-outs end
/// it with the count it was issued under.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CredentialStanding {
    pub key_id: [u8; 32],
    pub signed_out_by: Box<[u8]>,
    pub sign_outs: u64,
}
