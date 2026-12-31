//! Step-up: a user-verified passkey assertion over a challenge binding the
//! principal, the intent, the coverage and a nonce the home drew, turned
//! into a [`FreshAuthProof`] by the only authenticator that checks it.
use super::{
    ledger::RecordReader,
    passkeys::{answer, credential_key, verify_passkey_assertion, STEP_UP},
    program::IdentityStore,
    records::{bytes, key, Ceremony, Passkey, PRINCIPAL_KEY},
    subjects::require_active,
    IdentityHome, PasskeyAssertion,
};
use crate::{
    webauthn::ceremony::{Demands, RelyingParty},
    Error,
};
use aws_lc_rs::digest::{Context, SHA256};
use std::{
    fmt,
    sync::{Arc, OnceLock},
};
use worth_http::StepUpChallenge;
use worth_query_decl::{EntityId, InlineBytes, Timestamp, WorthBinaryValue, WorthProgram};
use worth_query_host::{Draft, FreshAuthProof, GrantTarget, Home, IntentDigest, Run};
use worth_query_open::FreshAuthIssuer;
use worth_query_ops::{
    AuthenticatedEvent, FreshAuthRequest, FreshAuthenticator, OpsHome, StandingBinding,
};
use worth_value::{decode_admitted, DecodeBudget};

const STEP_UP_DOMAIN: &[u8] = b"worth.sso.stepup.v1\0";

/// The challenge a step-up assertion signs: `SHA-256("worth.sso.stepup.v1\0"
/// || principal key || intent || canonical coverage || nonce)`. The
/// principal key is the subject's directory key, the same in every home.
pub fn step_up_challenge(
    principal_key: &[u8],
    intent: &IntentDigest,
    coverage: &[GrantTarget],
    nonce: &[u8; 32],
) -> [u8; 32] {
    let mut hash = Context::new(&SHA256);
    hash.update(STEP_UP_DOMAIN);
    hash.update(principal_key);
    hash.update(intent.as_bytes());
    hash.update(&StepUpChallenge::canonical_coverage(coverage));
    hash.update(nonce);
    let mut out = [0; 32];
    out.copy_from_slice(hash.finish().as_ref());
    out
}

/// A passkey's answer to one step-up challenge. It is spent by
/// [`prove`](Self::prove), so it never yields a second proof.
#[derive(WorthBinaryValue)]
#[worth(name = "worth.sso.step_up_assertion")]
pub struct StepUpAssertion {
    nonce: [u8; 32],
    assertion: PasskeyAssertion,
}

/// What [`SsoStepUpAuthenticator`] verifies. Only
/// [`StepUpAssertion::prove`] makes one.
pub struct StepUpCredential(StepUpAssertion);

impl StepUpAssertion {
    /// The answer to the challenge drawn with `nonce`.
    pub fn new(nonce: [u8; 32], assertion: PasskeyAssertion) -> Self {
        Self { nonce, assertion }
    }

    /// Reads the binary form `createWorthAuth().stepUp` sends.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        decode_admitted(bytes, DecodeBudget::STORED).map_err(|_| Error::CredentialRefused)
    }

    /// The proof that this assertion authenticates `principal` afresh for
    /// `intent` over `coverage`, or `None` when it does not.
    pub fn prove(
        self,
        issuer: &FreshAuthIssuer<SsoStepUpAuthenticator>,
        principal: EntityId,
        intent: IntentDigest,
        coverage: impl IntoIterator<Item = GrantTarget>,
    ) -> Option<FreshAuthProof> {
        let credential = StepUpCredential(self);
        issuer.issue(&credential, principal, intent, coverage).ok()
    }
}

/// Verifies step-up assertions against the identity home's passkeys,
/// mapping an application's principal to its subject by directory key.
/// Clones share one binding to the application home: an application's
/// fresh-auth policy trusts the issuer before that home opens, so the
/// home is bound afterwards, and until then every assertion is refused.
#[derive(Clone)]
pub struct SsoStepUpAuthenticator {
    idp: IdentityHome,
    rp: RelyingParty,
    device_bound: bool,
    application: Arc<OnceLock<StandingBinding>>,
}

impl IdentityHome {
    /// Construct a passkey verifier from this open identity home. Trust
    /// its issuer in the app policy, then bind the opened application.
    pub fn step_up_authenticator(
        &self,
        rp: RelyingParty,
        device_bound: bool,
    ) -> SsoStepUpAuthenticator {
        SsoStepUpAuthenticator {
            idp: self.clone(),
            rp,
            device_bound,
            application: Arc::default(),
        }
    }
}

impl SsoStepUpAuthenticator {
    /// Bind once per open of the application, before serving SCIM. The
    /// binding first brings the application to the standing the identity
    /// home holds for every principal whose standing it set, so a user
    /// deactivated while the application was closed is suspended there,
    /// with its pending approvals discarded, before anything trusts it;
    /// then later standing changes reach the application by directory key
    /// until it closes. Reopened, it takes a fresh authenticator, bound
    /// again: catching up twice changes nothing. The identity home itself
    /// is refused with [`Error::BindingRefused`], binding nothing: its own
    /// standing changes would otherwise rewrite the principal they change.
    pub fn bind<P: WorthProgram>(&self, app: &Home<P>) -> Result<(), Error> {
        if OpsHome::new(&self.idp.0.home).is_same_open(app) {
            return Err(Error::BindingRefused);
        }
        let mut applications = self.idp.applications()?;
        if self.application.get().is_some() {
            return Err(Error::InvalidConfig);
        }
        let binding = OpsHome::new(app).standing_binding();
        self.idp.catch_up(&binding)?;
        if !applications.register(binding.clone()) {
            return Err(Error::BindingRefused);
        }
        self.application
            .set(binding)
            .map_err(|_| Error::InvalidConfig)
    }
}

impl fmt::Debug for SsoStepUpAuthenticator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SsoStepUpAuthenticator")
            .field("rp", &self.rp)
            .finish_non_exhaustive()
    }
}

impl FreshAuthenticator for SsoStepUpAuthenticator {
    type Credential = StepUpCredential;

    fn authenticate(
        &self,
        request: FreshAuthRequest<'_>,
        credential: &StepUpCredential,
    ) -> Option<AuthenticatedEvent> {
        self.idp.step_up(self, request, &credential.0).ok()
    }
}

#[worth_query_host::action(name = "worth.sso.accept_step_up", writes(Ceremony, Passkey))]
pub(crate) fn accept_step_up_action(
    w: &mut Draft<'_, IdentityStore, AcceptStepUpAction>,
    nonce: InlineBytes<32>,
    credential: InlineBytes<32>,
    expected_subject: InlineBytes<PRINCIPAL_KEY>,
    expected_sign_count: u64,
    new_sign_count: u64,
) -> Result<Timestamp, Error> {
    let now = w.now()?;
    let subject = answer(w, STEP_UP, nonce.as_bytes(), now)?.ok_or(Error::CredentialRefused)?;
    if subject != expected_subject {
        return Err(Error::CredentialRefused);
    }
    let mut passkey = w
        .record::<Passkey>(&credential)?
        .ok_or(Error::CredentialRefused)?;
    if passkey.subject != expected_subject || passkey.sign_count != expected_sign_count {
        return Err(Error::CredentialRefused);
    }
    passkey.sign_count = new_sign_count;
    w.put_record(passkey)?;
    require_active(w, subject.as_bytes())?;
    Ok(now)
}

impl IdentityHome {
    /// Accepts `presented` for exactly `request`, spending its nonce and
    /// advancing the passkey's counter in one commit.
    fn step_up(
        &self,
        by: &SsoStepUpAuthenticator,
        request: FreshAuthRequest<'_>,
        presented: &StepUpAssertion,
    ) -> Result<AuthenticatedEvent, Error> {
        let nonce = presented.nonce;
        let demands = Demands {
            verified: true,
            device_bound: by.device_bound,
        };
        let mut session = self.session()?;
        let ceremony: Ceremony = session
            .read_rec(&key(&nonce)?)?
            .ok_or(Error::CredentialRefused)?;
        let expected_subject = ceremony.subject.ok_or(Error::CredentialRefused)?;
        let application = by.application.get().ok_or(Error::CredentialRefused)?;
        if application.active_principal(expected_subject.as_bytes()) != Some(request.principal) {
            return Err(Error::CredentialRefused);
        }
        let challenge = step_up_challenge(
            expected_subject.as_bytes(),
            &request.intent,
            request.coverage,
            &nonce,
        );
        let credential = credential_key(presented.assertion.credential_id.as_bytes())?;
        let stored: Passkey = session
            .read_rec(&credential)?
            .ok_or(Error::CredentialRefused)?;
        if stored.subject != expected_subject {
            return Err(Error::CredentialRefused);
        }
        let expected_sign_count = stored.sign_count;
        let new_sign_count =
            verify_passkey_assertion(&by.rp, demands, &challenge, &stored, &presented.assertion)?;
        let now = session
            .act(Run::fresh(AcceptStepUpAction {
                nonce: bytes(&nonce)?,
                credential,
                expected_subject,
                expected_sign_count,
                new_sign_count,
            }))?
            .executed()?
            .0;
        let event = u64::from_le_bytes(nonce.first_chunk().copied().unwrap_or_default());
        Ok(AuthenticatedEvent::new(event, now))
    }
}
