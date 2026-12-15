//! The headless `/auth` routes. A browser signs in with a passkey, a
//! one-time password or a recovery code and gets an `HttpOnly` cookie; the
//! cookie mints access tokens, registers passkeys, begins step-ups and
//! finishes the authorizations OAuth clients began.
use super::{
    messages::{
        AuthTxComplete, AuthTxView, BrowserSession, CeremonyChallenge, NewPasskey, RecoveryRedeem,
        Redirect, TotpEnroll, TotpSecret, TotpSignIn,
    },
    reply::{binary, cookie, decode, done, with_cookie, Reply},
    Sso,
};
use crate::{
    grant::TxId,
    identity::{BrowserAccess, PasskeyAssertion, REGISTER, SIGN_IN, STEP_UP},
    webauthn::ceremony::Demands,
    wire::form::{self, Form},
    Error, RecoveryCode, SubjectAuth, TotpAlg,
};
use http::request::Parts;
use std::time::Duration;
use worth_query_decl::BoundedString;
use worth_value::InlineBytes;

fn inline(bytes: &[u8]) -> Result<InlineBytes, Error> {
    Ok(InlineBytes::try_new(bytes.to_vec())?)
}

fn bounded<const N: usize>(text: &str) -> Result<BoundedString<N>, Error> {
    BoundedString::new(text).map_err(|_| Error::ClientRefused)
}

impl Sso {
    fn demands(&self) -> Demands {
        Demands {
            verified: self.config.user_verification,
            device_bound: self.config.device_bound,
        }
    }

    /// The browser session the request's cookie holds, with a fresh
    /// access token.
    fn caller(&self, parts: &Parts) -> Result<BrowserAccess, Error> {
        self.idp.cookie_access(&cookie(parts)?)
    }

    /// The principal key the request's cookie signed in, for a route that
    /// needs no access token and so signs none.
    fn signed_in_key(&self, parts: &Parts) -> Result<Box<[u8]>, Error> {
        self.idp.cookie_subject(&cookie(parts)?)
    }

    fn challenge(&self, challenge: [u8; 32], user: &[u8]) -> Reply {
        binary(&CeremonyChallenge {
            challenge,
            rp_id: bounded(&self.config.rp.id)?,
            user: inline(user)?,
        })
    }

    /// A new browser session for `principal_key`, and its cookie.
    fn signed_in(&self, principal_key: &[u8]) -> Reply {
        let auth = SubjectAuth {
            subject: Self::subject(principal_key)?,
            purpose: None,
            audience: &self.config.audience,
            ttl: self.config.ttl,
            refresh_ttl: self.config.refresh_ttl,
        };
        let (cookie, access) = self.idp.sign_in_browser(auth)?;
        with_cookie(
            session_of(&access),
            &cookie.to_wire(),
            self.config.refresh_ttl,
        )
    }
}

fn session_of(access: &BrowserAccess) -> Reply {
    binary(&BrowserSession {
        principal_key: inline(&access.principal_key)?,
        access_token: bounded(&access.access)?,
        expires_at: access.expires_at,
    })
}

pub(super) fn login_begin(sso: &Sso, _: &Parts, _: &[u8]) -> Reply {
    sso.challenge(sso.idp.begin_ceremony(SIGN_IN, None)?, &[])
}

pub(super) fn login_finish(sso: &Sso, _: &Parts, body: &[u8]) -> Reply {
    let assertion = decode::<PasskeyAssertion>(body)?;
    let subject = sso
        .idp
        .sign_in_with_passkey(&sso.config.rp, sso.demands(), &assertion)?;
    sso.signed_in(&subject)
}

pub(super) fn register_begin(sso: &Sso, parts: &Parts, _: &[u8]) -> Reply {
    let principal_key = sso.signed_in_key(parts)?;
    let challenge = sso.idp.begin_ceremony(REGISTER, Some(&principal_key))?;
    sso.challenge(challenge, &principal_key)
}

pub(super) fn register_finish(sso: &Sso, parts: &Parts, body: &[u8]) -> Reply {
    let principal_key = sso.signed_in_key(parts)?;
    let created = decode::<NewPasskey>(body)?;
    sso.idp.register_passkey(
        &sso.config.rp,
        sso.demands(),
        &principal_key,
        created.attestation_object.as_bytes(),
        created.client_data_json.as_bytes(),
    )?;
    done()
}

pub(super) fn totp_enroll(sso: &Sso, parts: &Parts, body: &[u8]) -> Reply {
    let subject = Sso::subject(&sso.signed_in_key(parts)?)?;
    let alg = if decode::<TotpEnroll>(body)?.sha256 {
        TotpAlg::Sha256
    } else {
        TotpAlg::Sha1
    };
    let enrolled = sso.idp.enroll_totp(subject, alg, &sso.config.rp.id)?;
    binary(&TotpSecret {
        secret: bounded(&enrolled.secret)?,
        uri: bounded(&enrolled.uri)?,
    })
}

pub(super) fn totp_verify(sso: &Sso, _: &Parts, body: &[u8]) -> Reply {
    let presented = decode::<TotpSignIn>(body)?;
    let principal_key = presented.principal_key.as_bytes();
    sso.idp
        .verify_totp(Sso::subject(principal_key)?, presented.code.as_str())?;
    sso.signed_in(principal_key)
}

pub(super) fn recovery_redeem(sso: &Sso, _: &Parts, body: &[u8]) -> Reply {
    let code = RecoveryCode::from_wire(decode::<RecoveryRedeem>(body)?.code.as_str())?;
    let subject = sso.idp.redeem_recovery_code(&code)?;
    sso.signed_in(&subject.principal_key())
}

/// Draws the nonce a step-up assertion binds; the assertion itself is the
/// body of the application route that asked for it.
pub(super) fn step_up_begin(sso: &Sso, parts: &Parts, _: &[u8]) -> Reply {
    let principal_key = sso.signed_in_key(parts)?;
    let nonce = sso.idp.begin_ceremony(STEP_UP, Some(&principal_key))?;
    sso.challenge(nonce, &principal_key)
}

pub(super) fn session(sso: &Sso, parts: &Parts, _: &[u8]) -> Reply {
    session_of(&sso.caller(parts)?)
}

pub(super) fn logout(sso: &Sso, parts: &Parts, _: &[u8]) -> Reply {
    sso.end_family(sso.idp.cookie_family(&cookie(parts)?)?)?;
    with_cookie(done(), "", Duration::ZERO)
}

pub(super) fn tx_view(sso: &Sso, parts: &Parts, _: &[u8]) -> Reply {
    let query = Form::parse(parts.uri.query().unwrap_or_default().as_bytes());
    let tx = query.as_ref().and_then(|query| query.get("id"));
    let request = sso
        .idp
        .pending_authorization(&TxId::from_wire(tx.ok_or(Error::UnknownGrant)?)?)?;
    binary(&AuthTxView {
        client: bounded(&request.client)?,
        scope: bounded(&request.scope)?,
    })
}

/// Gives the waiting authorization a code for the signed-in user, and
/// answers where to send the browser.
pub(super) fn tx_complete(sso: &Sso, parts: &Parts, body: &[u8]) -> Reply {
    let principal_key = sso.signed_in_key(parts)?;
    let tx = TxId::from_wire(decode::<AuthTxComplete>(body)?.tx.as_str())?;
    let request = sso.idp.pending_authorization(&tx)?;
    let client = sso.config.client_named(&request.client)?;
    let auth = SubjectAuth {
        subject: Sso::subject(&principal_key)?,
        purpose: request.purpose,
        audience: &client.audience,
        ttl: sso.config.ttl,
        refresh_ttl: sso.config.refresh_ttl,
    };
    let code = sso.idp.complete_authorization(&tx, auth)?;
    let joiner = if request.redirect_uri.contains('?') {
        '&'
    } else {
        '?'
    };
    let location = format!(
        "{}{joiner}code={}&state={}&iss={}",
        request.redirect_uri,
        *code.to_wire(),
        form::encode(&request.state),
        form::encode(&sso.config.issuer),
    );
    binary(&Redirect {
        location: bounded(&location)?,
    })
}
