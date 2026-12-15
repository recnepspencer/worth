//! The identity home's side of inbound federation: the providers it
//! accepts, the sign-ins sent to them, and the standing and groups of the
//! principals they name.
//!
//! Standing changes run under one lock: a sign-in registers a principal
//! it finds unknown, so without the lock a deactivation landing between
//! that look and the registration would be undone by it.
use super::{
    ledger::Ledger,
    passkeys::random,
    records::{
        bytes, key, FederatedGroup, FederatedTx, FederatedUser, Federation, GROUP, MEMBERS,
        USED_FEDERATION,
    },
    sessions::after,
    IdentityHome,
};
use crate::{
    grant::FederationState,
    policy::InteropAlg,
    rp::{
        group_key, provider_id_is_valid, FederatedSubject, FederationMapping, OidcProviderConfig,
    },
    Error,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::{
    collections::BTreeSet,
    sync::{MutexGuard, PoisonError},
};
use worth_query_decl::BoundedString;
use worth_query_host::{PrincipalId, PrincipalStatus};

/// How long a sign-in waits at its provider, in microseconds.
const TX_TTL: u64 = 600_000_000;

const ALGS: [InteropAlg; 2] = [InteropAlg::EdDsa, InteropAlg::Es256];

/// A provider this home accepts sign-ins from.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub(crate) struct Provider {
    pub id: Box<str>,
    pub issuer: Box<str>,
    pub client_id: Box<str>,
    pub algs: Vec<InteropAlg>,
    pub group_claim: Option<Box<str>>,
}

/// What a sign-in sent to a provider must see again when it returns.
// v2-guard: plain-data
#[derive(Debug)]
pub(crate) struct Pending {
    pub nonce: String,
    pub verifier: String,
}

fn text<const N: usize>(text: &str) -> Result<BoundedString<N>, Error> {
    BoundedString::new(text).map_err(|_| Error::FederationRefused)
}

fn secret() -> Result<String, Error> {
    Ok(URL_SAFE_NO_PAD.encode(random::<32>()?))
}

/// The claimed groups `names` as stored, refused past the bounds.
fn group_names(names: &[Box<str>]) -> Result<BTreeSet<BoundedString<GROUP>>, Error> {
    let names: BTreeSet<_> = names.iter().map(|n| text(n)).collect::<Result<_, _>>()?;
    if names.len() > MEMBERS || names.iter().any(|n| n.as_str().is_empty()) {
        return Err(Error::FederationRefused);
    }
    Ok(names)
}

impl IdentityHome {
    /// Accepts sign-ins from the provider `config` describes. An id stays
    /// bound to the issuer it was first registered with, since it is part
    /// of every principal key the provider names; registering it again
    /// with that issuer replaces the rest.
    pub fn register_federation(&self, config: OidcProviderConfig<'_>) -> Result<(), Error> {
        let algs = config.allowed_algs;
        let https =
            config.issuer.starts_with("https://") && !config.issuer.contains(char::is_whitespace);
        if !provider_id_is_valid(config.id)
            || !https
            || config.client_id.is_empty()
            || algs.is_empty()
        {
            return Err(Error::FederationRefused);
        }
        let row = Federation {
            id: bytes(config.id.as_bytes())?,
            issuer: text(config.issuer)?,
            client_id: text(config.client_id)?,
            algs: ALGS
                .iter()
                .enumerate()
                .filter(|(_, alg)| algs.contains(alg))
                .fold(0, |bits, (bit, _)| bits | 1 << bit),
            group_claim: config.group_claim.map(text).transpose()?,
        };
        self.act(|w| {
            let stored = w.record::<Federation>(&key(config.id.as_bytes())?)?;
            if stored.is_some_and(|s| s.issuer.as_str() != config.issuer) {
                return Err(Error::FederationRefused);
            }
            Ok(w.put_record(row.clone())?)
        })
    }

    /// The registered provider `id`.
    pub(crate) fn provider(&self, id: &str) -> Result<Provider, Error> {
        let row = self.session()?.read::<Federation>(&key(id.as_bytes())?)?;
        let row = row.ok_or(Error::FederationRefused)?;
        Ok(Provider {
            id: id.into(),
            issuer: row.issuer.as_str().into(),
            client_id: row.client_id.as_str().into(),
            algs: (ALGS.iter().enumerate())
                .filter(|(bit, _)| row.algs & 1 << bit != 0)
                .map(|(_, alg)| *alg)
                .collect(),
            group_claim: row.group_claim.map(|c| c.as_str().into()),
        })
    }

    /// Holds a sign-in at `provider` for ten minutes, under its `state`.
    pub(crate) fn begin_federation(
        &self,
        provider: &str,
    ) -> Result<(FederationState, Pending), Error> {
        let state = FederationState::draw()?;
        let pending = Pending {
            nonce: secret()?,
            verifier: secret()?,
        };
        let row = FederatedTx {
            state: bytes(&state.digest())?,
            provider: text(provider)?,
            nonce: text(&pending.nonce)?,
            verifier: text(&pending.verifier)?,
            expires_at: after(self.now()?, TX_TTL)?,
        };
        self.act(|w| Ok(w.put_record(row.clone())?))?;
        Ok((state, pending))
    }

    /// Ends the sign-in `state` holds, once, when it went to `provider`
    /// and has not expired.
    pub(crate) fn take_federation(
        &self,
        provider: &str,
        state: &FederationState,
    ) -> Result<Pending, Error> {
        let digest = state.digest();
        self.act(|w| {
            let row = w.record::<FederatedTx>(&key(&digest)?)?;
            let row = row.ok_or(Error::FederationRefused)?;
            let live = row.provider.as_str() == provider && self.now()? < row.expires_at;
            if !live || !w.spend_nonce(USED_FEDERATION, &digest)? {
                return Err(Error::FederationRefused);
            }
            w.delete_record::<FederatedTx>(&key(&digest)?)?;
            Ok(Pending {
                nonce: row.nonce.as_str().into(),
                verifier: row.verifier.as_str().into(),
            })
        })
    }

    /// The principal an external provider's user is, and its standing.
    /// Only a [`FederatedSubject`] names one, never an email address:
    ///
    /// ```compile_fail,E0308
    /// fn principal(idp: &worth_sso::IdentityHome) {
    ///     let _ = idp.federated_principal("alice@example.com");
    /// }
    /// ```
    ///
    /// ```
    /// fn principal(idp: &worth_sso::IdentityHome, claims: &worth_sso::TokenClaims) {
    ///     if let Some(user) = worth_sso::FederatedSubject::from_principal_key(&claims.principal_key) {
    ///         let _ = idp.federated_principal(&user);
    ///     }
    /// }
    /// ```
    pub fn federated_principal(
        &self,
        subject: &FederatedSubject,
    ) -> Result<(PrincipalId, PrincipalStatus), Error> {
        Ok(self
            .0
            .home
            .governance()
            .find_principal(&subject.principal_key())?)
    }

    /// The standing of the principal `principal_key` names.
    pub(crate) fn standing_of(&self, principal_key: &[u8]) -> Result<PrincipalStatus, Error> {
        Ok(self.0.home.governance().find_principal(principal_key)?.1)
    }

    pub(super) fn standing(&self) -> MutexGuard<'_, ()> {
        self.0
            .standing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Admits the user a verified sign-in names: registers it when it is
    /// new, refuses it once deactivated, and, when `provider` syncs
    /// groups, moves its memberships to the groups the sign-in claims.
    pub(crate) fn admit_federated(
        &self,
        provider: &Provider,
        mapping: &FederationMapping,
    ) -> Result<(), Error> {
        let principal_key = mapping.subject().principal_key();
        // Read before anything is registered, so a sign-in refused for its
        // groups leaves no principal behind.
        let claimed = (provider.group_claim.as_ref())
            .map(|_| group_names(mapping.groups()))
            .transpose()?;
        let _standing = self.standing();
        let g = self.0.home.governance();
        let principal = match g.find_principal(&principal_key)? {
            (principal, PrincipalStatus::Active) => principal,
            (_, PrincipalStatus::Suspended) => return Err(Error::PrincipalSuspended),
            (_, PrincipalStatus::Unknown) => g.register_principal(&principal_key)?,
        };
        let Some(claimed) = claimed else {
            return Ok(());
        };
        let stored = self
            .session()?
            .read::<FederatedUser>(&key(&principal_key)?)?;
        let before = stored
            .as_ref()
            .map(|u| u.claimed.clone())
            .unwrap_or_default();
        for name in claimed.difference(&before) {
            g.add_member(
                principal,
                g.find_principal(&group_key(&provider.id, name.as_str()))?.0,
            )?;
        }
        for name in before.difference(&claimed) {
            self.leave_unless_provisioned(&provider.id, name.as_str(), &principal_key)?;
        }
        // Recorded after the memberships move, so a crash between them
        // repeats the move at the next sign-in.
        self.act(|w| {
            let user = w.record::<FederatedUser>(&key(&principal_key)?)?;
            Ok(w.put_record(FederatedUser {
                claimed: claimed.clone(),
                ..user.unwrap_or(FederatedUser {
                    principal: bytes(&principal_key)?,
                    user_name: None,
                    claimed: BTreeSet::new(),
                })
            })?)
        })
    }

    /// Removes `member` from group `name` at `provider`, unless SCIM made
    /// it a member: a membership stands while either source gives it.
    pub(super) fn leave_unless_provisioned(
        &self,
        provider: &str,
        name: &str,
        member: &[u8],
    ) -> Result<(), Error> {
        let group = group_key(provider, name);
        let stored = self.session()?.read::<FederatedGroup>(&key(&group)?)?;
        if stored.is_some_and(|s| s.members.iter().any(|m| m.as_bytes() == member)) {
            return Ok(());
        }
        let g = self.0.home.governance();
        Ok(g.remove_member(g.find_principal(member)?.0, g.find_principal(&group)?.0)?)
    }

    /// Activates the principal `principal_key` names, or deactivates it and
    /// signs it out everywhere: none of its sessions stands again, even if
    /// it is reactivated. The caller holds [`Self::standing`].
    ///
    /// Deactivating first is what closes a racing sign-in: one that saw
    /// the principal active read the sign-out count before the sign-out,
    /// so the sign-out either ends its family or makes it run again.
    pub(super) fn set_standing(&self, principal_key: &[u8], active: bool) -> Result<(), Error> {
        let g = self.0.home.governance();
        if active {
            g.register_principal(principal_key)?;
            return Ok(());
        }
        g.deactivate_principal(g.find_principal(principal_key)?.0)?;
        self.sign_out_key(principal_key)
    }
}
