//! The identity home: the durable owner of signing keys, subjects, session
//! families and spent grants. Its state lives in home records and program
//! nonces, which no branch undo, checkout or fork rewinds, so rolling back
//! an application never returns an ended session or a used grant.
mod authenticator;
mod browser;
mod codes;
mod federation;
mod isolated;
mod keys;
mod ledger;
mod lifetimes;
mod oidc;
mod passkeys;
mod program;
mod provisioning;
mod records;
mod recovery;
mod restored;
mod revocation;
mod roster;
mod sessions;
mod stepup;
mod subjects;
mod totp;
mod watermark;
mod workloads;

pub use crate::webauthn::ceremony::PasskeyAssertion;
pub(crate) use authenticator::bearer;
pub use authenticator::SsoAuthenticator;
pub(crate) use browser::BrowserAccess;
pub(crate) use federation::Provider;
pub use isolated::IsolatedIdentityHome;
pub use keys::KeyCustody;
pub use lifetimes::SsoLifetimePolicy;
pub(crate) use oidc::AuthRequest;
pub(crate) use passkeys::{random, REGISTER, SIGN_IN, STEP_UP};
pub use program::Identity;
pub use provisioning::ScimUserWrite;
pub(crate) use provisioning::{MembersEdit, ScimUser};
pub use records::{RevocationWatermark, Watermark};
pub use restored::RestoredIdentity;
pub(crate) use revocation::Login;
pub use revocation::RevocationView;
pub use sessions::{IssuedSession, SubjectAuth};
pub use stepup::{step_up_challenge, SsoStepUpAuthenticator, StepUpAssertion, StepUpCredential};
pub use subjects::SubjectId;
pub(crate) use subjects::{hex, unhex};
pub use totp::{TotpAlg, TotpEnrollment};
pub use watermark::{watermark_page_stream, watermark_stream, IdentityWorker};
pub use workloads::WorkloadToken;

use crate::{codec::TokenVerifier, policy::TokenPolicy, ring::HybridKeyRing, Error};
use keys::{open_ring, Unsealed};
use program::{IdentityStore, Record};
use std::sync::Arc;
use worth_query_decl::{Ability, EntityId, Rights, Timestamp};
use worth_query_host::{Draft, Grant, GrantTarget, Home, Run, Session, MAIN};
use worth_query_ops::{OpsHome, StandingBindings};

/// The principal the identity home writes as.
const SERVICE: &[u8] = b"worth.sso.service";

/// Issues, rotates and ends sessions, and keeps the keys that sign them.
/// Every decision it makes reads the home's committed state in the attempt
/// that acts on it, so any number of handles on one home agree.
#[derive(Clone)]
pub struct IdentityHome(Arc<Inner>);

struct Inner {
    home: Home<IdentityStore>,
    /// The same open home as applications name it, for its network service.
    face: Home<Identity>,
    service: EntityId,
    custody: KeyCustody,
    ring: HybridKeyRing,
    unsealed: Arc<Unsealed>,
    revocations: RevocationView,
    lifetimes: SsoLifetimePolicy,
}

impl IdentityHome {
    /// Opens the identity kept in `face`, creating its first signing key
    /// under `custody` when it has none.
    pub fn open(face: Home<Identity>, custody: KeyCustody) -> Result<Self, Error> {
        Self::open_with_lifetimes(face, custody, SsoLifetimePolicy::default())
    }

    /// Configure issuance before opening the home or creating signing keys.
    pub fn open_with_lifetimes(
        face: Home<Identity>,
        custody: KeyCustody,
        lifetimes: SsoLifetimePolicy,
    ) -> Result<Self, Error> {
        lifetimes.validate()?;
        let home = face.behind::<IdentityStore>()?;
        let service = home.govern(|tx| tx.set_principal(SERVICE, true))?.0;
        let rights = [
            Ability::Enter,
            Ability::Commit,
            Ability::Read,
            Ability::Write,
            Ability::Reveal,
        ];
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(SERVICE),
                service,
                Rights::of(&rights),
                GrantTarget::Branch(MAIN),
            ))
        })?;
        // The watermark is the one row the identity home writes.
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"worth.sso.service.watermark"),
                service,
                Rights::of(&[Ability::Read, Ability::Write]),
                GrantTarget::Scope(watermark::WATERMARK_SCOPE),
            ))
        })?;
        let (ring, unsealed) = open_ring(&home, service, &custody)?;
        let revocations = RevocationView::new(home.clone(), service);
        Ok(Self(Arc::new(Inner {
            home,
            face,
            service,
            custody,
            ring,
            unsealed,
            revocations,
            lifetimes,
        })))
    }

    /// The ring that signs this home's tokens, as the home stores it. It
    /// changes only through the home.
    pub fn ring(&self) -> &HybridKeyRing {
        &self.0.ring
    }

    /// Verifies tokens for `audience` under `policy`.
    pub fn verifier(&self, policy: TokenPolicy, audience: &str) -> TokenVerifier {
        self.0.ring.verifier(policy, audience)
    }

    /// Admits requests to a front door for `audience`: a token that
    /// verifies, of a session family still active.
    pub fn authenticator(&self, policy: TokenPolicy, audience: &str) -> SsoAuthenticator {
        SsoAuthenticator::new(self.verifier(policy, audience), self.0.revocations.clone())
    }

    /// Whether the home's families are ended, read from the home on every
    /// ask.
    pub fn revocations(&self) -> &RevocationView {
        &self.0.revocations
    }

    /// The principal this home reads and writes as, to inspect a restored
    /// copy with [`RestoredIdentity`].
    pub fn service_principal(&self) -> EntityId {
        self.0.service
    }

    pub(crate) fn now(&self) -> Result<Timestamp, Error> {
        Ok(self.0.home.clock()?)
    }

    /// The applications bound to this home, locked: one list for every
    /// handle opened on the home, so a standing change made through one
    /// reaches an application bound through another. Hold it from a
    /// standing change's commit to its publication, and from a binding's
    /// catch-up to its joining the list.
    fn applications(&self) -> Result<StandingBindings<'_>, Error> {
        Ok(OpsHome::new(&self.0.home).lock_standing_bindings()?)
    }

    fn session(&self) -> Result<Session<IdentityStore>, Error> {
        Ok(self.0.home.session(self.0.service)?)
    }

    fn act<R>(
        &self,
        write: impl FnMut(&mut Draft<'_, IdentityStore, Record>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        act(&self.session()?, write)
    }
}

/// Runs `write` as the identity home's action, rerun when a commit changes
/// what an attempt read. A refusal `write` returns lands nothing.
fn act<R>(
    session: &Session<IdentityStore>,
    mut write: impl FnMut(&mut Draft<'_, IdentityStore, Record>) -> Result<R, Error>,
) -> Result<R, Error> {
    let acted = session
        .try_act::<_, _, Error>(Run::fresh(session.principal(), Record {}), |draft, _| {
            write(draft)
        })?;
    Ok(acted.executed()?.0)
}
