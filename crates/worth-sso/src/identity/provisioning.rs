//! What a provider's SCIM client provisions: its users' names and
//! standing, and the members of its groups. Each change runs under the
//! standing lock and moves governance before the record that remembers
//! it, so a change cut short by a crash is repeated whole when the client
//! retries it.
use super::{
    ledger::Ledger,
    records::{bytes, key, FederatedGroup, FederatedName, FederatedUser, GROUP, MEMBERS, PARAM},
    IdentityHome,
};
use crate::{
    rp::{group_key, FederatedSubject},
    Error,
};
use std::collections::BTreeSet;
use worth_query_decl::BoundedString;
use worth_query_host::PrincipalStatus;

/// A provisioned user: the name its SCIM client gave it, and whether it
/// is active.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub(crate) struct ScimUser {
    pub user_name: String,
    pub active: bool,
}

/// `<provider>:<userName>`, the key of the name's [`FederatedName`].
fn name_key(provider: &str, user_name: &str) -> Vec<u8> {
    format!("{provider}:{user_name}").into_bytes()
}

impl IdentityHome {
    /// The provisioned user `subject`, if its SCIM client created it.
    pub(crate) fn scim_user(&self, subject: &FederatedSubject) -> Result<Option<ScimUser>, Error> {
        let stored = self
            .session()?
            .read::<FederatedUser>(&key(&subject.principal_key())?)?;
        let Some(user_name) = stored.and_then(|u| u.user_name) else {
            return Ok(None);
        };
        let (_, status) = self.federated_principal(subject)?;
        Ok(Some(ScimUser {
            user_name: user_name.as_str().into(),
            active: status == PrincipalStatus::Active,
        }))
    }

    /// The user `provider`'s SCIM client named `user_name`.
    pub(crate) fn scim_user_named(
        &self,
        provider: &str,
        user_name: &str,
    ) -> Result<Option<FederatedSubject>, Error> {
        let stored = self
            .session()?
            .read::<FederatedName>(&key(&name_key(provider, user_name))?)?;
        Ok(stored.and_then(|n| FederatedSubject::from_principal_key(n.principal.as_bytes())))
    }

    /// Creates the user `subject` (`create`) or replaces the one its SCIM
    /// client created, under `user.user_name`, which no other user of its
    /// provider may hold, and with `user.active` standing.
    pub(crate) fn provision_user(
        &self,
        subject: &FederatedSubject,
        user: &ScimUser,
        create: bool,
    ) -> Result<(), Error> {
        let principal_key = subject.principal_key();
        let user_name: BoundedString<PARAM> =
            BoundedString::new(&user.user_name).map_err(|_| Error::ProvisioningRefused)?;
        if user.user_name.is_empty() {
            return Err(Error::ProvisioningRefused);
        }
        let name = name_key(subject.provider(), &user.user_name);
        let _standing = self.standing();
        self.act(|w| {
            let stored = w.record::<FederatedUser>(&key(&principal_key)?)?;
            let held = stored.as_ref().and_then(|u| u.user_name.clone());
            match (create, &held) {
                (true, Some(_)) => return Err(Error::AlreadyProvisioned),
                (false, None) => return Err(Error::NotProvisioned),
                _ => {}
            }
            let owner = w.record::<FederatedName>(&key(&name)?)?;
            if owner.is_some_and(|o| o.principal.as_bytes() != &*principal_key) {
                return Err(Error::AlreadyProvisioned);
            }
            if let Some(old) = held.filter(|old| old != &user_name) {
                w.delete_record::<FederatedName>(&key(&name_key(
                    subject.provider(),
                    old.as_str(),
                ))?)?;
            }
            w.put_record(FederatedName {
                name: bytes(&name).map_err(|_| Error::ProvisioningRefused)?,
                principal: bytes(&principal_key)?,
            })?;
            Ok(w.put_record(FederatedUser {
                user_name: Some(user_name.clone()),
                ..stored.unwrap_or(FederatedUser {
                    principal: bytes(&principal_key)?,
                    user_name: None,
                    claimed: BTreeSet::new(),
                })
            })?)
        })?;
        self.set_standing(&principal_key, user.active)
    }

    /// Deprovisions the user `subject`: deactivates it and signs it out
    /// everywhere, then forgets its name. The groups its provider claims
    /// stay recorded, so a later sign-in still moves them.
    pub(crate) fn deprovision_user(&self, subject: &FederatedSubject) -> Result<(), Error> {
        let principal_key = subject.principal_key();
        let _standing = self.standing();
        if self.scim_user(subject)?.is_none() {
            return Err(Error::NotProvisioned);
        }
        self.set_standing(&principal_key, false)?;
        self.act(|w| {
            let stored = w.record::<FederatedUser>(&key(&principal_key)?)?;
            let Some(mut user) = stored else {
                return Ok(());
            };
            if let Some(old) = user.user_name.take() {
                w.delete_record::<FederatedName>(&key(&name_key(
                    subject.provider(),
                    old.as_str(),
                ))?)?;
            }
            Ok(w.put_record(user)?)
        })
    }

    /// The members of group `name` at `provider`, if its SCIM client
    /// created it.
    pub(crate) fn scim_group(
        &self,
        provider: &str,
        name: &str,
    ) -> Result<Option<Vec<FederatedSubject>>, Error> {
        let stored = self
            .session()?
            .read::<FederatedGroup>(&key(&group_key(provider, name))?)?;
        Ok(stored.map(|g| {
            (g.members.iter())
                .filter_map(|m| FederatedSubject::from_principal_key(m.as_bytes()))
                .collect()
        }))
    }

    /// Creates group `name` at `provider` (`create`), replaces the members
    /// of the one its SCIM client created, or (`members` is `None`)
    /// deletes it. Every member must be a user of the same provider this
    /// home knows. A member removed here stays one while its provider's
    /// sign-ins claim the group.
    pub(crate) fn provision_group(
        &self,
        provider: &str,
        name: &str,
        members: Option<&BTreeSet<FederatedSubject>>,
        create: bool,
    ) -> Result<(), Error> {
        let group = group_key(provider, name);
        let _: BoundedString<GROUP> =
            BoundedString::new(name).map_err(|_| Error::ProvisioningRefused)?;
        let _standing = self.standing();
        let mut session = self.session()?;
        let stored = session.read::<FederatedGroup>(&key(&group)?)?;
        match (create, &stored) {
            (true, Some(_)) => return Err(Error::AlreadyProvisioned),
            (false, None) => return Err(Error::NotProvisioned),
            _ => {}
        }
        let mut after = BTreeSet::new();
        for member in members.into_iter().flatten() {
            let principal_key = member.principal_key();
            let known = session
                .read::<FederatedUser>(&key(&principal_key)?)?
                .is_some();
            if member.provider() != provider || !known || name.is_empty() {
                return Err(Error::ProvisioningRefused);
            }
            after.insert(bytes::<{ super::records::PRINCIPAL_KEY }>(&principal_key)?);
        }
        if after.len() > MEMBERS {
            return Err(Error::ProvisioningRefused);
        }
        let before = stored.map(|g| g.members).unwrap_or_default();
        let g = self.0.home.governance();
        let group_id = g.find_principal(&group)?.0;
        for member in after.difference(&before) {
            g.add_member(g.find_principal(member.as_bytes())?.0, group_id)?;
        }
        for member in before.difference(&after) {
            let claimed = session.read::<FederatedUser>(&key(member.as_bytes())?)?;
            let claims = |u: &FederatedUser| u.claimed.iter().any(|c| c.as_str() == name);
            if !claimed.as_ref().is_some_and(claims) {
                g.remove_member(g.find_principal(member.as_bytes())?.0, group_id)?;
            }
        }
        let row = FederatedGroup {
            principal: bytes(&group)?,
            members: after,
        };
        self.act(|w| match members {
            Some(_) => Ok(w.put_record(row.clone())?),
            None => Ok(w.delete_record::<FederatedGroup>(&key(&group)?)?),
        })
    }
}
