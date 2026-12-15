//! Step-up: a user-verified passkey assertion over the challenge binding
//! principal, intent, coverage and a drawn nonce becomes the one
//! `FreshAuthProof` a sealed PIN's reveal accepts, over HTTP and through
//! `SessionSecrets`, and never a second time.
use super::{fixture::*, passkey_device::*, sso_world::*};
use std::{
    sync::{mpsc, Arc},
    thread,
    time::Duration,
};
use worth_http::StepUpChallenge;
use worth_query_host::{reveal_intent, FreshAuthIssuer, GrantTarget, IntentDigest};
use worth_sso::{step_up_challenge, Error, StepUpAssertion};

/// A signed-in owner with a passkey: the browser's cookie and token.
fn owner(w: &World, device: &mut Device) -> Test<(String, String)> {
    let cookie = w.recover(1)?;
    assert_eq!(w.enroll(&cookie, device)?.status, 204);
    let (cookie, session) = w.sign_in(device)?;
    Ok((cookie, session.access_token.as_str().to_owned()))
}

fn intent(w: &World) -> (IntentDigest, GrantTarget) {
    (
        reveal_intent(w.locker, Locker::PIN),
        GrantTarget::Entity(w.locker.id()),
    )
}

/// The nonce `/auth/stepup/begin` draws for the browser holding `cookie`.
fn nonce(w: &World, cookie: &str) -> Test<[u8; 32]> {
    let begun = w
        .post("/auth/stepup/begin", Some(cookie), b"")?
        .decode::<CeremonyChallenge>()?;
    assert_eq!(begun.user.as_bytes(), &*subject(1).principal_key());
    Ok(begun.challenge)
}

/// `device`'s answer to a step-up for `intent` over `coverage`.
fn answer(
    device: &mut Device,
    nonce: [u8; 32],
    intent: &IntentDigest,
    coverage: &[GrantTarget],
) -> Test<StepUpAssertion> {
    let challenge = step_up_challenge(&subject(1).principal_key(), intent, coverage, &nonce);
    Ok(StepUpAssertion::new(nonce, device.get(&challenge)?))
}

fn reveal(w: &World, token: &str, body: &[u8]) -> Test<Reply> {
    let headers = format!("Authorization: Bearer {token}\r\nSecret-Operation: reveal\r\n");
    w.send("POST", "/pin", &headers, body)
}

fn plaintext() -> Test<Vec<u8>> {
    binary(&Pin::new(CANARY)?)
}

#[test]
fn a_refused_reveal_names_the_step_up_and_its_answer_reveals_once() -> Test {
    let w = World::open()?;
    let mut device = Device::p256(1)?;
    let (cookie, token) = owner(&w, &mut device)?;
    let (intent, target) = intent(&w);
    let denied = reveal(&w, &token, b"")?;
    assert_eq!(denied.status, 401);
    let named = StepUpChallenge::new(intent, [target]).header_value();
    assert_eq!(denied.header("WWW-Authenticate"), Some(&*named));
    let body = binary(&answer(
        &mut device,
        nonce(&w, &cookie)?,
        &intent,
        &[target],
    )?)?;
    let revealed = reveal(&w, &token, &body)?;
    assert_eq!((revealed.status, &revealed.body), (200, &plaintext()?));
    assert_eq!(reveal(&w, &token, &body)?.raw, denied.raw);
    for output in [
        &denied.raw,
        &w.post("/auth/stepup/begin", Some(&cookie), b"")?.raw,
    ] {
        assert!(!output.windows(CANARY.len()).any(|b| b == CANARY.as_bytes()));
    }
    Ok(())
}

#[test]
fn the_issued_proof_reveals_through_session_secrets_once() -> Test {
    let w = World::open()?;
    let mut device = Device::ed25519(1)?;
    let (cookie, _) = owner(&w, &mut device)?;
    let (intent, target) = intent(&w);
    let assertion = answer(&mut device, nonce(&w, &cookie)?, &intent, &[target])?;
    let proof = assertion
        .prove(&w.issuer, w.owner, intent, [target])
        .ok_or("a proof")?;
    let session = w.app.session(w.owner)?;
    let secrets = session.secrets();
    let revealed = secrets.reveal(w.locker, Locker::PIN, &proof, &*w.keys, &w.kms)?;
    assert_eq!(revealed.expose().as_str(), CANARY);
    assert!(secrets
        .reveal(w.locker, Locker::PIN, &proof, &*w.keys, &w.kms)
        .is_err());
    Ok(())
}

#[test]
fn an_assertion_for_another_intent_coverage_or_principal_proves_nothing() -> Test {
    let w = World::open()?;
    let mut device = Device::p256(1)?;
    let (cookie, _) = owner(&w, &mut device)?;
    let (intent, target) = intent(&w);
    let elsewhere = IntentDigest::new([9; 32]);
    let other = GrantTarget::Branch(worth_query_host::MAIN);
    for (signed, coverage) in [
        (elsewhere, vec![target]),
        (intent, vec![other]),
        (intent, vec![target, other]),
    ] {
        let assertion = answer(&mut device, nonce(&w, &cookie)?, &signed, &coverage)?;
        assert!(assertion
            .prove(&w.issuer, w.owner, intent, [target])
            .is_none());
    }
    // The answer for one intent cannot be spent on another.
    let assertion = answer(&mut device, nonce(&w, &cookie)?, &intent, &[target])?;
    assert!(assertion
        .prove(&w.issuer, w.owner, elsewhere, [target])
        .is_none());
    // Nor by another principal, even one the identity home knows.
    let stranger = join(&w.app, 2)?;
    let assertion = answer(&mut device, nonce(&w, &cookie)?, &intent, &[target])?;
    assert!(assertion
        .prove(&w.issuer, stranger, intent, [target])
        .is_none());
    let assertion = answer(&mut device, nonce(&w, &cookie)?, &intent, &[target])?;
    assert!(assertion
        .prove(&w.issuer, w.owner, intent, [target])
        .is_some());
    Ok(())
}

#[test]
fn a_step_up_demands_verification_whatever_sign_in_demands() -> Test {
    let w = World::with(|config| config.user_verification(false))?;
    let mut device = Device::p256(1)?;
    device.flags = PRESENT;
    let (cookie, _) = owner(&w, &mut device)?;
    let (intent, target) = intent(&w);
    let assertion = answer(&mut device, nonce(&w, &cookie)?, &intent, &[target])?;
    assert!(assertion
        .prove(&w.issuer, w.owner, intent, [target])
        .is_none());
    device.flags = PRESENT | VERIFIED;
    let assertion = answer(&mut device, nonce(&w, &cookie)?, &intent, &[target])?;
    assert!(assertion
        .prove(&w.issuer, w.owner, intent, [target])
        .is_some());
    Ok(())
}

#[test]
fn a_lapsed_nonce_a_stale_proof_or_a_suspended_subject_reveals_nothing() -> Test {
    let w = World::open()?;
    let mut device = Device::ed25519(1)?;
    let (cookie, _) = owner(&w, &mut device)?;
    let (intent, target) = intent(&w);
    let lapsed = answer(&mut device, nonce(&w, &cookie)?, &intent, &[target])?;
    let stale = answer(&mut device, nonce(&w, &cookie)?, &intent, &[target])?;
    let stale = stale
        .prove(&w.issuer, w.owner, intent, [target])
        .ok_or("a proof")?;
    w.clock.advance(Duration::from_secs(300))?;
    assert!(lapsed.prove(&w.issuer, w.owner, intent, [target]).is_none());
    let session = w.app.session(w.owner)?;
    assert!(session
        .secrets()
        .reveal(w.locker, Locker::PIN, &stale, &*w.keys, &w.kms)
        .is_err());
    let suspended = answer(&mut device, nonce(&w, &cookie)?, &intent, &[target])?;
    w.sso.identity().deactivate_subject(subject(1))?;
    assert!(suspended
        .prove(&w.issuer, w.owner, intent, [target])
        .is_none());
    Ok(())
}

#[test]
fn an_unbound_step_up_authenticator_refuses_and_binds_once() -> Test {
    let w = World::open()?;
    let mut device = Device::p256(1)?;
    let (cookie, _) = owner(&w, &mut device)?;
    let (intent, target) = intent(&w);
    let unbound = FreshAuthIssuer::new(w.sso.step_up_authenticator());
    let assertion = answer(&mut device, nonce(&w, &cookie)?, &intent, &[target])?;
    assert!(assertion
        .prove(&unbound, w.owner, intent, [target])
        .is_none());
    assert_refused!(w.step_up.bind(&w.app), Error::InvalidConfig);
    Ok(())
}

#[test]
fn racing_reveals_of_one_answer_release_the_pin_once() -> Test {
    let w = Arc::new(World::open()?);
    let mut device = Device::p256(1)?;
    let (cookie, token) = owner(&w, &mut device)?;
    let (intent, target) = intent(&w);
    let body = binary(&answer(
        &mut device,
        nonce(&w, &cookie)?,
        &intent,
        &[target],
    )?)?;
    let (sent, received) = mpsc::channel();
    for _ in 0..2 {
        let (w, token, body, sent) = (Arc::clone(&w), token.clone(), body.clone(), sent.clone());
        thread::spawn(move || {
            let status = reveal(&w, &token, &body)
                .map(|r| r.status)
                .map_err(|e| e.to_string());
            drop(sent.send(status));
        });
    }
    let mut statuses = (0..2)
        .map(|_| {
            received
                .recv_timeout(Duration::from_secs(20))
                .map_err(|_| "a reveal did not finish in 20 s")
        })
        .collect::<Result<Result<Vec<u16>, String>, _>>()??;
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 401]);
    Ok(())
}
