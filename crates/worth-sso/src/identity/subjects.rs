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
        let id = Self::new(unhex(org)?, unhex(sub)?);
        (*id.principal_key() == *key).then_some(id)
    }
}

fn unhex(text: &str) -> Option<[u8; 16]> {
    let mut out = [0; 16];
    let pairs = text.as_bytes().chunks(2);
    if text.len() != 32 {
        return None;
    }
    for (byte, pair) in out.iter_mut().zip(pairs) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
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
    ///
    /// Deactivating first is what closes a racing sign-in: one that saw
    /// the subject active read the logout count before the sign-out, so
    /// the sign-out either ends its family or makes it run again.
    pub fn deactivate_subject(&self, subject: SubjectId) -> Result<(), Error> {
        let g = self.0.home.governance();
        let (principal, _) = g.find_principal(&subject.principal_key())?;
        g.deactivate_principal(principal)?;
        self.logout_everywhere(subject)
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
