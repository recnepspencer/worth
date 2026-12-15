//! Signing in at an external OpenID provider: a verified ID token becomes
//! a native hybrid session for `idp:<provider>:sub:<sub>`, and a token that
//! is not this sign-in's, by issuer, audience, authorized party, nonce,
//! algorithm, key, time, `at_hash` or groups, signs nobody in.
use super::{enterprise_world::*, fixture::*, mock_idp::*};
use aws_lc_rs::digest::{digest, SHA256};
use worth_query_host::PrincipalStatus;
use worth_sso::*;

/// The standing of `sub` at provider `id`, as the identity home keeps it.
fn standing(w: &Enterprise, id: &str, sub: &str) -> Test<PrincipalStatus> {
    let key = format!("idp:{id}:sub:{sub}");
    let subject = FederatedSubject::from_principal_key(key.as_bytes()).ok_or("a subject")?;
    Ok(w.sso.identity().federated_principal(&subject)?.1)
}

#[test]
fn a_provider_sign_in_becomes_a_native_session_named_by_provider_and_subject() -> Test {
    let w = Enterprise::open()?;
    for id in [OKTA, ENTRA] {
        let provider = w.provider(id);
        let begun = w.begin(id)?;
        assert!(begun
            .location
            .starts_with(&format!("{}/authorize?", provider.issuer)));
        let callback = format!(
            "{}/auth/federation/callback/{id}",
            super::passkey_device::ORIGIN
        );
        assert_eq!(begun.param("client_id"), Some(provider.client_id));
        assert_eq!(begun.param("response_type"), Some("code"));
        assert_eq!(begun.param("code_challenge_method"), Some("S256"));
        let claims = provider.claims("00u-alice", &begun.nonce, w.now()?);
        provider.answer("code-7", &provider.sign(&claims)?, "access-7");
        let (_, session) = w.signed_in(&w.callback(id, "code-7", &begun.state, &begun.state)?)?;
        let key = format!("idp:{id}:sub:00u-alice");
        assert_eq!(session.principal_key.as_bytes(), key.as_bytes());
        // The session is the home's own: hybrid, never the provider's token.
        let verifier = w
            .sso
            .identity()
            .verifier(TokenPolicy::HybridPqOnly, AUDIENCE);
        let token = verifier.verify(session.access_token.as_str(), w.now()?)?;
        assert_eq!(&*token.principal_key, key.as_bytes());
        // The code was redeemed once, with the verifier the challenge hashes.
        let forms = provider.forms();
        let [form] = forms.as_slice() else {
            return Err(format!("{forms:?}").into());
        };
        let verifier = form
            .split('&')
            .find_map(|p| p.strip_prefix("code_verifier="));
        let hashed = verifier.map(|v| b64(digest(&SHA256, v.as_bytes()).as_ref()));
        assert_eq!(hashed.as_deref(), begun.param("code_challenge"));
        assert!(form.contains("grant_type=authorization_code") && form.contains("code=code-7"));
        assert!(form.contains(&format!("redirect_uri={}", encoded(&callback))));
        assert_eq!(standing(&w, id, "00u-alice")?, PrincipalStatus::Active);
    }
    Ok(())
}

fn encoded(text: &str) -> String {
    text.replace(':', "%3A").replace('/', "%2F")
}

#[test]
fn an_id_token_signs_nobody_in_unless_every_claim_is_this_sign_ins() -> Test {
    let w = Enterprise::open()?;
    let now = w.now()?.unix_micros() / 1_000_000;
    let other = w.entra.issuer.clone();
    let at_hashes = ["123", "false", "[]", "null"].map(|at_hash| {
        let change: Box<dyn FnOnce(&mut Claims)> =
            Box::new(move |c| drop(c.insert("at_hash", at_hash.into())));
        (at_hash, change)
    });
    let wrong: [(&str, Box<dyn FnOnce(&mut Claims)>); 12] = [
        (
            "issuer",
            Box::new(move |c| drop(c.insert("iss", quote(&other)))),
        ),
        (
            "audience",
            Box::new(|c| drop(c.insert("aud", quote("bank-entra")))),
        ),
        (
            "unchosen audiences",
            Box::new(|c| drop(c.insert("aud", r#"["bank-okta","other"]"#.into()))),
        ),
        (
            "nonce",
            Box::new(|c| drop(c.insert("nonce", quote("another-nonce")))),
        ),
        ("no nonce", Box::new(|c| drop(c.remove("nonce")))),
        (
            "expiry",
            Box::new(move |c| drop(c.insert("exp", now.to_string()))),
        ),
        ("no expiry", Box::new(|c| drop(c.remove("exp")))),
        (
            "not before",
            Box::new(move |c| drop(c.insert("nbf", (now + 1).to_string()))),
        ),
        (
            "at_hash",
            Box::new(|c| drop(c.insert("at_hash", quote(&at_hash("ES256", "x"))))),
        ),
        ("subject", Box::new(|c| drop(c.remove("sub")))),
        (
            "another party",
            Box::new(|c| drop(c.insert("azp", quote("other")))),
        ),
        // Refused for its groups, the sign-in registers nobody.
        (
            "an unnamed group",
            Box::new(|c| drop(c.insert("groups", r#"["tellers",""]"#.into()))),
        ),
    ];
    for (n, (name, change)) in wrong.into_iter().chain(at_hashes).enumerate() {
        let sub = format!("wrong-{n}");
        let reply = w.federate(OKTA, &sub, change)?;
        assert_eq!(reply.status, 401, "{name}: {}", reply.head);
        assert!(reply.header("Set-Cookie").is_none(), "{name}");
        assert_eq!(
            standing(&w, OKTA, &sub)?,
            PrincipalStatus::Unknown,
            "{name}"
        );
    }
    let right: [(&str, Box<dyn FnOnce(&mut Claims)>); 6] = [
        (
            "last valid second",
            Box::new(move |c| drop(c.insert("exp", (now + 1).to_string()))),
        ),
        (
            "valid from now",
            Box::new(move |c| drop(c.insert("nbf", now.to_string()))),
        ),
        (
            "at_hash",
            Box::new(|c| drop(c.insert("at_hash", quote(&at_hash("ES256", "access-1"))))),
        ),
        (
            "chosen audience",
            Box::new(|c| {
                c.insert("aud", r#"["other","bank-okta"]"#.into());
                c.insert("azp", quote("bank-okta"));
            }),
        ),
        (
            "this party",
            Box::new(|c| drop(c.insert("azp", quote("bank-okta")))),
        ),
        (
            "an email",
            Box::new(|c| drop(c.insert("email", quote("x@example.com")))),
        ),
    ];
    for (n, (name, change)) in right.into_iter().enumerate() {
        let sub = format!("right-{n}");
        let reply = w.federate(OKTA, &sub, change)?;
        assert_eq!(reply.status, 302, "{name}: {}", reply.head);
        assert_eq!(standing(&w, OKTA, &sub)?, PrincipalStatus::Active, "{name}");
    }
    Ok(())
}

/// Signs in at `id` with `token` as the provider's answer.
fn answered(w: &Enterprise, id: &str, token: impl FnOnce(&Begun) -> Test<String>) -> Test<u16> {
    let begun = w.begin(id)?;
    w.provider(id).answer("code-9", &token(&begun)?, "access-9");
    Ok(w.callback(id, "code-9", &begun.state, &begun.state)?.status)
}

#[test]
fn only_the_algorithms_a_provider_was_registered_with_are_verified() -> Test {
    let w = Enterprise::open()?;
    let now = w.now()?;
    let claims = |b: &Begun| json(&w.okta.claims("mallory", &b.nonce, now));
    let unsigned = |b: &Begun| -> Test<String> {
        let head = b64(br#"{"alg":"none","kid":"okta-1"}"#);
        Ok(format!("{head}.{}.", b64(claims(b).as_bytes())))
    };
    assert_eq!(answered(&w, OKTA, unsigned)?, 401, "alg none");
    // Okta publishes an EdDSA key too, but was registered for ES256 alone.
    // A new key id is looked for once the cooldown since the last fetch ends.
    w.okta.publish(SigningKey::eddsa("okta-2")?);
    w.clock.advance(std::time::Duration::from_secs(60))?;
    let wrong_algs: [(&str, &str, &str); 4] = [
        ("an EdDSA key", "okta-2", "EdDSA"),
        ("an ES256 key named EdDSA", "okta-1", "EdDSA"),
        ("an EdDSA key named ES256", "okta-2", "ES256"),
        ("an HMAC", "okta-1", "HS256"),
    ];
    for (name, kid, alg) in wrong_algs {
        let token = |b: &Begun| w.okta.sign_as(kid, alg, &claims(b));
        assert_eq!(answered(&w, OKTA, token)?, 401, "{name}");
    }
    assert_eq!(standing(&w, OKTA, "mallory")?, PrincipalStatus::Unknown);
    let token = |b: &Begun| w.okta.sign_as("okta-1", "ES256", &claims(b));
    assert_eq!(answered(&w, OKTA, token)?, 302, "the registered algorithm");
    Ok(())
}

#[test]
fn a_published_key_for_another_use_or_algorithm_verifies_nothing() -> Test {
    let w = Enterprise::open()?;
    let now = w.now()?;
    let unfit: [(&str, &str, &str); 9] = [
        (OKTA, "another algorithm", r#""alg":"ES384""#),
        (OKTA, "encrypting", r#""key_ops":["encrypt"]"#),
        (OKTA, "operations not listed", r#""key_ops":"verify""#),
        (ENTRA, "encryption", r#""use":"enc""#),
        (ENTRA, "a use not named", r#""use":1"#),
        (ENTRA, "another curve's algorithm", r#""alg":"ES256""#),
        (ENTRA, "an algorithm not named", r#""alg":null"#),
        (ENTRA, "a y coordinate", r#""y":7"#),
        (ENTRA, "a y coordinate not encoded", r#""y":"!""#),
    ];
    let fit: [(&str, &str); 2] = [
        (OKTA, r#""alg":"ES256","key_ops":["verify"]"#),
        (
            ENTRA,
            r#""use":"sig","alg":"EdDSA","key_ops":["sign","verify"]"#,
        ),
    ];
    // Every key is published before the first fetch.
    let keyed = |id: &str, kid: &str| match id {
        OKTA => SigningKey::es256(kid),
        _ => SigningKey::eddsa(kid),
    };
    for (n, (id, _, members)) in unfit.iter().enumerate() {
        w.provider(id)
            .publish(keyed(id, &format!("unfit-{n}"))?.with(members));
    }
    for (id, members) in fit {
        w.provider(id).publish(keyed(id, "fit")?.with(members));
    }
    for (n, (id, name, _)) in unfit.into_iter().enumerate() {
        let provider = w.provider(id);
        let alg = keyed(id, "")?.alg();
        let claims = |b: &Begun| json(&provider.claims(&format!("unfit-{n}"), &b.nonce, now));
        let token = |b: &Begun| provider.sign_as(&format!("unfit-{n}"), alg, &claims(b));
        assert_eq!(answered(&w, id, token)?, 401, "{id}: {name}");
    }
    for (id, _) in fit {
        let provider = w.provider(id);
        let alg = keyed(id, "")?.alg();
        let claims = |b: &Begun| json(&provider.claims("fit", &b.nonce, now));
        let token = |b: &Begun| provider.sign_as("fit", alg, &claims(b));
        assert_eq!(answered(&w, id, token)?, 302, "{id}: a fit key");
    }
    Ok(())
}

#[test]
fn a_token_from_one_provider_signs_nobody_in_at_the_other() -> Test {
    let w = Enterprise::open()?;
    let now = w.now()?;
    // Entra's callback, answered with a token Okta signed for this nonce:
    // Okta's issuer, audience and algorithm, under a key Entra never had.
    let foreign = |b: &Begun| w.okta.sign(&w.okta.claims("00u-eve", &b.nonce, now));
    assert_eq!(answered(&w, ENTRA, foreign)?, 401);
    // The same token passed off as Entra's: its claims say Entra.
    let passed_off = |b: &Begun| {
        let mut claims = w.entra.claims("00u-eve", &b.nonce, now);
        claims.insert("iss", quote(&w.entra.issuer));
        w.okta.sign(&claims)
    };
    assert_eq!(answered(&w, ENTRA, passed_off)?, 401);
    // Okta's state at Entra's callback names the wrong provider.
    let begun = w.begin(OKTA)?;
    let token = w.okta.sign(&w.okta.claims("00u-eve", &begun.nonce, now))?;
    w.entra.answer("code-3", &token, "access-3");
    assert_eq!(
        w.callback(ENTRA, "code-3", &begun.state, &begun.state)?
            .status,
        401
    );
    for id in [OKTA, ENTRA] {
        assert_eq!(standing(&w, id, "00u-eve")?, PrincipalStatus::Unknown);
    }
    Ok(())
}

#[test]
fn a_sign_in_ends_once_and_only_in_the_browser_that_began_it() -> Test {
    let w = Enterprise::open()?;
    let begun = w.begin(OKTA)?;
    let claims = w.okta.claims("00u-alice", &begun.nonce, w.now()?);
    let token = w.okta.sign(&claims)?;
    w.okta.answer("code-1", &token, "access-1");
    // Another browser's state cookie: the callback was not this browser's.
    let other = w.begin(OKTA)?;
    let replied = w.callback(OKTA, "code-1", &begun.state, &other.state)?;
    assert_eq!(replied.status, 401);
    assert_eq!(
        w.callback(OKTA, "code-1", &begun.state, &begun.state)?
            .status,
        302
    );
    // Replayed, the state and its nonce are spent.
    w.okta.answer("code-1", &token, "access-1");
    assert_eq!(
        w.callback(OKTA, "code-1", &begun.state, &begun.state)?
            .status,
        401
    );
    // The nonce of one sign-in does not end another.
    let next = w.begin(OKTA)?;
    w.okta.answer("code-2", &token, "access-2");
    assert_eq!(
        w.callback(OKTA, "code-2", &next.state, &next.state)?.status,
        401
    );
    Ok(())
}
