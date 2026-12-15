//! Passkeys over the `/auth` routes: a recovered user registers one, it
//! signs them in with a hybrid token, and each WebAuthn falsifier the
//! relying party must catch is refused with the route's one refusal.
use super::{fixture::*, passkey_device::*, sso_world::*};
use std::time::Duration;
use worth_sso::{SsoConfig, TokenPolicy};

/// Registers `device` for a recovered subject `n` and returns its cookie.
fn enrolled(w: &World, n: u8, device: &Device) -> Test<String> {
    let cookie = w.recover(n)?;
    assert_eq!(w.enroll(&cookie, device)?.status, 204);
    Ok(cookie)
}

fn refused(reply: &Reply) {
    assert_eq!((reply.status, reply.body.len()), (401, 0), "{}", reply.head);
}

#[test]
fn each_algorithm_registers_and_signs_in_with_a_hybrid_token() -> Test {
    let w = World::open()?;
    for (n, mut device) in [(1, Device::p256(1)?), (2, Device::ed25519(2)?)] {
        enrolled(&w, n, &device)?;
        let (cookie, session) = w.sign_in(&mut device)?;
        let key = subject(n).principal_key();
        assert_eq!(session.principal_key.as_bytes(), &*key);
        let verifier = w
            .sso
            .identity()
            .verifier(TokenPolicy::HybridPqOnly, AUDIENCE);
        let claims = verifier.verify(session.access_token.as_str(), NOW)?;
        assert_eq!(&*claims.principal_key, &*key);
        let again = w
            .get("/auth/session", Some(&cookie))?
            .decode::<BrowserSession>()?;
        assert_eq!(again.principal_key.as_bytes(), &*key);
        let header = w.get("/auth/session", Some(&cookie))?;
        assert_eq!(header.header("Cache-Control"), Some("no-store"));
    }
    Ok(())
}

#[test]
fn the_cookie_is_http_only_secure_and_strict_to_the_auth_routes() -> Test {
    let w = World::open()?;
    let mut device = Device::ed25519(1)?;
    enrolled(&w, 1, &device)?;
    let challenge = w.login_challenge()?;
    let reply = w.finish_login(&device.get(&challenge)?)?;
    let set = reply.header("Set-Cookie").ok_or("cookie")?;
    for attribute in ["Path=/auth", "HttpOnly", "Secure", "SameSite=Strict"] {
        assert!(set.split("; ").any(|a| a == attribute), "{set}");
    }
    Ok(())
}

#[test]
fn an_assertion_for_another_relying_party_or_origin_is_refused() -> Test {
    let w = World::open()?;
    let mut device = Device::p256(1)?;
    enrolled(&w, 1, &device)?;
    for (rp_id, origin) in [
        ("example.com", ORIGIN),
        ("evil.example.com", ORIGIN),
        (RP_ID, "https://evil.example.com"),
        (RP_ID, "https://app.example.com:8443"),
        (RP_ID, "http://app.example.com"),
    ] {
        (device.rp_id, device.origin) = (rp_id.into(), origin.into());
        let challenge = w.login_challenge()?;
        refused(&w.finish_login(&device.get(&challenge)?)?);
    }
    (device.rp_id, device.origin) = (RP_ID.into(), ORIGIN.into());
    w.sign_in(&mut device)?;
    Ok(())
}

#[test]
fn a_registration_for_another_relying_party_is_refused() -> Test {
    let w = World::open()?;
    let cookie = w.recover(1)?;
    let mut device = Device::ed25519(1)?;
    device.rp_id = "evil.example.com".into();
    refused(&w.enroll(&cookie, &device)?);
    device.rp_id = RP_ID.into();
    assert_eq!(w.enroll(&cookie, &device)?.status, 204);
    Ok(())
}

#[test]
fn presence_and_verification_are_demanded_as_configured() -> Test {
    let w = World::open()?;
    let mut device = Device::p256(1)?;
    enrolled(&w, 1, &device)?;
    for flags in [PRESENT, VERIFIED, 0] {
        device.flags = flags;
        let challenge = w.login_challenge()?;
        refused(&w.finish_login(&device.get(&challenge)?)?);
    }
    let lenient = World::with(|config| config.user_verification(false))?;
    let mut device = Device::p256(1)?;
    enrolled(&lenient, 1, &device)?;
    device.flags = PRESENT;
    lenient.sign_in(&mut device)?;
    device.flags = VERIFIED;
    let challenge = lenient.login_challenge()?;
    refused(&lenient.finish_login(&device.get(&challenge)?)?);
    Ok(())
}

#[test]
fn a_syncable_passkey_is_refused_where_passkeys_must_be_device_bound() -> Test {
    let bound = |config: SsoConfig| config.device_bound_passkeys();
    let w = World::with(bound)?;
    let cookie = w.recover(1)?;
    let mut synced = Device::ed25519(1)?;
    synced.flags |= ELIGIBLE | BACKED_UP;
    refused(&w.enroll(&cookie, &synced)?);
    synced.flags = PRESENT | VERIFIED | ELIGIBLE;
    refused(&w.enroll(&cookie, &synced)?);
    let mut device = Device::ed25519(2)?;
    assert_eq!(w.enroll(&cookie, &device)?.status, 204);
    w.sign_in(&mut device)?;
    // A passkey that becomes eligible to sync afterwards is refused too.
    device.flags |= ELIGIBLE;
    let challenge = w.login_challenge()?;
    refused(&w.finish_login(&device.get(&challenge)?)?);
    // Without the policy the same synced passkey is welcome.
    let open = World::open()?;
    synced.flags |= BACKED_UP;
    enrolled(&open, 1, &synced)?;
    open.sign_in(&mut synced)?;
    // Backed up but never eligible is malformed everywhere.
    synced.flags = PRESENT | VERIFIED | BACKED_UP;
    let challenge = open.login_challenge()?;
    refused(&open.finish_login(&synced.get(&challenge)?)?);
    Ok(())
}

#[test]
fn a_challenge_is_answered_once_and_lapses_after_five_minutes() -> Test {
    let w = World::open()?;
    let mut device = Device::p256(1)?;
    enrolled(&w, 1, &device)?;
    let challenge = w.login_challenge()?;
    let assertion = device.get(&challenge)?;
    assert_eq!(w.finish_login(&assertion)?.status, 200);
    refused(&w.finish_login(&assertion)?);
    let fresh = device.get(&challenge)?;
    refused(&w.finish_login(&fresh)?);
    let late = w.login_challenge()?;
    let in_time = w.login_challenge()?;
    w.clock.advance(Duration::from_secs(299))?;
    assert_eq!(w.finish_login(&device.get(&in_time)?)?.status, 200);
    w.clock.advance(Duration::from_secs(1))?;
    refused(&w.finish_login(&device.get(&late)?)?);
    // A challenge nobody drew is refused like a lapsed one.
    refused(&w.finish_login(&device.get(&[7; 32])?)?);
    Ok(())
}

#[test]
fn a_counter_that_falls_back_marks_a_cloned_passkey() -> Test {
    let w = World::open()?;
    let mut device = Device::ed25519(1)?;
    device.count = 5;
    enrolled(&w, 1, &device)?;
    w.sign_in(&mut device)?;
    for count in [5, 3, 0] {
        device.count = count;
        let challenge = w.login_challenge()?;
        refused(&w.finish_login(&device.get(&challenge)?)?);
    }
    device.count = 7;
    w.sign_in(&mut device)?;
    // A synced passkey reports zero every time, and zero stays welcome.
    let mut synced = Device::p256(2)?;
    (synced.count, synced.step) = (0, 0);
    enrolled(&w, 2, &synced)?;
    w.sign_in(&mut synced)?;
    w.sign_in(&mut synced)?;
    Ok(())
}

#[test]
fn client_data_with_a_repeated_key_or_another_ceremony_type_is_refused() -> Test {
    let w = World::open()?;
    let mut device = Device::p256(1)?;
    enrolled(&w, 1, &device)?;
    let challenge = w.login_challenge()?;
    let honest = String::from_utf8(device.client_data("get", &challenge))?;
    let repeated = honest.replacen('{', r#"{"type":"webauthn.create","#, 1);
    let renamed = honest.replace("webauthn.get", "webauthn.create");
    let cross = honest.replace(r#""crossOrigin":false"#, r#""crossOrigin":true"#);
    for forged in [repeated, renamed, cross] {
        refused(&w.finish_login(&device.answer(forged.into_bytes())?)?);
    }
    assert_eq!(
        w.finish_login(&device.answer(honest.into_bytes())?)?.status,
        200
    );
    Ok(())
}

#[test]
fn an_attestation_out_of_canonical_cbor_order_is_refused() -> Test {
    let w = World::open()?;
    let cookie = w.recover(1)?;
    let device = Device::ed25519(1)?;
    let begun = w.post("/auth/passkey/register/begin", Some(&cookie), b"")?;
    let challenge = begun.decode::<CeremonyChallenge>()?;
    assert_eq!(challenge.rp_id.as_str(), RP_ID);
    assert_eq!(challenge.user.as_bytes(), &*subject(1).principal_key());
    let client_data = device.client_data("create", &challenge.challenge);
    let data = cbor_bytes(&device.auth_data(true));
    let reordered = attestation([
        ("fmt", cbor_text("none")),
        ("authData", data.clone()),
        ("attStmt", cbor_map(&[])),
    ]);
    let repeated = attestation([
        ("fmt", cbor_text("none")),
        ("fmt", cbor_text("none")),
        ("authData", data),
    ]);
    for object in [reordered, repeated] {
        refused(&w.register(&cookie, &object, &client_data)?);
    }
    let (object, client_data) = device.create(&challenge.challenge);
    assert_eq!(w.register(&cookie, &object, &client_data)?.status, 204);
    // The same passkey cannot be registered a second time.
    refused(&w.enroll(&cookie, &device)?);
    Ok(())
}

#[test]
fn auth_routes_take_only_binary_bodies() -> Test {
    let w = World::open()?;
    let json = "Content-Type: application/json\r\n";
    let reply = w.send("POST", "/auth/passkey/login/begin", json, b"")?;
    refused(&reply);
    let form = "Content-Type: application/x-www-form-urlencoded\r\n";
    refused(&w.send("POST", "/auth/passkey/login/begin", form, b"")?);
    refused(&w.send("POST", "/auth/passkey/login/begin", "", b"")?);
    assert_eq!(w.post("/auth/passkey/login/begin", None, b"")?.status, 200);
    Ok(())
}

#[test]
fn signing_out_ends_the_browser_session_and_clears_its_cookie() -> Test {
    let w = World::open()?;
    let mut device = Device::p256(1)?;
    enrolled(&w, 1, &device)?;
    let (cookie, session) = w.sign_in(&mut device)?;
    let verifier = w
        .sso
        .identity()
        .verifier(TokenPolicy::HybridPqOnly, AUDIENCE);
    let family = verifier
        .verify(session.access_token.as_str(), NOW)?
        .session_id;
    let out = w.post("/auth/logout", Some(&cookie), b"")?;
    assert_eq!(out.status, 204);
    assert!(out
        .header("Set-Cookie")
        .ok_or("cleared")?
        .contains("Max-Age=0"));
    assert!(!w.sso.identity().is_family_active(family)?);
    refused(&w.get("/auth/session", Some(&cookie))?);
    refused(&w.post("/auth/stepup/begin", Some(&cookie), b"")?);
    refused(&w.post("/auth/passkey/register/begin", Some(&cookie), b"")?);
    Ok(())
}

#[test]
fn the_typescript_client_carries_this_builds_binary_tags() -> Test {
    fn tag<T: worth_query_decl::WorthBinaryValue>() -> String {
        format!("0x{:016x}n", T::FINGERPRINT.wire_tag())
    }
    let ts = worth_sso::WorthSso::typescript_client();
    assert!(!ts.contains("TAG_") && !ts.contains("import "));
    for expected in [
        tag::<CeremonyChallenge>(),
        tag::<BrowserSession>(),
        tag::<worth_sso::PasskeyAssertion>(),
        tag::<worth_sso::StepUpAssertion>(),
        tag::<NewPasskey>(),
        tag::<TotpEnroll>(),
        tag::<TotpSecret>(),
        tag::<TotpSignIn>(),
        tag::<RecoveryRedeem>(),
        tag::<AuthTxView>(),
        tag::<AuthTxComplete>(),
        tag::<Redirect>(),
    ] {
        assert!(ts.contains(&expected), "{expected}");
    }
    assert!(ts.contains(r#"export function createWorthAuth(base = "/auth")"#));
    for method in [
        "signInWithPasskey",
        "registerPasskey",
        "stepUp",
        "session",
        "signOut",
        "authTx",
    ] {
        assert!(ts.contains(&format!("{method}(")), "{method}");
    }
    Ok(())
}
