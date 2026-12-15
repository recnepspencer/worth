//! What a client's registration decides: the purpose each scope confines
//! its tokens to, through the code flow and every rotation, and which
//! registrations a provider refuses to open with.
use super::{fixture::*, oidc_client::*, sso_world::*};
use std::time::Duration;
use worth_query_host::PurposeId;
use worth_sso::{Error, OidcClient, SsoConfig, TokenPolicy};

const NOTES: PurposeId = PurposeId::new(7);
const TASKS: PurposeId = PurposeId::new(8);

/// Subject `n` grants the client `scope`; the token response.
fn granted(w: &World, scope: &str, n: u8) -> Test<Reply> {
    let pkce = pkce(n);
    let cookie = w.recover(n)?;
    let tx = tx_of(&w.get(&authorization(&pkce, &[("scope", scope)]), None)?)?;
    let redirect = complete(w, &cookie, &tx)?.decode::<Redirect>()?;
    let code = code_of(redirect.location.as_str())?;
    redeem(w, &code, CALLBACK, &pkce.verifier)
}

fn member_of(tokens: &Reply, name: &str) -> Test<String> {
    Ok(member(tokens.text()?, name)
        .ok_or(name.to_owned())?
        .to_owned())
}

/// The purpose access token `access` acts for.
fn purpose_of(w: &World, access: &str) -> Test<Option<PurposeId>> {
    let verifier = w.sso.identity().verifier(TokenPolicy::HybridPqOnly, CLIENT);
    Ok(verifier.verify(access, NOW)?.purpose)
}

#[test]
fn a_scope_bound_to_a_purpose_confines_its_tokens_and_their_rotations() -> Test {
    // `notes()` registered `notes` unbound; naming it again binds it.
    let w = World::serving(notes().scope("notes", Some(NOTES)), |config| config)?;
    let tokens = granted(&w, "openid notes", 1)?;
    assert_eq!(
        purpose_of(&w, &member_of(&tokens, "access_token")?)?,
        Some(NOTES)
    );
    let rotated = refresh(&w, &member_of(&tokens, "refresh_token")?)?;
    assert_eq!(rotated.status, 200, "{}", rotated.head);
    assert_eq!(
        purpose_of(&w, &member_of(&rotated, "access_token")?)?,
        Some(NOTES)
    );
    // `openid` alone stays unbound.
    let open = granted(&w, "openid", 2)?;
    assert_eq!(purpose_of(&w, &member_of(&open, "access_token")?)?, None);
    Ok(())
}

#[test]
fn binding_openid_to_a_purpose_confines_every_token_it_grants() -> Test {
    let w = World::serving(notes().scope("openid", Some(NOTES)), |config| config)?;
    let tokens = granted(&w, "openid", 1)?;
    assert_eq!(
        purpose_of(&w, &member_of(&tokens, "access_token")?)?,
        Some(NOTES)
    );
    Ok(())
}

#[test]
fn scopes_bound_to_two_purposes_are_refused_together() -> Test {
    let client = notes()
        .scope("notes", Some(NOTES))
        .scope("tasks", Some(TASKS));
    let w = World::serving(client, |config| config)?;
    let both = authorization(&pkce(1), &[("scope", "openid notes tasks")]);
    let reply = w.get(&both, None)?;
    assert_eq!(
        (reply.status, &reply.body[..]),
        (400, &br#"{"error":"invalid_request"}"#[..])
    );
    let tokens = granted(&w, "openid tasks", 2)?;
    assert_eq!(
        purpose_of(&w, &member_of(&tokens, "access_token")?)?,
        Some(TASKS)
    );
    Ok(())
}

fn refuses_to_open(client: OidcClient, configure: fn(SsoConfig) -> SsoConfig) -> Test {
    match World::serving(client, configure) {
        Ok(_) => Err("a malformed registration opened".into()),
        Err(error) => {
            assert!(
                matches!(error.downcast_ref::<Error>(), Some(Error::InvalidConfig)),
                "{error}"
            );
            Ok(())
        }
    }
}

#[test]
fn a_malformed_registration_never_opens() -> Test {
    for client in [
        notes().scope("two words", None),
        notes().scope("", None),
        OidcClient::new(CLIENT, "https://notes.example.com/cb#top"),
        OidcClient::new(CLIENT, ""),
        notes().post_logout_redirect_uri("https://notes.example.com/bye#top"),
    ] {
        refuses_to_open(client, |config| config)?;
    }
    let hour = Duration::from_secs(3600);
    refuses_to_open(notes(), |config| {
        config.session_lifetimes(Duration::ZERO, Duration::from_secs(3600))
    })?;
    refuses_to_open(notes(), |config| {
        config.session_lifetimes(Duration::from_secs(7200), Duration::from_secs(3600))
    })?;
    World::with(|config| config.session_lifetimes(hour, hour))?;
    for issuer in [
        "https://app.example.com:",
        "https://app.example.com:https",
        "https://app:1:2",
    ] {
        assert!(
            matches!(SsoConfig::new(issuer), Err(Error::InvalidConfig)),
            "{issuer}"
        );
    }
    SsoConfig::new("https://app.example.com:8443")?;
    Ok(())
}
