//! The identity home's side of inbound federation: the providers it
//! accepts, the sign-ins sent to them, and the standing and groups of the
//! principals they name.
//!
//! Each standing change is one governance transaction that reads the
//! standing it decides on: a sign-in registers a principal it finds
//! unknown, and a deactivation landing meanwhile runs it again, refused.
use super::{
    ledger::RecordReader,
    passkeys::random,
    program::IdentityStore,
    records::{
        bytes, key, FederatedGroup, FederatedTx, FederatedUser, Federation, CLIENT, GROUP, MEMBERS,
        PROVIDER, URI, USED_FEDERATION,
    },
    sessions::after,
    subjects::standing,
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
use std::collections::BTreeSet;
use worth_query_decl::{BoundedString, EntityId, InlineBytes, Timestamp};
use worth_query_host::{Draft, GovernanceTx, PrincipalStatus, Run};
use worth_query_ops::{OpsDraftAdvancedExt, OpsGovernanceWriteExt, OpsHome};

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

#[worth_query_host::action(name = "worth.sso.register_federation", writes(Federation))]
pub(crate) fn register_federation_action(
    w: &mut Draft<'_, IdentityStore, RegisterFederationAction>,
    id: InlineBytes<PROVIDER>,
    issuer: BoundedString<URI>,
    client_id: BoundedString<CLIENT>,
    algs: u8,
    group_claim: Option<BoundedString<GROUP>>,
) -> Result<(), Error> {
    let stored = w.record::<Federation>(&id)?;
    if stored.is_some_and(|s| s.issuer != issuer) {
        return Err(Error::FederationRefused);
    }
    w.put_record(Federation {
        id,
        issuer,
        client_id,
        algs,
        group_claim,
    })?;
    Ok(())
}

// SAFETY: `BeginFederationAction` MUST remain unkeyed (`Run::fresh` without
// `with_request_key`) because its input carries the ephemeral PKCE verifier
// and OIDC nonce, which must never be hashed into durable keyed-request digests.
#[worth_query_host::action(name = "worth.sso.begin_federation", writes(FederatedTx))]
pub(crate) fn begin_federation_action(
    w: &mut Draft<'_, IdentityStore, BeginFederationAction>,
    state_digest: InlineBytes<48>,
    provider: BoundedString<PROVIDER>,
    nonce: BoundedString<64>,
    verifier: BoundedString<64>,
    expires_at: Timestamp,
) -> Result<(), Error> {
    w.write_expiring_record(
        FederatedTx {
            state: state_digest,
            provider,
            nonce,
            verifier,
            expires_at,
        },
        expires_at,
    )?;
    Ok(())
}

#[worth_query_host::action(name = "worth.sso.take_federation", writes(FederatedTx))]
pub(crate) fn take_federation_action(
    w: &mut Draft<'_, IdentityStore, TakeFederationAction>,
    provider: BoundedString<PROVIDER>,
    state_digest: InlineBytes<48>,
) -> Result<Pending, Error> {
    let row = w
        .record::<FederatedTx>(&state_digest)?
        .ok_or(Error::FederationRefused)?;
    let live = row.provider == provider && w.now()? < row.expires_at;
    if !live || !w.spend_nonce(USED_FEDERATION, state_digest.as_bytes())? {
        return Err(Error::FederationRefused);
    }
    w.delete_record::<FederatedTx>(&state_digest)?;
    Ok(Pending {
        nonce: row.nonce.as_str().into(),
        verifier: row.verifier.as_str().into(),
    })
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
        self.session()?
            .act(Run::fresh(RegisterFederationAction {
                id: bytes(config.id.as_bytes())?,
                issuer: text(config.issuer)?,
                client_id: text(config.client_id)?,
                algs: InteropAlg::encode_bits(algs),
                group_claim: config.group_claim.map(text).transpose()?,
            }))?
            .executed()?;
        Ok(())
    }

    /// The registered provider `id`.
    pub(crate) fn provider(&self, id: &str) -> Result<Provider, Error> {
        let row: Federation = self
            .session()?
            .read_rec(&key(id.as_bytes())?)?
            .ok_or(Error::FederationRefused)?;
        Ok(Provider {
            id: id.into(),
            issuer: row.issuer.as_str().into(),
            client_id: row.client_id.as_str().into(),
            algs: InteropAlg::decode_bits(row.algs),
            group_claim: row.group_claim.map(|c| c.as_str().into()),
        })
    }

    /// Holds a sign-in at `provider` for the configured transaction lifetime, under its `state`.
    pub(crate) fn begin_federation(
        &self,
        provider: &str,
    ) -> Result<(FederationState, Pending), Error> {
        let state = FederationState::draw()?;
        let pending = Pending {
            nonce: secret()?,
            verifier: secret()?,
        };
        let expires_at = after(self.now()?, self.0.lifetimes.transaction.get())?;
        self.session()?
            .act(Run::fresh(BeginFederationAction {
                state_digest: bytes(&state.digest())?,
                provider: text(provider)?,
                nonce: text(&pending.nonce)?,
                verifier: text(&pending.verifier)?,
                expires_at,
            }))?
            .executed()?;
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
        Ok(self
            .session()?
            .act(Run::fresh(TakeFederationAction {
                provider: text(provider)?,
                state_digest: bytes(&digest)?,
            }))?
            .executed()?
            .0)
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
    ) -> Result<(EntityId, PrincipalStatus), Error> {
        Ok(OpsHome::new(&self.0.home)
            .governance()
            .find_principal(&subject.principal_key())?)
    }

    /// Attest a verified pre-join identity on the application's owner
    /// authority. Call only after establishing common ownership. Resolve
    /// the stable provider and subject key in the *application* directory,
    /// never an email, display name or identity-home entity id.
    pub fn link_federated_author<P: worth_query_decl::WorthProgram>(
        &self,
        app: &worth_query_host::Home<P>,
        local: EntityId,
        subject: &FederatedSubject,
    ) -> Result<(), Error> {
        if self.federated_principal(subject)?.1 == PrincipalStatus::Unknown {
            return Err(Error::NotProvisioned);
        }
        let ops = OpsHome::new(app);
        let g = ops.governance();
        let (federated, _) = g.find_principal(&subject.principal_key())?;
        Ok(app
            .govern(|tx| tx.link_principals(local, federated))
            .map(|_| ())?)
    }

    /// The standing of the principal `principal_key` names.
    pub(crate) fn standing_of(&self, principal_key: &[u8]) -> Result<PrincipalStatus, Error> {
        Ok(OpsHome::new(&self.0.home)
            .governance()
            .find_principal(principal_key)?
            .1)
    }

    /// Whether the principal `principal_key` names is active.
    pub(super) fn is_active(&self, principal_key: &[u8]) -> Result<bool, Error> {
        Ok(self.standing_of(principal_key)? == PrincipalStatus::Active)
    }

    /// Admits the user a verified sign-in names: registers it when it is
    /// new, refuses it once deactivated, and, when `provider` syncs
    /// groups, moves its memberships to the groups the sign-in claims, all
    /// in one commit.
    pub(crate) fn admit_federated(
        &self,
        provider: &Provider,
        mapping: &FederationMapping,
    ) -> Result<(), Error> {
        let principal_key = mapping.subject().principal_key();
        let claimed = (provider.group_claim.as_ref())
            .map(|_| group_names(mapping.groups()))
            .transpose()?;
        self.0
            .home
            .govern(|g| {
                let principal = match standing(g, &principal_key)? {
                    (principal, PrincipalStatus::Active) => principal,
                    (_, PrincipalStatus::Suspended) => return Err(Error::PrincipalSuspended),
                    (_, PrincipalStatus::Unknown) => g.set_principal(&principal_key, true)?,
                };
                let Some(claimed) = &claimed else {
                    return Ok(());
                };
                let stored = g.record::<FederatedUser>(&key(&principal_key)?)?;
                let before = (stored.as_ref())
                    .map(|u| u.claimed.clone())
                    .unwrap_or_default();
                for name in claimed.difference(&before) {
                    let group = g.principal_id(&group_key(&provider.id, name.as_str()));
                    g.set_member(principal, group, true)?;
                }
                for name in before.difference(claimed) {
                    leave_unless_provisioned(g, &provider.id, name.as_str(), &principal_key)?;
                }
                Ok(g.put_record(FederatedUser {
                    claimed: claimed.clone(),
                    ..stored.unwrap_or(FederatedUser {
                        principal: bytes(&principal_key)?,
                        user_name: None,
                        claimed: BTreeSet::new(),
                    })
                })?)
            })
            .map(|(answer, _)| answer)
    }
}

/// Removes `member` from group `name` at `provider` in this transaction,
/// unless SCIM made it a member: a membership stands while either source
/// gives it.
pub(super) fn leave_unless_provisioned(
    g: &mut GovernanceTx<'_, IdentityStore>,
    provider: &str,
    name: &str,
    member: &[u8],
) -> Result<(), Error> {
    let group = group_key(provider, name);
    let stored = g.record::<FederatedGroup>(&key(&group)?)?;
    if stored.is_some_and(|s| s.members.iter().any(|m| m.as_bytes() == member)) {
        return Ok(());
    }
    let (member, group) = (g.principal_id(member), g.principal_id(&group));
    Ok(g.set_member(member, group, false)?)
}
