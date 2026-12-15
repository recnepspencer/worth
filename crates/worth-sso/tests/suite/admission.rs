//! What a front door admits: one bearer token for its own audience, signed
//! by a key the identity home trusts, before it expires.
use super::{fixture::*, front_door::*};
use http::{header::AUTHORIZATION, HeaderMap, HeaderValue};
use worth_http::HttpAuthenticator;
use worth_query_host::{PurposeId, Timestamp};
use worth_sso::*;

#[test]
fn a_token_serves_requests_and_its_stream_until_the_tick_before_it_expires() -> Test {
    let w = World::open()?;
    let mut r = w.server.reactor()?;
    let token = w.login(CLERK)?.access;
    let stream = subscribe(&mut r, &token)?;
    w.idp.clock.advance(TTL.saturating_sub(TICK))?;
    w.set_balance(61)?;
    assert!(streams(&mut r, stream)?);
    assert_eq!(status(&mut r, &token)?, "200");
    assert_eq!(r.next_timeout()?, Some(TICK));

    // Nothing is queued, so the expiry alone ends the idle stream.
    w.idp.clock.advance(TICK)?;
    assert_eq!(w.idp.home.clock()?, EXPIRY);
    assert_eq!(step(&mut r, stream, &[])?, (true, REVOKED.to_vec()));
    assert_eq!(status(&mut r, &token)?, "401");
    let late = r.connect(None)?;
    let (_, refused) = step(&mut r, late, &upgrade(&token))?;
    assert!(refused.starts_with(b"HTTP/1.1 401 "));
    Ok(())
}

#[test]
fn a_retired_key_admits_no_new_request_while_its_successor_does() -> Test {
    let w = World::open()?;
    let mut r = w.server.reactor()?;
    let before = w.login(CLERK)?.access;
    let old = w.idp.idp.rotate_signing_key()?;
    let after = w.login(CLERK)?.access;
    assert_eq!(status(&mut r, &before)?, "200");
    w.idp.idp.retire_signing_key(old)?;
    assert_eq!(status(&mut r, &before)?, "401");
    assert_eq!(status(&mut r, &after)?, "200");
    Ok(())
}

#[test]
fn a_token_for_another_audience_is_refused_though_it_verifies_there() -> Test {
    let w = World::open()?;
    let mut r = w.server.reactor()?;
    w.idp.idp.register_subject(subject(CLERK))?;
    let elsewhere = w.idp.idp.issue_session(SubjectAuth {
        audience: "home-b",
        ..auth(subject(CLERK))
    })?;
    let home_b = w.idp.idp.verifier(TokenPolicy::HybridPqOnly, "home-b");
    assert_eq!(&*home_b.verify(&elsewhere.access, NOW)?.audience, "home-b");
    assert_refused!(
        w.idp.tokens().verify(&elsewhere.access, NOW),
        Error::AudienceRefused
    );
    assert_eq!(status(&mut r, &elsewhere.access)?, "401");
    Ok(())
}

fn bearer(value: &str) -> Test<HeaderMap> {
    Ok(HeaderMap::from_iter([(
        AUTHORIZATION,
        HeaderValue::from_str(value)?,
    )]))
}

#[test]
fn an_admitted_caller_is_exactly_what_the_token_claims() -> Test {
    let idp = Idp::new()?;
    let credentials = idp.idp.authenticator(TokenPolicy::HybridPqOnly, AUDIENCE);
    let purpose = Some(PurposeId::new(7));
    idp.idp.register_subject(subject(CLERK))?;
    let issued = idp.idp.issue_session(SubjectAuth {
        purpose,
        ..auth(subject(CLERK))
    })?;
    let headers = bearer(&format!("bearer {}", issued.access))?;
    let caller = credentials.authenticate(&headers, NOW).ok_or("refused")?;
    assert_eq!(caller.principal_key, subject(CLERK).principal_key());
    assert_eq!(caller.purpose, purpose);
    assert_eq!(caller.session_id, Some(issued.family_id));
    assert_eq!(caller.expires_at, Some(EXPIRY));
    let last = Timestamp::from_unix_micros(EXPIRY.unix_micros() - 1);
    assert!(credentials.is_session_active(&caller, last));
    assert!(!credentials.is_session_active(&caller, EXPIRY));
    assert!(credentials.authenticate(&headers, last).is_some());
    assert_refused!(credentials.verify(&headers, EXPIRY), Error::Expired);
    Ok(())
}

#[test]
fn anything_but_one_bearer_token_is_a_missing_credential() -> Test {
    let idp = Idp::new()?;
    let credentials = idp.idp.authenticator(TokenPolicy::HybridPqOnly, AUDIENCE);
    let token = idp.sign_in(CLERK)?.access;
    let mut twice = bearer(&format!("Bearer {token}"))?;
    assert!(credentials.verify(&twice, NOW).is_ok());
    twice.append(AUTHORIZATION, HeaderValue::from_static("Bearer other"));
    for headers in [
        HeaderMap::new(),
        twice,
        bearer(&token)?,
        bearer(&format!("Basic {token}"))?,
        bearer(&format!("Bearer{token}"))?,
        bearer("Bearer")?,
    ] {
        assert_refused!(credentials.verify(&headers, NOW), Error::MissingCredential);
    }
    assert_refused!(
        credentials.verify(&bearer(&format!("Bearer {token} extra"))?, NOW),
        Error::MalformedToken
    );
    Ok(())
}
