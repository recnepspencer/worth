use crate::Error;
use worth_query_decl::{BoundedString, WorthBinaryValue};
use worth_query_host::PurposeId;
use worth_value::{decode_admitted, encode_column, DecodeBudget, InlineBytes, Timestamp};

const MAX_PRINCIPAL_KEY: usize = 256;
const MAX_AUDIENCE: usize = 128;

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
    /// The token is refused from this instant on.
    pub expires_at: Timestamp,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.access_token")]
struct Payload {
    principal_key: InlineBytes,
    purpose: Option<u32>,
    audience: BoundedString<MAX_AUDIENCE>,
    session_id: [u8; 16],
    expires_at: Timestamp,
}

fn admitted(principal_key: &[u8]) -> Result<(), Error> {
    if principal_key.is_empty() || principal_key.len() > MAX_PRINCIPAL_KEY {
        return Err(Error::ClaimsRefused);
    }
    Ok(())
}

impl TokenClaims {
    pub(crate) fn to_payload(&self) -> Result<Vec<u8>, Error> {
        admitted(&self.principal_key)?;
        let payload = Payload {
            principal_key: InlineBytes::try_new(&*self.principal_key)?,
            purpose: self.purpose.map(PurposeId::get),
            audience: BoundedString::new(&*self.audience).map_err(|_| Error::ClaimsRefused)?,
            session_id: self.session_id,
            expires_at: self.expires_at,
        };
        Ok(encode_column(&payload)?.into_vec())
    }

    /// Reads a payload whose signature already verified.
    pub(crate) fn from_payload(bytes: &[u8]) -> Result<Self, Error> {
        let payload = decode_admitted::<Payload>(bytes, DecodeBudget::STORED)
            .map_err(|_| Error::MalformedToken)?;
        admitted(payload.principal_key.as_bytes())?;
        Ok(Self {
            principal_key: payload.principal_key.as_bytes().into(),
            purpose: payload.purpose.map(PurposeId::new),
            audience: payload.audience.as_str().into(),
            session_id: payload.session_id,
            expires_at: payload.expires_at,
        })
    }
}
