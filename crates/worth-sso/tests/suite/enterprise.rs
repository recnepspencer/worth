//! The bank as an enterprise runs it: a passkey user and a user of an
//! external provider side by side on the board's `/ws` stream, a step-up
//! revealing the safe's sealed combination, and a provider's SCIM client
//! offboarding its user mid-stream, mid-sign-in, and for good, however
//! its email address is handed on.
use super::{
    enterprise_world::*,
    fixture::*,
    front_door::{status, streams, subscribe},
    mock_idp::*,
    passkey_device::Device,
    provider_keys::{ask, reply},
    scim::{hex, patch, standing, user},
    sso_world::{binary, CeremonyChallenge, Front, Reply},
};
use bank_program::{BoundedString, Safe};
use std::time::Duration;
use worth_query_host::{reveal_intent, GrantTarget, PrincipalStatus};
use worth_sso::*;

const ALICE: &str = "00u-alice";

fn alice_key() -> Vec<u8> {
    format!("idp:{OKTA}:sub:{ALICE}").into_bytes()
}

/// `active` set to `value` by the provider's SCIM client.
fn set_active(w: &Enterprise, token: &str, value: bool) -> Test<Reply> {
    let op = format!(r#"{{"op":"replace","path":"active","value":{value}}}"#);
    w.scim(
        "PATCH",
        &format!("/scim/v2/Users/{}", hex(ALICE)),
        token,
        &patch(&[&op]),
    )
}

/// Okta's client provisions Alice, and the bank admits her principal.
fn provisioned(w: &Enterprise) -> Test<String> {
    let token = w.scim_token(OKTA, 1)?;
    let created = w.scim(
        "POST",
        "/scim/v2/Users",
        &token,
        &user(ALICE, "alice@corp", true),
    )?;
    assert_eq!(created.status, 201, "{}", created.text()?);
    member(&w.bank, &alice_key(), 3)?;
    Ok(token)
}

fn with_email(email: &'static str) -> impl FnOnce(&mut Claims) {
    move |claims| drop(claims.insert("email", quote(email)))
}

/// The safe's combination, revealed for `token` once `body` proves it.
fn reveal(w: &Enterprise, token: &str, body: &[u8]) -> Test<Reply> {
    let headers = format!("Authorization: Bearer {token}\r\nSecret-Operation: reveal\r\n");
    w.send("POST", "/safe", &headers, body)
}

#[test]
fn a_passkey_user_and_a_provider_user_share_the_bank_until_scim_offboards_one() -> Test {
    let w = Enterprise::open()?;
    let scim = provisioned(&w)?;
    member(&w.bank, &subject(2).principal_key(), 2)?;
    let mut device = Device::p256(1)?;
    let enrolled = w.recover(2)?;
    assert_eq!(w.enroll(&enrolled, &device)?.status, 204);
    let (teller_cookie, teller) = w.sign_in(&mut device)?;
    let teller = teller.access_token.as_str().to_owned();
    let signed_in = w.federate(OKTA, ALICE, with_email("alice@corp"))?;
    let (alice_cookie, alice) = w.signed_in(&signed_in)?;
    let alice = alice.access_token.as_str().to_owned();
    let mut r = w.server.reactor()?;
    let (teller_stream, alice_stream) = (subscribe(&mut r, &teller)?, subscribe(&mut r, &alice)?);
    w.set_balance(60)?;
    assert!(streams(&mut r, teller_stream)? && streams(&mut r, alice_stream)?);
    // The teller's passkey, asked again, reveals the sealed combination.
    let (intent, target) = (
        reveal_intent(w.safe, Safe::COMBINATION),
        GrantTarget::Entity(w.safe.id()),
    );
    assert_eq!(reveal(&w, &teller, b"")?.status, 401);
    let begun = w.post("/auth/stepup/begin", Some(&teller_cookie), b"")?;
    let nonce = begun.decode::<CeremonyChallenge>()?.challenge;
    let challenge = step_up_challenge(&subject(2).principal_key(), &intent, &[target], &nonce);
    let proof = binary(&StepUpAssertion::new(nonce, device.get(&challenge)?))?;
    let revealed = reveal(&w, &teller, &proof)?;
    let combination = binary(&BoundedString::<64>::new(COMBINATION)?)?;
    assert_eq!((revealed.status, &revealed.body), (200, &combination));
    // Offboarded by SCIM: Alice's stream ends at the next change, before
    // any other request of hers is admitted; the teller's carries on.
    let offboarded = set_active(&w, &scim, false)?;
    assert!(
        offboarded.text()?.contains(r#""active":false"#),
        "{}",
        offboarded.text()?
    );
    w.set_balance(61)?;
    assert!(!streams(&mut r, alice_stream)?);
    assert!(streams(&mut r, teller_stream)?);
    assert_eq!(status(&mut r, &alice)?, "401");
    assert_eq!(status(&mut r, &teller)?, "200");
    // Her browser's session cannot be refreshed, nor a new one begun.
    let refreshed = w.get("/auth/session", Some(&alice_cookie))?;
    let anonymous = w.get("/auth/session", None)?;
    assert_eq!((refreshed.status, &refreshed.raw), (401, &anonymous.raw));
    assert_eq!(w.federate(OKTA, ALICE, |_| {})?.status, 401);
    assert_eq!(standing(&w, OKTA, ALICE)?, PrincipalStatus::Suspended);
    // Reactivated, she signs in afresh; what was ended stays ended.
    assert_eq!(set_active(&w, &scim, true)?.status, 200);
    let (_, again) = w.signed_in(&w.federate(OKTA, ALICE, |_| {})?)?;
    assert_eq!(status(&mut r, again.access_token.as_str())?, "200");
    assert_eq!(status(&mut r, &alice)?, "401");
    assert_eq!(w.get("/auth/session", Some(&alice_cookie))?.status, 401);
    Ok(())
}

#[test]
fn an_email_handed_to_another_user_reaches_none_of_its_old_holders_standing() -> Test {
    let w = Enterprise::open()?;
    let scim = provisioned(&w)?;
    let (_, alice) = w.signed_in(&w.federate(OKTA, ALICE, with_email("alice@corp"))?)?;
    assert_eq!(alice.principal_key.as_bytes(), &*alice_key());
    let gone = w.scim(
        "DELETE",
        &format!("/scim/v2/Users/{}", hex(ALICE)),
        &scim,
        "",
    )?;
    assert_eq!(gone.status, 204);
    // The provider hands her address, and her old user name, to Mallory.
    let mallory = user("00u-mallory", "alice@corp", true);
    assert_eq!(
        w.scim("POST", "/scim/v2/Users", &scim, &mallory)?.status,
        201
    );
    let claims = |c: &mut Claims| {
        for name in ["email", "preferred_username", "upn"] {
            c.insert(name, quote("alice@corp"));
        }
        c.insert("email_verified", "true".into());
    };
    let (_, session) = w.signed_in(&w.federate(OKTA, "00u-mallory", claims)?)?;
    assert_eq!(
        session.principal_key.as_bytes(),
        b"idp:okta:sub:00u-mallory"
    );
    // Mallory holds none of Alice's grants, and Alice stays offboarded.
    let mut r = w.server.reactor()?;
    assert_ne!(status(&mut r, session.access_token.as_str())?, "200");
    assert_eq!(standing(&w, OKTA, ALICE)?, PrincipalStatus::Suspended);
    assert_eq!(standing(&w, OKTA, "00u-mallory")?, PrincipalStatus::Active);
    Ok(())
}

#[test]
fn a_user_offboarded_while_their_sign_in_waits_on_the_provider_is_not_signed_in() -> Test {
    let w = Enterprise::open()?;
    provisioned(&w)?;
    assert_eq!(w.federate(OKTA, ALICE, |_| {})?.status, 302);
    // A new key, so the callback must fetch the provider's keys again.
    w.okta.rotate(vec![SigningKey::es256("okta-2")?]);
    w.clock.advance(Duration::from_secs(60))?;
    let scim = w.scim_token(OKTA, 2)?;
    let begun = w.begin(OKTA)?;
    let claims = w.okta.claims(ALICE, &begun.nonce, w.now()?);
    w.okta.answer("code-5", &w.okta.sign(&claims)?, "access-5");
    let (began, release) = w.okta.hold();
    let mut r = w.server.reactor()?;
    let path = format!(
        "/auth/federation/callback/{OKTA}?code=code-5&state={}",
        begun.state
    );
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: app.example.com\r\nCookie: worth_sso_rp={}\r\n\r\n",
        begun.state
    );
    let waiting = ask(&mut r, request.as_bytes())?;
    began.recv_timeout(super::sso_world::PATIENCE)?;
    assert_eq!(set_active(&w, &scim, false)?.status, 200);
    release.send(())?;
    let answer = reply(&mut r, waiting)?;
    assert!(answer.starts_with("HTTP/1.1 401 "), "{answer}");
    assert!(!answer.contains("Set-Cookie: worth_sso="), "{answer}");
    assert_eq!(standing(&w, OKTA, ALICE)?, PrincipalStatus::Suspended);
    Ok(())
}
