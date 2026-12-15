//! Ending sign-ins at the front door: one device, every device of a
//! subject, a deactivated subject and a replayed refresh token each close
//! exactly the streams they end, and refuse the requests that follow.
use super::{fixture::*, front_door::*};
use http::{header::AUTHORIZATION, HeaderMap, HeaderValue};
use worth_sso::*;

#[test]
fn ending_one_login_closes_its_stream_and_leaves_the_other_device_signed_in() -> Test {
    let w = World::open()?;
    let mut r = w.server.reactor()?;
    let (phone, laptop) = (w.login(CLERK)?, w.login(CLERK)?);
    let ended = subscribe(&mut r, &phone.access)?;
    let kept = subscribe(&mut r, &laptop.access)?;
    w.idp.idp.logout(phone.family_id)?;
    w.set_balance(61)?;
    assert!(!streams(&mut r, ended)?);
    assert!(streams(&mut r, kept)?);
    assert_eq!(status(&mut r, &phone.access)?, "401");
    assert_eq!(status(&mut r, &laptop.access)?, "200");
    assert!(!w.idp.idp.is_family_active(phone.family_id)?);
    assert!(w.idp.idp.is_family_active(laptop.family_id)?);
    assert_refused!(
        w.idp.idp.rotate_refresh(&phone.refresh, AUDIENCE),
        Error::FamilyRevoked
    );
    assert_eq!(status(&mut r, &w.login(CLERK)?.access)?, "200");
    Ok(())
}

#[test]
fn signing_out_everywhere_ends_every_device_of_that_subject_alone() -> Test {
    let w = World::open()?;
    let mut r = w.server.reactor()?;
    let (phone, laptop, teller) = (w.login(CLERK)?, w.login(CLERK)?, w.login(TELLER)?);
    let streams_of = [&phone, &laptop, &teller].map(|s| subscribe(&mut r, &s.access));
    let [phone_stream, laptop_stream, teller_stream] = streams_of;
    w.idp.idp.logout_everywhere(subject(CLERK))?;
    w.set_balance(61)?;
    assert!(!streams(&mut r, phone_stream?)?);
    assert!(!streams(&mut r, laptop_stream?)?);
    assert!(streams(&mut r, teller_stream?)?);
    for ended in [&phone, &laptop] {
        assert_eq!(status(&mut r, &ended.access)?, "401");
        assert!(!w.idp.idp.is_family_active(ended.family_id)?);
        assert_refused!(
            w.idp.idp.rotate_refresh(&ended.refresh, AUDIENCE),
            Error::FamilyRevoked
        );
    }
    assert_eq!(status(&mut r, &teller.access)?, "200");
    // A sign-in after the sign-out is a new one, and stands.
    let next = w.login(CLERK)?;
    assert_eq!(status(&mut r, &next.access)?, "200");
    assert!(w.idp.idp.is_family_active(next.family_id)?);
    Ok(())
}

#[test]
fn a_deactivated_subject_is_refused_everywhere_until_nothing_of_it_stands() -> Test {
    let w = World::open()?;
    let mut r = w.server.reactor()?;
    let (clerk, teller) = (w.login(CLERK)?, w.login(TELLER)?);
    let code = w.idp.idp.issue_code(auth(subject(CLERK)))?;
    let ended = subscribe(&mut r, &clerk.access)?;
    let kept = subscribe(&mut r, &teller.access)?;
    w.idp.idp.deactivate_subject(subject(CLERK))?;
    w.set_balance(61)?;
    assert!(!streams(&mut r, ended)?);
    assert!(streams(&mut r, kept)?);
    assert_eq!(status(&mut r, &clerk.access)?, "401");
    assert_refused!(
        w.idp.idp.issue_session(auth(subject(CLERK))),
        Error::PrincipalSuspended
    );
    assert_refused!(
        w.idp.idp.exchange_code(&code, AUDIENCE),
        Error::PrincipalSuspended
    );
    assert_refused!(
        w.idp.idp.rotate_refresh(&clerk.refresh, AUDIENCE),
        Error::FamilyRevoked
    );
    assert!(!w.idp.idp.is_family_active(clerk.family_id)?);
    assert_eq!(status(&mut r, &teller.access)?, "200");
    Ok(())
}

#[test]
fn a_replayed_refresh_token_closes_the_stream_of_the_token_it_rotated_to() -> Test {
    let w = World::open()?;
    let mut r = w.server.reactor()?;
    let first = w.login(CLERK)?;
    let second = w.idp.idp.rotate_refresh(&first.refresh, AUDIENCE)?;
    let stream = subscribe(&mut r, &second.access)?;
    assert_refused!(
        w.idp.idp.rotate_refresh(&first.refresh, AUDIENCE),
        Error::TokenReuseDetected
    );
    w.set_balance(61)?;
    assert!(!streams(&mut r, stream)?);
    assert_eq!(status(&mut r, &second.access)?, "401");
    assert_refused!(
        w.idp.idp.rotate_refresh(&second.refresh, AUDIENCE),
        Error::FamilyRevoked
    );
    Ok(())
}

#[test]
fn the_reason_an_ended_login_is_refused_is_that_it_ended() -> Test {
    let idp = Idp::new()?;
    let credentials = idp.idp.authenticator(TokenPolicy::HybridPqOnly, AUDIENCE);
    let bearer = |issued: &IssuedSession| -> Test<HeaderMap> {
        let value = HeaderValue::from_str(&format!("Bearer {}", issued.access))?;
        Ok(HeaderMap::from_iter([(AUTHORIZATION, value)]))
    };
    let (phone, laptop) = (idp.sign_in(CLERK)?, idp.sign_in(CLERK)?);
    idp.idp.logout(phone.family_id)?;
    assert_refused!(
        credentials.verify(&bearer(&phone)?, NOW),
        Error::FamilyRevoked
    );
    assert!(credentials.verify(&bearer(&laptop)?, NOW).is_ok());
    Ok(())
}
