use super::{
    ledger::{sign_out, STANDING_RECONCILE},
    program::{IdentityStore, Record},
    provisioning::propagate,
    records::ReconcileStanding,
    roster::enlist,
    IdentityHome,
};
use crate::Error;
use worth_query_decl::EntityId;
use worth_query_host::{Draft, GovernanceTx, PrincipalStatus, RefusalKind};
use worth_query_ops::OpsGovernanceTxExt;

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

pub(crate) use worth_id::encode_hex as hex;

impl IdentityHome {
    /// Registers `subject` as a principal of the identity home, active,
    /// reactivating it once deactivated. Every bound application lifts the
    /// suspension this home made of it, after the commit, and every one
    /// bound later learns it active; one that suspended it locally keeps
    /// it suspended.
    pub fn register_subject(&self, subject: SubjectId) -> Result<EntityId, Error> {
        let principal_key = subject.principal_key();
        let (principal, _) = self.0.home.govern(|g| {
            set_standing(g, &principal_key, true)?;
            let revision = STANDING_RECONCILE.bump(g)?;
            g.send_effect(&ReconcileStanding {
                principal: worth_value::RawBytes::try_new(&*principal_key)?,
                revision,
            })?;
            Ok::<_, Error>(g.principal_id(&principal_key))
        })?;
        self.drive_standing_reconciliation();
        Ok(principal)
    }

    /// Deactivates `subject` and signs it out everywhere, in one commit:
    /// none of its sessions stands again, even if it is reactivated. Every
    /// bound application suspends it, and every one bound later does too.
    pub fn deactivate_subject(&self, subject: SubjectId) -> Result<(), Error> {
        let principal_key = subject.principal_key();
        let mut apps = self.applications()?;
        self.0
            .home
            .govern(|g| {
                set_standing(g, &principal_key, false)?;
                propagate(&mut apps, &principal_key, false)
            })
            .map(|(answer, _)| answer)
    }
}

/// Refuses, in this attempt, a subject that is not registered and active.
/// Its standing joins the attempt's read set, so a deactivation landing
/// before the commit runs the attempt again, which refuses it.
pub(super) fn require_active(
    w: &mut Draft<'_, IdentityStore, Record>,
    subject: &[u8],
) -> Result<(), Error> {
    match w.require_principal_key_active(subject) {
        Ok(_) => Ok(()),
        Err(refused) if refused.refusal_kind() == RefusalKind::Authz => {
            Err(Error::PrincipalSuspended)
        }
        Err(error) => Err(error.into()),
    }
}

/// The standing of the principal `principal_key` names, as committed when
/// this governance attempt began, and the principal it is.
pub(super) fn standing<const WRITE: bool>(
    g: &mut GovernanceTx<'_, IdentityStore, WRITE>,
    principal_key: &[u8],
) -> Result<(EntityId, PrincipalStatus), Error> {
    let principal = g.principal_id(principal_key);
    Ok((principal, g.principal_status(principal)?))
}

/// Activates the principal `principal_key` names, or deactivates it and,
/// when it stood active, signs it out everywhere in the same commit: none
/// of its sessions stands again, even if it is reactivated. A sign-in that
/// read it active conflicts with this commit and runs again, refused.
pub(super) fn set_standing(
    g: &mut GovernanceTx<'_, IdentityStore>,
    principal_key: &[u8],
    active: bool,
) -> Result<(), Error> {
    let (_, status) = standing(g, principal_key)?;
    enlist(g, principal_key)?;
    g.set_principal(principal_key, active)?;
    if !active && status == PrincipalStatus::Active {
        let now = g.now()?;
        sign_out(g, principal_key, now)?;
    }
    Ok(())
}
