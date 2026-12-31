//! What a provider's SCIM client provisions: its users' names and
//! standing, and the members of its groups. Each change is one governance
//! transaction that reads what it changes: its records, standing and
//! memberships land together or not at all, and a concurrent change to
//! any of them runs it again on what that change left.
use super::{
    ledger::{RecordReader, STANDING_RECONCILE},
    records::{
        bytes, key, FederatedGroup, FederatedName, FederatedUser, ReconcileStanding, GROUP,
        MEMBERS, PARAM,
    },
    roster::enlist,
    subjects::{set_standing, standing},
    IdentityHome,
};
use crate::{
    rp::{group_key, FederatedSubject},
    Error,
};
use std::collections::BTreeSet;
use worth_query_decl::BoundedString;
use worth_query_host::PrincipalStatus;
use worth_query_ops::{OpsGovernanceTxExt, StandingBindings};

/// Serialize SCIM writes with binding. Apply vetoes before committing a
/// suspension, lift them only after committing activation. Repeated writes
/// are idempotent. A failed cross-home write can only leave extra vetoes.
pub(super) fn propagate(
    apps: &mut StandingBindings<'_>,
    key: &[u8],
    active: bool,
) -> Result<(), Error> {
    Ok(apps.publish(key, active)?)
}

/// A provisioned user: the name its SCIM client gave it, and whether it
/// is active.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub(crate) struct ScimUser {
    pub user_name: String,
    pub active: bool,
}

/// One SCIM write to a provider's user, as [`IdentityHome::apply_scim_user`]
/// applies it in process and the SCIM routes apply it over HTTP.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ScimUserWrite {
    /// Creates the user under `user_name`, which no other user of its
    /// provider may hold: active unless `active` is `Some(false)`.
    Create {
        user_name: String,
        active: Option<bool>,
    },
    /// Changes the user its SCIM client created: each field it names,
    /// and nothing else, so leaving `active` out never reactivates a user
    /// deactivated meanwhile.
    Update {
        user_name: Option<String>,
        active: Option<bool>,
    },
    /// Deactivates the user, signs it out everywhere and forgets its name.
    Delete,
}

/// One change a SCIM write makes to a group's members, applied in order
/// to the members it has.
#[derive(Clone, Debug)]
pub(crate) enum MembersEdit {
    Add(BTreeSet<FederatedSubject>),
    Remove(BTreeSet<FederatedSubject>),
    Replace(BTreeSet<FederatedSubject>),
}

/// `<provider>:<userName>`, the key of the name's [`FederatedName`].
fn name_key(provider: &str, user_name: &str) -> Vec<u8> {
    format!("{provider}:{user_name}").into_bytes()
}

impl IdentityHome {
    /// The provisioned user `subject`, if its SCIM client created it.
    pub(crate) fn scim_user(&self, subject: &FederatedSubject) -> Result<Option<ScimUser>, Error> {
        let stored: Option<FederatedUser> =
            self.session()?.read_rec(&key(&subject.principal_key())?)?;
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
        let stored: Option<FederatedName> = self
            .session()?
            .read_rec(&key(&name_key(provider, user_name))?)?;
        Ok(stored.and_then(|n| FederatedSubject::from_principal_key(n.principal.as_bytes())))
    }

    /// Applies one SCIM `write` to the user `subject` in one commit, the
    /// same one the SCIM routes make. A standing change reaches every bound
    /// application, and every application bound later catches up on it.
    pub fn apply_scim_user(
        &self,
        subject: &FederatedSubject,
        write: &ScimUserWrite,
    ) -> Result<(), Error> {
        match write {
            ScimUserWrite::Create { user_name, active } => {
                self.provision_user(subject, (Some(user_name), *active), true)
            }
            ScimUserWrite::Update { user_name, active } => {
                self.provision_user(subject, (user_name.as_deref(), *active), false)
            }
            ScimUserWrite::Delete => self.deprovision_user(subject),
        }
    }

    /// Creates the user `subject` (`create`) or changes the one its SCIM
    /// client created, setting its name and standing only where `change`
    /// names them.
    fn provision_user(
        &self,
        subject: &FederatedSubject,
        change: (Option<&str>, Option<bool>),
        create: bool,
    ) -> Result<(), Error> {
        let (given_name, given_active) = change;
        let principal_key = subject.principal_key();
        let mut apps = self.applications()?;
        let (active, _) = self.0.home.govern(|g| {
            let (_, status) = standing(g, &principal_key)?;
            let was_active = status == PrincipalStatus::Active;
            let stored = g.record::<FederatedUser>(&key(&principal_key)?)?;
            let held = stored.as_ref().and_then(|u| u.user_name.clone());
            match (create, &held) {
                (true, Some(_)) => return Err(Error::AlreadyProvisioned),
                (false, None) => return Err(Error::NotProvisioned),
                _ => {}
            }
            let user_name = match (given_name, &held) {
                (Some(given), _) => {
                    BoundedString::<PARAM>::new(given).map_err(|_| Error::ProvisioningRefused)?
                }
                (None, Some(held)) => held.clone(),
                (None, None) => return Err(Error::ProvisioningRefused),
            };
            if user_name.as_str().is_empty() {
                return Err(Error::ProvisioningRefused);
            }
            let name = name_key(subject.provider(), user_name.as_str());
            let owner = g.record::<FederatedName>(&key(&name)?)?;
            if owner.is_some_and(|o| o.principal.as_bytes() != &*principal_key) {
                return Err(Error::AlreadyProvisioned);
            }
            if let Some(old) = held.filter(|old| old != &user_name) {
                g.delete_record::<FederatedName>(&key(&name_key(
                    subject.provider(),
                    old.as_str(),
                ))?)?;
            }
            g.put_record(FederatedName {
                name: bytes(&name).map_err(|_| Error::ProvisioningRefused)?,
                principal: bytes(&principal_key)?,
            })?;
            g.put_record(FederatedUser {
                user_name: Some(user_name),
                ..stored.unwrap_or(FederatedUser {
                    principal: bytes(&principal_key)?,
                    user_name: None,
                    claimed: BTreeSet::new(),
                })
            })?;
            // Only a write that names `active` changes it. A user created
            // inactive is suspended, never left unknown: an unknown
            // principal's first federated sign-in would activate it.
            let active = given_active.unwrap_or(was_active || create);
            let target = if active {
                PrincipalStatus::Active
            } else {
                PrincipalStatus::Suspended
            };
            // A user whose standing stays as it was is enlisted all the
            // same: a later binding learns it from this home either way.
            match status != target {
                true => set_standing(g, &principal_key, active)?,
                false => enlist(g, &principal_key)?,
            }
            if !active {
                propagate(&mut apps, &principal_key, false)?;
            } else {
                let revision = STANDING_RECONCILE.bump_gov(g)?;
                g.send_effect(&ReconcileStanding {
                    principal: worth_value::RawBytes::try_new(&*principal_key)?,
                    revision,
                })?;
            }
            Ok(active)
        })?;
        drop(apps);
        if active {
            self.drive_standing_reconciliation();
        }
        Ok(())
    }

    /// Deprovisions the user `subject` in one commit: deactivates it,
    /// signs it out everywhere and forgets its name. The groups its
    /// provider claims stay recorded, so a later sign-in still moves them.
    fn deprovision_user(&self, subject: &FederatedSubject) -> Result<(), Error> {
        let principal_key = subject.principal_key();
        let mut apps = self.applications()?;
        self.0
            .home
            .govern(|g| {
                let stored = g.record::<FederatedUser>(&key(&principal_key)?)?;
                let Some(mut user) = stored.filter(|u| u.user_name.is_some()) else {
                    return Err(Error::NotProvisioned);
                };
                set_standing(g, &principal_key, false)?;
                if let Some(old) = user.user_name.take() {
                    g.delete_record::<FederatedName>(&key(&name_key(
                        subject.provider(),
                        old.as_str(),
                    ))?)?;
                }
                g.put_record(user)?;
                propagate(&mut apps, &principal_key, false)
            })
            .map(|(answer, _)| answer)
    }

    /// The members of group `name` at `provider`, if its SCIM client
    /// created it.
    pub(crate) fn scim_group(
        &self,
        provider: &str,
        name: &str,
    ) -> Result<Option<Vec<FederatedSubject>>, Error> {
        let stored: Option<FederatedGroup> = self
            .session()?
            .read_rec(&key(&group_key(provider, name))?)?;
        Ok(stored.map(|g| {
            (g.members.iter())
                .filter_map(|m| FederatedSubject::from_principal_key(m.as_bytes()))
                .collect()
        }))
    }

    /// Creates group `name` at `provider` (`create`), edits the members of
    /// the one its SCIM client created, or (`edits` is `None`) deletes it.
    /// Every member must be a user of the same provider this home knows.
    /// A member removed here stays one while its provider's sign-ins
    /// claim the group.
    pub(crate) fn provision_group(
        &self,
        provider: &str,
        name: &str,
        edits: Option<&[MembersEdit]>,
        create: bool,
    ) -> Result<(), Error> {
        let group = group_key(provider, name);
        let _: BoundedString<GROUP> =
            BoundedString::new(name).map_err(|_| Error::ProvisioningRefused)?;
        if name.is_empty() {
            return Err(Error::ProvisioningRefused);
        }
        self.0
            .home
            .govern(|g| {
                let stored = g.record::<FederatedGroup>(&key(&group)?)?;
                match (create, &stored) {
                    (true, Some(_)) => return Err(Error::AlreadyProvisioned),
                    (false, None) => return Err(Error::NotProvisioned),
                    _ => {}
                }
                let before = stored.map(|g| g.members).unwrap_or_default();
                let mut edited: BTreeSet<FederatedSubject> = (before.iter())
                    .filter_map(|m| FederatedSubject::from_principal_key(m.as_bytes()))
                    .collect();
                for edit in edits.into_iter().flatten() {
                    match edit {
                        MembersEdit::Add(added) => edited.extend(added.iter().cloned()),
                        MembersEdit::Remove(removed) => edited.retain(|m| !removed.contains(m)),
                        MembersEdit::Replace(members) => edited.clone_from(members),
                    }
                }
                if edits.is_none() {
                    edited.clear();
                }
                let mut after = BTreeSet::new();
                for member in &edited {
                    let principal_key = member.principal_key();
                    let known = g.record::<FederatedUser>(&key(&principal_key)?)?.is_some();
                    if member.provider() != provider || !known {
                        return Err(Error::ProvisioningRefused);
                    }
                    after.insert(bytes::<{ super::records::PRINCIPAL_KEY }>(&principal_key)?);
                }
                if after.len() > MEMBERS {
                    return Err(Error::ProvisioningRefused);
                }
                let group_id = g.principal_id(&group);
                for member in after.difference(&before) {
                    g.set_member(g.principal_id(member.as_bytes()), group_id, true)?;
                }
                for member in before.difference(&after) {
                    let claimed = g.record::<FederatedUser>(&key(member.as_bytes())?)?;
                    let claims = |u: &FederatedUser| u.claimed.iter().any(|c| c.as_str() == name);
                    if !claimed.as_ref().is_some_and(claims) {
                        g.set_member(g.principal_id(member.as_bytes()), group_id, false)?;
                    }
                }
                match edits {
                    Some(_) => g.put_record(FederatedGroup {
                        principal: bytes(&group)?,
                        members: after,
                    }),
                    None => g.delete_record::<FederatedGroup>(&key(&group)?),
                }?;
                Ok(())
            })
            .map(|(answer, _)| answer)
    }
}
