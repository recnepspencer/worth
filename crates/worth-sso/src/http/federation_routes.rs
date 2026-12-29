//! The `/auth/federation` routes: signing in at an external OpenID
//! provider. `start/<id>` sends the browser to provider `id` with a state,
//! nonce and S256 PKCE challenge; `callback/<id>` redeems the code it
//! returns, verifies the ID token and signs the provider's user in with a
//! native session. Both wait on the provider, so both run on worker
//! threads and stop when the request's token is cancelled.
use super::{
    reply::{cookie_named, redirect, with_cookie, Reply},
    Sso,
};
use crate::{
    grant::FederationState,
    identity::Provider,
    rp::{header, verify_id_token, Expected, FederatedSubject, FederationMapping, ProviderKeys},
    wire::{
        form::{encode, Form},
        json::Json,
    },
    Error,
};
use aws_lc_rs::digest::{digest, SHA256};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use http::{header::SET_COOKIE, request::Parts, HeaderValue};
use std::time::Duration;
use worth_http::append_query_param;
use worth_query_host::CancellationToken;

pub(super) const START: &str = "/auth/federation/start/*";
pub(super) const CALLBACK: &str = "/auth/federation/callback/*";
/// The cookie binding a callback to the browser that began its sign-in.
const STATE_COOKIE: &str = "worth_sso_rp";

/// The provider the route's last segment names, and its keys.
fn provider<'a>(sso: &'a Sso, parts: &Parts) -> Result<(Provider, &'a ProviderKeys), Error> {
    let id = parts.uri.path().rsplit('/').next().unwrap_or_default();
    let keys = sso.keys.as_ref().ok_or(Error::FederationRefused)?;
    Ok((sso.idp.provider(id)?, keys))
}

fn callback_uri(sso: &Sso, id: &str) -> String {
    format!("{}/auth/federation/callback/{id}", sso.config.issuer)
}

pub(super) fn start(sso: &Sso, parts: &Parts, cancel: &CancellationToken) -> Reply {
    let (provider, keys) = provider(sso, parts)?;
    let published = keys.published(&provider.issuer, sso.idp.now()?, None, cancel)?;
    let (state, pending) = sso.idp.begin_federation(&provider.id)?;
    let state = state.to_wire();
    let challenge = URL_SAFE_NO_PAD.encode(digest(&SHA256, pending.verifier.as_bytes()));
    let params = [
        ("response_type", "code"),
        ("client_id", &*provider.client_id),
        ("redirect_uri", &callback_uri(sso, &provider.id)),
        ("scope", "openid profile email"),
        ("state", &state),
        ("nonce", &pending.nonce),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
    ];
    let url = (params.iter()).fold(published.authorize.to_string(), |url, (name, value)| {
        append_query_param(&url, name, value)
    });
    // Lax, so the provider's top-level redirect back carries it.
    // Round up to whole cookie seconds. The home checks the exact deadline.
    let seconds = sso.config.lifetimes.transaction.get().div_ceil(1_000_000);
    let line = format!(
        "{STATE_COOKIE}={}; Path=/auth/federation; HttpOnly; Secure; SameSite=Lax; Max-Age={seconds}",
        *state
    );
    let mut response = redirect(&url)?;
    let line = HeaderValue::from_str(&line).map_err(|_| Error::FederationRefused)?;
    response.headers_mut().insert(SET_COOKIE, line);
    Ok(response)
}

pub(super) fn callback(sso: &Sso, parts: &Parts, cancel: &CancellationToken) -> Reply {
    let (provider, keys) = provider(sso, parts)?;
    let query = parts.uri.query().unwrap_or_default().as_bytes();
    let query = Form::parse(query).ok_or(Error::FederationRefused)?;
    let field = |name| query.get(name).ok_or(Error::FederationRefused);
    let (code, state) = (field("code")?, field("state")?);
    if cookie_named(parts, STATE_COOKIE)? != state {
        return Err(Error::FederationRefused);
    }
    let pending = sso
        .idp
        .take_federation(&provider.id, &FederationState::from_wire(state)?)?;
    let published = keys.published(&provider.issuer, sso.idp.now()?, None, cancel)?;
    let form = [
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", &callback_uri(sso, &provider.id)),
        ("client_id", &provider.client_id),
        ("code_verifier", &pending.verifier),
    ];
    let form: Vec<String> = (form.iter())
        .map(|(name, value)| format!("{name}={}", encode(value)))
        .collect();
    let answer = keys.call(&published.token, Some(&form.join("&")), cancel)?;
    let answer = Json::parse(&answer).ok_or(Error::FederationRefused)?;
    let text = |name| answer.get(name).and_then(Json::as_str);
    let id_token = text("id_token").ok_or(Error::FederationRefused)?;
    let (alg, kid) = header(id_token, &provider.algs)?;
    let published = keys.published(&provider.issuer, sso.idp.now()?, Some(&kid), cancel)?;
    let key = published.keys.get(&kid).ok_or(Error::FederationRefused)?;
    let expected = Expected {
        issuer: &provider.issuer,
        client_id: &provider.client_id,
        nonce: &pending.nonce,
        now: sso.idp.now()?,
        access_token: text("access_token"),
    };
    let claims = verify_id_token(id_token, alg, key, &expected)?;
    let sub = claims.get("sub").and_then(Json::as_str);
    let subject = FederatedSubject::new(&provider.id, sub.ok_or(Error::FederationRefused)?)?;
    let groups = match provider.group_claim.as_deref().map(|c| claims.get(c)) {
        Some(Some(Json::Array(names))) => (names.iter())
            .map(|n| n.as_str().map(Into::into).ok_or(Error::FederationRefused))
            .collect::<Result<_, _>>()?,
        Some(Some(_)) => return Err(Error::FederationRefused),
        Some(None) | None => Vec::new(),
    };
    let principal_key = subject.principal_key();
    sso.idp
        .admit_federated(&provider, &FederationMapping::new(subject, groups))?;
    let ttls = (sso.config.ttl, sso.config.refresh_ttl);
    let (cookie, _) = (sso.idp).sign_in_browser(&principal_key, &sso.config.audience, ttls)?;
    let lifetime: Duration = sso.config.refresh_ttl;
    with_cookie(redirect(&sso.config.login_ui), &cookie.to_wire(), lifetime)
}
