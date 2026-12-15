use super::IdentityHome;
use crate::Error;
use worth_query_host::{PrincipalId, PrincipalStatus};

/// A person or service an organization signs in, named for good.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SubjectId {
    org: [u8; 16],
    sub: [u8; 16],
}

impl SubjectId {
    pub const fn new(org: [u8; 16], sub: [u8; 16]) -> Self {
        Self { org, sub }
    }

    /// `worth:org:<org hex>:sub:<sub hex>`: the subject's key in every
    /// home's principal directory.
    pub fn principal_key(&self) -> Box<[u8]> {
        let (org, sub) = (hex(&self.org), hex(&self.sub));
        format!("worth:org:{org}:sub:{sub}").into_bytes().into()
    }
}

impl SubjectId {
    /// The subject a [`principal_key`](Self::principal_key) names.
    pub fn from_principal_key(key: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(key).ok()?;
        let (org, sub) = text.strip_prefix("worth:org:")?.split_once(":sub:")?;
        let half = |text| unhex(text)?.try_into().ok();
        let id = Self::new(half(org)?, half(sub)?);
        (*id.principal_key() == *key).then_some(id)
    }
}

/// The bytes `text` writes as lowercase hex digits, two to a byte.
pub(crate) fn unhex(text: &str) -> Option<Vec<u8>> {
    let pairs = text.as_bytes().chunks(2);
    let bytes: Vec<u8> = pairs
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect::<Option<_>>()?;
    (hex(&bytes) == text).then_some(bytes)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl IdentityHome {
    /// Registers `subject` as a principal of the identity home, active.
    pub fn register_subject(&self, subject: SubjectId) -> Result<PrincipalId, Error> {
        let g = self.0.home.governance();
        Ok(g.register_principal(&subject.principal_key())?)
    }

    /// Deactivates `subject` and signs it out everywhere: none of its
    /// sessions stands again, even if it is reactivated.
    pub fn deactivate_subject(&self, subject: SubjectId) -> Result<(), Error> {
        let _standing = self.standing();
        self.set_standing(&subject.principal_key(), false)
    }

    /// Refuses a subject that is not registered and active.
    pub(super) fn require_active(&self, subject: &[u8]) -> Result<(), Error> {
        let (_, status) = self.0.home.governance().find_principal(subject)?;
        match status {
            PrincipalStatus::Active => Ok(()),
            PrincipalStatus::Suspended | PrincipalStatus::Unknown => Err(Error::PrincipalSuspended),
        }
    }
}
