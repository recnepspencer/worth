//! The OAuth 2.0 and OpenID Connect routes: discovery, keys, the
//! authorization code flow with S256 PKCE for public clients, refresh,
//! revocation (RFC 7009) and RP-initiated logout.
use super::{
    reply::{done, json, redirect, Reply},
    Sso,
};
use crate::{
    assertion::UnverifiedAssertion,
    identity::{hex, AuthRequest},
    oidc::{discovery as document, id_token, jwks as keys, signed_claims, TokenSubject},
    wire::{form::Form, json as text},
    AuthCode, Error, IssuedSession, RefreshTokenSecret,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use http::{request::Parts, Method};

/// The request's parameters: the form body of a POST, else the query.
fn asked(parts: &Parts, body: &[u8]) -> Result<Form, Error> {
    let text = if parts.method == Method::POST {
        body
    } else {
        parts.uri.query().unwrap_or_default().as_bytes()
    };
    Form::parse(text).ok_or(Error::ClientRefused)
}

fn field<'a>(form: &'a Form, name: &str) -> Result<&'a str, Error> {
    form.get(name).ok_or(Error::ClientRefused)
}

pub(super) fn discovery(sso: &Sso, _: &Parts, _: &[u8]) -> Reply {
    let mut scopes: Vec<&str> = (sso.config.clients.iter())
        .flat_map(|client| client.scopes.iter().map(|(scope, _)| &**scope))
        .chain(["openid"])
        .collect();
    scopes.sort_unstable();
    scopes.dedup();
    json(document(&sso.config.issuer, &scopes))
}

pub(super) fn jwks(sso: &Sso, _: &Parts, _: &[u8]) -> Reply {
    json(keys(sso.idp.ring()))
}

/// Admits an authorization request against its client's registration and
/// sends the browser to the login page with the transaction that holds it.
pub(super) fn authorize(sso: &Sso, parts: &Parts, body: &[u8]) -> Reply {
    let asked = asked(parts, body)?;
    let client = sso.config.client_named(field(&asked, "client_id")?)?;
    let redirect_uri = field(&asked, "redirect_uri")?;
    let mut challenge = [0; 32];
    let decoded = URL_SAFE_NO_PAD.decode_slice(field(&asked, "code_challenge")?, &mut challenge);
    if field(&asked, "response_type")? != "code"
        || field(&asked, "code_challenge_method")? != "S256"
        || decoded.ok() != Some(32)
        || !client
            .redirect_uris
            .iter()
            .any(|uri| **uri == *redirect_uri)
    {
        return Err(Error::ClientRefused);
    }
    let (scope, state, nonce) = (
        field(&asked, "scope")?,
        field(&asked, "state")?,
        field(&asked, "nonce")?,
    );
    if state.is_empty() || nonce.is_empty() {
        return Err(Error::ClientRefused);
    }
    let tx = sso.idp.begin_authorization(&AuthRequest {
        client: client.id.to_string(),
        redirect_uri: redirect_uri.into(),
        code_challenge: challenge,
        state: state.into(),
        nonce: nonce.into(),
        scope: scope.into(),
        purpose: client.purpose_of(scope)?,
    })?;
    redirect(&format!("{}?tx={}", sso.config.login_ui, *tx.to_wire()))
}

fn token_body(sso: &Sso, issued: &IssuedSession, id_token: Option<String>) -> Reply {
    let mut members = vec![
        ("access_token", text::quote(&issued.access)),
        ("token_type", text::quote("Bearer")),
        ("expires_in", sso.config.ttl.as_secs().to_string()),
        ("refresh_token", text::quote(&issued.refresh.to_wire())),
    ];
    members.extend(id_token.map(|token| ("id_token", text::quote(&token))));
    json(text::object(members))
}

/// The RFC 7523 assertion type a workload authenticates with.
const JWT_BEARER: &str = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer";

/// `client_credentials` for a workload: its client assertion is its only
/// credential. `on_behalf_of`, the hex id of a delegation it holds, makes
/// the token act for that delegation's user.
fn workload_token(sso: &Sso, form: &Form) -> Reply {
    if field(form, "client_assertion_type")? != JWT_BEARER {
        return Err(Error::ClientRefused);
    }
    let assertion = field(form, "client_assertion")?;
    let client_id = UnverifiedAssertion::parse(assertion)?.issuer().to_owned();
    if form.get("client_id").is_some_and(|id| id != client_id) {
        return Err(Error::ClientRefused);
    }
    let delegation = form.get("on_behalf_of").map(unhex).transpose()?;
    let endpoint = format!("{}/oauth/token", sso.config.issuer);
    let access = sso.idp.workload_token(assertion, &endpoint, delegation)?;
    let expires_in = (access.expires_at.unix_micros() - sso.idp.now()?.unix_micros()) / 1_000_000;
    json(text::object(vec![
        ("access_token", text::quote(&access.access)),
        ("token_type", text::quote("Bearer")),
        ("expires_in", expires_in.max(0).to_string()),
    ]))
}

/// A 16-byte id written as 32 lowercase hex digits.
fn unhex(text: &str) -> Result<[u8; 16], Error> {
    let id = (0..16u8).try_fold([0; 16], |mut id, at| {
        let pair = text.get(usize::from(at) * 2..usize::from(at) * 2 + 2)?;
        *id.get_mut(usize::from(at))? = u8::from_str_radix(pair, 16).ok()?;
        Some(id)
    });
    id.filter(|id| hex(id) == text).ok_or(Error::ClaimsRefused)
}

pub(super) fn token(sso: &Sso, _: &Parts, body: &[u8]) -> Reply {
    let form = Form::parse(body).ok_or(Error::ClientRefused)?;
    if form.get("grant_type") == Some("client_credentials") {
        return workload_token(sso, &form);
    }
    let client = sso.config.client_named(field(&form, "client_id")?)?;
    let grant_type = field(&form, "grant_type")?;
    if grant_type == "refresh_token" {
        let presented = RefreshTokenSecret::from_wire(field(&form, "refresh_token")?)?;
        let issued = sso.idp.rotate_refresh(&presented, &client.audience)?;
        return token_body(sso, &issued, None);
    }
    if grant_type != "authorization_code" {
        return Err(Error::ClientRefused);
    }
    let (issued, nonce) = sso.idp.redeem_oidc_code(
        &AuthCode::from_wire(field(&form, "code")?)?,
        &client.id,
        field(&form, "redirect_uri")?,
        field(&form, "code_verifier")?,
        &client.audience,
    )?;
    let (subject, _) = sso.idp.family_terms(issued.family_id)?;
    let about = TokenSubject {
        issuer: &sso.config.issuer,
        client_id: &client.id,
        subject: std::str::from_utf8(&subject).map_err(|_| Error::ClaimsRefused)?,
        family_id: issued.family_id,
        issued_at: sso.idp.now()?,
    };
    let id_token = id_token(sso.idp.ring(), &about, &nonce, issued.expires_at)?;
    token_body(sso, &issued, Some(id_token))
}

/// RFC 7009: ends the session of a refresh token, and answers the same
/// for a token the provider does not know.
pub(super) fn revoke(sso: &Sso, _: &Parts, body: &[u8]) -> Reply {
    let form = Form::parse(body).ok_or(Error::ClientRefused)?;
    let presented = RefreshTokenSecret::from_wire(field(&form, "token")?);
    if let Some(family) = presented.ok().map(|token| sso.idp.refresh_family(&token)) {
        family?.map(|id| sso.end_family(id)).transpose()?;
    }
    done()
}

/// RP-initiated logout: ends the session an ID token this provider signed
/// names, then returns to the client's registered page, if it named one.
pub(super) fn logout(sso: &Sso, parts: &Parts, body: &[u8]) -> Reply {
    let asked = asked(parts, body)?;
    let claims = signed_claims(sso.idp.ring(), field(&asked, "id_token_hint")?);
    let claims = claims.ok_or(Error::SignatureInvalid)?;
    let claim = |name| {
        claims
            .get(name)
            .and_then(|value| value.as_str())
            .ok_or(Error::ClaimsRefused)
    };
    if claim("iss")? != &*sso.config.issuer {
        return Err(Error::ClaimsRefused);
    }
    let client = sso.config.client_named(claim("aud")?)?;
    let family = unhex(claim("sid")?)?;
    // A refused return page ends nothing.
    let back = asked.get("post_logout_redirect_uri");
    if back.is_some_and(|back| {
        !client
            .post_logout_redirect_uris
            .iter()
            .any(|uri| **uri == *back)
    }) {
        return Err(Error::ClientRefused);
    }
    sso.end_family(family)?;
    match (back, asked.get("state")) {
        (None, _) => done(),
        (Some(back), None) => redirect(back),
        (Some(back), Some(state)) => {
            let joiner = if back.contains('?') { '&' } else { '?' };
            redirect(&format!(
                "{back}{joiner}state={}",
                crate::wire::form::encode(state)
            ))
        }
    }
}
