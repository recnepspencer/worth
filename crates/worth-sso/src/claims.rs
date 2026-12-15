use crate::Error;
use std::time::Duration;
use worth_query_decl::{BoundedString, WorthBinaryValue};
use worth_query_host::PurposeId;
use worth_value::{decode_admitted, encode_column, DecodeBudget, InlineBytes, Timestamp};

const MAX_PRINCIPAL_KEY: usize = 256;
const MAX_AUDIENCE: usize = 128;
/// A workload's name, at most.
pub(crate) const MAX_WORKLOAD_NAME: usize = 64;

/// The longest any access token lives. A revocation is kept in the
/// identity home's published window at least this long, so every token it
/// ends expires before the window forgets it.
pub const MAX_ACCESS_TTL: Duration = Duration::from_secs(3600);

/// What a verified access token stands for.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TokenClaims {
    /// The principal's registration key in the home's directory.
    pub principal_key: Box<[u8]>,
    /// The only purpose this token acts for, when it is confined to one.
    pub purpose: Option<PurposeId>,
    /// The one service this token is for.
    pub audience: Box<str>,
    /// The sign-in family this token belongs to, so one sign-in can end on
    /// its own.
    pub session_id: [u8; 16],
    /// How many times the family's subject had signed out everywhere when
    /// the family began. A later sign-out everywhere ends the token.
    pub sign_outs: u64,
    /// The token is refused from this instant on.
    pub expires_at: Timestamp,
    /// Present when a registered workload holds the token.
    pub workload: Option<WorkloadClaims>,
}

/// What a workload's token adds: which workload, a unique token id, and
/// the user it acts for, when it was delegated one.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkloadClaims {
    /// The workload's registered name.
    pub workload_id: Box<str>,
    /// Drawn for this token alone.
    pub jti: [u8; 16],
    /// The user whose delegation this token acts under.
    pub on_behalf_of: Option<OnBehalfOf>,
}

/// A user's delegation to a workload: the token is the workload's, with
/// the workload's purpose. The delegation ends when its subject signs out
/// everywhere or the workload is revoked, and at the latest at `until`.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OnBehalfOf {
    /// The delegating user's principal key.
    pub subject: Box<[u8]>,
    /// The delegation's end; the token expires no later.
    pub until: Timestamp,
}

impl TokenClaims {
    /// The principal whose sign-outs end this token: the delegating user,
    /// else the holder.
    pub(crate) fn signed_out_by(&self) -> &[u8] {
        match self.workload.as_ref().and_then(|w| w.on_behalf_of.as_ref()) {
            Some(delegation) => &delegation.subject,
            None => &self.principal_key,
        }
    }
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.access_token")]
struct Payload {
    principal_key: InlineBytes,
    purpose: Option<u32>,
    audience: BoundedString<MAX_AUDIENCE>,
    session_id: [u8; 16],
    sign_outs: u64,
    expires_at: Timestamp,
    workload: Option<WorkloadPayload>,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.workload_claims")]
struct WorkloadPayload {
    workload_id: BoundedString<MAX_WORKLOAD_NAME>,
    jti: [u8; 16],
    on_behalf_of: Option<DelegationPayload>,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.on_behalf_of")]
struct DelegationPayload {
    subject: InlineBytes,
    until: Timestamp,
}

fn admitted(claims: &TokenClaims) -> Result<(), Error> {
    let key = |key: &[u8]| !key.is_empty() && key.len() <= MAX_PRINCIPAL_KEY;
    let delegation = claims
        .workload
        .as_ref()
        .and_then(|w| w.on_behalf_of.as_ref());
    let bounded = delegation.is_none_or(|d| key(&d.subject) && claims.expires_at <= d.until);
    if !key(&claims.principal_key) || !bounded {
        return Err(Error::ClaimsRefused);
    }
    Ok(())
}

impl TokenClaims {
    pub(crate) fn to_payload(&self) -> Result<Vec<u8>, Error> {
        admitted(self)?;
        let workload = self.workload.as_ref().map(|w| -> Result<_, Error> {
            Ok(WorkloadPayload {
                workload_id: BoundedString::new(&*w.workload_id)
                    .map_err(|_| Error::ClaimsRefused)?,
                jti: w.jti,
                on_behalf_of: (w.on_behalf_of.as_ref())
                    .map(|d| -> Result<_, Error> {
                        Ok(DelegationPayload {
                            subject: InlineBytes::try_new(&*d.subject)?,
                            until: d.until,
                        })
                    })
                    .transpose()?,
            })
        });
        let payload = Payload {
            principal_key: InlineBytes::try_new(&*self.principal_key)?,
            purpose: self.purpose.map(PurposeId::get),
            audience: BoundedString::new(&*self.audience).map_err(|_| Error::ClaimsRefused)?,
            session_id: self.session_id,
            sign_outs: self.sign_outs,
            expires_at: self.expires_at,
            workload: workload.transpose()?,
        };
        Ok(encode_column(&payload)?.into_vec())
    }

    /// Reads a payload whose signature already verified.
    pub(crate) fn from_payload(bytes: &[u8]) -> Result<Self, Error> {
        let payload = decode_admitted::<Payload>(bytes, DecodeBudget::STORED)
            .map_err(|_| Error::MalformedToken)?;
        let claims = Self {
            principal_key: payload.principal_key.as_bytes().into(),
            purpose: payload.purpose.map(PurposeId::new),
            audience: payload.audience.as_str().into(),
            session_id: payload.session_id,
            sign_outs: payload.sign_outs,
            expires_at: payload.expires_at,
            workload: payload.workload.map(|w| WorkloadClaims {
                workload_id: w.workload_id.as_str().into(),
                jti: w.jti,
                on_behalf_of: w.on_behalf_of.map(|d| OnBehalfOf {
                    subject: d.subject.as_bytes().into(),
                    until: d.until,
                }),
            }),
        };
        admitted(&claims)?;
        Ok(claims)
    }
}
