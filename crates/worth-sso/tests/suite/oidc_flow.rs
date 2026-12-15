//! The OpenID Connect provider end to end: the code flow with S256 PKCE,
//! exact redirects, single-use codes and rotating refresh tokens, the
//! hybrid ID token, revocation, RP-initiated and back-channel logout.
use super::{fixture::*, oidc_client::*, passkey_device::ORIGIN, sso_world::*};
use worth_sso::TokenPolicy;

const INVALID_REQUEST: &[u8] = br#"{"error":"invalid_request"}"#;
const INVALID_GRANT: &[u8] = br#"{"error":"invalid_grant"}"#;

fn refused(reply: &Reply, body: &[u8]) {
    assert_eq!(
        (reply.status, &reply.body[..]),
        (400, body),
        "{}",
        reply.head
    );
}

fn family_of(w: &World, access: &str) -> Test<[u8; 16]> {
    let verifier = w.sso.identity().verifier(TokenPolicy::HybridPqOnly, CLIENT);
    Ok(verifier.verify(access, NOW)?.session_id)
}

#[test]
fn the_code_flow_issues_tokens_and_a_hybrid_id_token() -> Test {
    let w = World::open()?;
    let cookie = w.recover(1)?;
    let pkce = pkce(1);
    let tx = tx_of(&w.get(&authorization(&pkce, &[]), None)?)?;
    let asked = w
        .get(&format!("/auth/tx?id={tx}"), None)?
        .decode::<AuthTxView>()?;
    assert_eq!(
        (asked.client.as_str(), asked.scope.as_str()),
        (CLIENT, "openid notes")
    );
    let redirect = complete(&w, &cookie, &tx)?.decode::<Redirect>()?;
    let location = redirect.location.as_str();
    assert!(
        location.starts_with(&format!("{CALLBACK}?code=")),
        "{location}"
    );
    assert!(
        location.ends_with("&state=s-1&iss=https%3A%2F%2Fapp.example.com"),
        "{location}"
    );
    // The transaction is spent.
    assert_eq!(complete(&w, &cookie, &tx)?.status, 401);
    let tokens = redeem(&w, &code_of(location)?, CALLBACK, &pkce.verifier)?;
    assert_eq!(tokens.header("Cache-Control"), Some("no-store"));
    let body = tokens.text()?;
    assert_eq!(member(body, "token_type"), Some("Bearer"));
    assert!(body.contains("\"expires_in\":300"), "{body}");
    let access = member(body, "access_token").ok_or("access_token")?;
    let claims = verified_claims(&w, member(body, "id_token").ok_or("id_token")?, "JWT")?;
    let key = subject(1).principal_key();
    for (name, value) in [
        ("iss", ORIGIN),
        ("aud", CLIENT),
        ("nonce", "n-1"),
        ("sub", std::str::from_utf8(&key)?),
    ] {
        assert_eq!(member(&claims, name), Some(value), "{claims}");
    }
    assert_eq!(sid(&claims)?, family_of(&w, access)?);
    // The access token is for the client's audience, not the browser's.
    let browser = w
        .sso
        .identity()
        .verifier(TokenPolicy::HybridPqOnly, AUDIENCE);
    assert!(browser.verify(access, NOW).is_err());
    Ok(())
}

#[test]
fn a_redirect_must_be_registered_exactly() -> Test {
    let w = World::open()?;
    let pkce = pkce(2);
    let first = w.get(
        &authorization(&pkce, &[("redirect_uri", "https://notes.example.com/cb/")]),
        None,
    )?;
    refused(&first, INVALID_REQUEST);
    for redirect in [
        "https://evil.notes.example.com/cb",
        "https://notes.example.com/cb#fragment",
        "https://notes.example.com/cb?next=1",
        "https://notes.example.com/CB",
        "http://notes.example.com/cb",
        "",
    ] {
        let reply = w.get(&authorization(&pkce, &[("redirect_uri", redirect)]), None)?;
        assert_eq!(reply.raw, first.raw, "{redirect}");
    }
    // A code issued to the registered redirect redeems there only.
    let (_, code) = code_for(&w, 1, &pkce)?;
    refused(
        &redeem(&w, &code, "https://notes.example.com/cb/", &pkce.verifier)?,
        INVALID_GRANT,
    );
    assert_eq!(redeem(&w, &code, CALLBACK, &pkce.verifier)?.status, 200);
    Ok(())
}

#[test]
fn pkce_is_s256_and_the_verifier_must_match() -> Test {
    let w = World::open()?;
    let other = pkce(4).verifier;
    let pkce = pkce(3);
    for change in [
        ("code_challenge_method", "plain"),
        ("code_challenge_method", ""),
        ("code_challenge", ""),
        ("code_challenge", "too-short"),
        ("response_type", "token"),
        ("state", ""),
        ("nonce", ""),
        ("client_id", "stranger"),
        ("scope", "notes"),
        ("scope", "openid admin"),
    ] {
        refused(
            &w.get(&authorization(&pkce, &[change]), None)?,
            INVALID_REQUEST,
        );
    }
    let (_, code) = code_for(&w, 1, &pkce)?;
    for wrong in [
        other,
        pkce.challenge.clone(),
        String::new(),
        format!("{}!", pkce.verifier),
    ] {
        refused(&redeem(&w, &code, CALLBACK, &wrong)?, INVALID_GRANT);
    }
    assert_eq!(redeem(&w, &code, CALLBACK, &pkce.verifier)?.status, 200);
    Ok(())
}

#[test]
fn a_replayed_code_ends_the_family_it_began() -> Test {
    let w = World::open()?;
    let pkce = pkce(5);
    let (_, code) = code_for(&w, 1, &pkce)?;
    let tokens = redeem(&w, &code, CALLBACK, &pkce.verifier)?;
    let body = tokens.text()?;
    let family = family_of(&w, member(body, "access_token").ok_or("access")?)?;
    assert!(w.sso.identity().is_family_active(family)?);
    refused(&redeem(&w, &code, CALLBACK, &pkce.verifier)?, INVALID_GRANT);
    assert!(!w.sso.identity().is_family_active(family)?);
    refused(
        &refresh(&w, member(body, "refresh_token").ok_or("refresh")?)?,
        INVALID_GRANT,
    );
    Ok(())
}

#[test]
fn a_refresh_token_rotates_once_and_its_reuse_ends_the_family() -> Test {
    let w = World::open()?;
    let pkce = pkce(6);
    let (_, code) = code_for(&w, 1, &pkce)?;
    let first = redeem(&w, &code, CALLBACK, &pkce.verifier)?;
    let first = member(first.text()?, "refresh_token")
        .ok_or("refresh")?
        .to_owned();
    let second = refresh(&w, &first)?;
    let body = second.text()?;
    assert!(member(body, "id_token").is_none());
    let family = family_of(&w, member(body, "access_token").ok_or("access")?)?;
    refused(&refresh(&w, &first)?, INVALID_GRANT);
    assert!(!w.sso.identity().is_family_active(family)?);
    refused(
        &refresh(&w, member(body, "refresh_token").ok_or("refresh")?)?,
        INVALID_GRANT,
    );
    Ok(())
}

#[test]
fn revocation_answers_alike_and_ends_the_session() -> Test {
    let w = World::open()?;
    let pkce = pkce(7);
    let (_, code) = code_for(&w, 1, &pkce)?;
    let tokens = redeem(&w, &code, CALLBACK, &pkce.verifier)?;
    let body = tokens.text()?;
    let family = family_of(&w, member(body, "access_token").ok_or("access")?)?;
    let refresh_token = member(body, "refresh_token").ok_or("refresh")?;
    let unknown = w.form("/oauth/revoke", "token=not-a-token")?;
    let known = w.form("/oauth/revoke", &format!("token={}", encode(refresh_token)))?;
    assert_eq!(known.status, 204);
    assert_eq!(known.raw, unknown.raw);
    assert!(!w.sso.identity().is_family_active(family)?);
    assert_eq!(
        w.form("/oauth/revoke", &format!("token={}", encode(refresh_token)))?
            .raw,
        unknown.raw
    );
    let delivered = w.delivered.lock().map_err(|_| "log")?.clone();
    let [[client, uri, token]] = <[_; 1]>::try_from(delivered).map_err(|_| "one delivery")?;
    assert_eq!((client.as_str(), uri.as_str()), (CLIENT, BACKCHANNEL));
    let claims = verified_claims(&w, &token, "logout+jwt")?;
    assert_eq!(sid(&claims)?, family);
    assert!(
        claims.contains(r#""events":{"http://schemas.openid.net/event/backchannel-logout":{}}"#)
    );
    assert!(member(&claims, "nonce").is_none());
    Ok(())
}

#[test]
fn rp_initiated_logout_ends_the_session_an_id_token_names() -> Test {
    let w = World::open()?;
    let pkce = pkce(8);
    let (_, code) = code_for(&w, 1, &pkce)?;
    let tokens = redeem(&w, &code, CALLBACK, &pkce.verifier)?;
    let hint = member(tokens.text()?, "id_token")
        .ok_or("id_token")?
        .to_owned();
    let family = sid(&verified_claims(&w, &hint, "JWT")?)?;
    let mut forged = hint.clone().into_bytes();
    let last = forged.len() - 2;
    *forged.get_mut(last).ok_or("byte")? ^= 1;
    let forged = format!("/oauth/logout?id_token_hint={}", String::from_utf8(forged)?);
    refused(&w.get(&forged, None)?, INVALID_REQUEST);
    let stranger = format!(
        "/oauth/logout?id_token_hint={hint}&post_logout_redirect_uri={}",
        encode(CALLBACK)
    );
    refused(&w.get(&stranger, None)?, INVALID_REQUEST);
    assert!(w.sso.identity().is_family_active(family)?);
    let goodbye = format!(
        "/oauth/logout?id_token_hint={hint}&post_logout_redirect_uri={}&state=x%201",
        encode(GOODBYE)
    );
    let reply = w.get(&goodbye, None)?;
    assert_eq!(reply.status, 302);
    assert_eq!(
        reply.header("Location"),
        Some(&*format!("{GOODBYE}?state=x%201"))
    );
    assert!(!w.sso.identity().is_family_active(family)?);
    assert_eq!(w.delivered.lock().map_err(|_| "log")?.len(), 1);
    // Ending an ended session tells nobody again.
    assert_eq!(
        w.form("/oauth/logout", &format!("id_token_hint={hint}"))?
            .status,
        204
    );
    assert_eq!(w.delivered.lock().map_err(|_| "log")?.len(), 1);
    Ok(())
}

#[test]
fn discovery_and_jwks_offer_only_the_hybrid_algorithm() -> Test {
    let w = World::open()?;
    let discovery = w.get("/.well-known/openid-configuration", None)?;
    let text = discovery.text()?;
    for expected in [
        r#""issuer":"https://app.example.com""#,
        r#""authorization_endpoint":"https://app.example.com/oauth/authorize""#,
        r#""jwks_uri":"https://app.example.com/.well-known/jwks.json""#,
        r#""id_token_signing_alg_values_supported":["MLDSA65-Ed25519"]"#,
        r#""code_challenge_methods_supported":["S256"]"#,
        r#""scopes_supported":["notes","openid"]"#,
        r#""backchannel_logout_supported":true"#,
    ] {
        assert!(text.contains(expected), "{expected} in {text}");
    }
    let one = w
        .get("/.well-known/jwks.json", None)?
        .text()?
        .matches("\"kid\"")
        .count();
    let retiring = w.sso.identity().rotate_signing_key()?;
    let jwks = w.get("/.well-known/jwks.json", None)?;
    assert_eq!((one, jwks.text()?.matches("\"kid\"").count()), (1, 2));
    assert!(!jwks.text()?.contains("\"EdDSA\"") && !jwks.text()?.contains("\"ES256\""));
    w.sso.identity().retire_signing_key(retiring)?;
    assert_eq!(
        w.get("/.well-known/jwks.json", None)?
            .text()?
            .matches("\"kid\"")
            .count(),
        1
    );
    Ok(())
}
