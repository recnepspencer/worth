//! Ending sign-ins at the front door: one device, every device of a
//! subject, a deactivated subject and a replayed refresh token each close
//! exactly the streams they end, and refuse the requests that follow.
use super::{fixture::*, front_door::*};
use http::{header::AUTHORIZATION, HeaderMap, HeaderValue};
use std::{
    sync::{mpsc, Arc, Mutex, PoisonError},
    thread,
    time::Duration,
};
use worth_query_host::{CursorKey, Home, HomeConfig, RamDisk, RamMedia};
use worth_sso::*;
use worth_value::{Clock, Error as ValueError, ManualClock, MonotonicInstant};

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

type Interruption = Box<dyn FnOnce() + Send>;

/// A clock that, once armed, lands one interruption at the given wall
/// reading after it: another caller's operation, between two steps of
/// the call reading the clock.
struct Interrupting {
    clock: ManualClock,
    armed: Mutex<Option<(u32, Interruption)>>,
}

impl Interrupting {
    fn arm(&self, at_reading: u32, interrupt: impl FnOnce() + Send + 'static) {
        let mut armed = self.armed.lock().unwrap_or_else(PoisonError::into_inner);
        *armed = Some((at_reading, Box::new(interrupt)));
    }
}

impl Clock for Interrupting {
    fn monotonic(&self) -> MonotonicInstant {
        self.clock.monotonic()
    }

    fn wall(&self) -> Result<worth_query_host::Timestamp, ValueError> {
        let due = {
            let mut armed = self.armed.lock().unwrap_or_else(PoisonError::into_inner);
            match armed.take() {
                Some((1, interrupt)) => Some(interrupt),
                Some((reading, interrupt)) => {
                    *armed = Some((reading - 1, interrupt));
                    None
                }
                None => None,
            }
        };
        if let Some(interrupt) = due {
            interrupt();
        }
        self.clock.wall()
    }
}

#[test]
fn a_sign_in_racing_the_deactivation_of_its_subject_never_stands() -> Test {
    let clock = Arc::new(Interrupting {
        clock: ManualClock::new(NOW),
        armed: Mutex::new(None),
    });
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([3; 32]));
    let (home, _) = Home::<Identity>::open(RamMedia::new(&RamDisk::new()), config)?;
    let idp = IdentityHome::open(home, Arc::new(Custody::new()?).key_custody())?;
    idp.register_subject(subject(CLERK))?;
    let (deactivated, done) = (mpsc::channel(), mpsc::channel());
    let (by, landed) = (idp.clone(), deactivated.0);
    // A sign-in reads the time as its attempt opens, holding the home's
    // published state, where no commit can land; then for its own terms,
    // inside the attempt and after its subject check: the deactivation
    // lands there, once the sign-in has seen its subject active.
    clock.arm(2, move || {
        // A send fails only once the test stopped waiting.
        (landed.send(by.deactivate_subject(subject(CLERK)).is_ok())).unwrap_or_default();
    });
    let (signing, finished) = (idp.clone(), done.0);
    thread::spawn(move || {
        (finished.send(signing.issue_session(auth(subject(CLERK))))).unwrap_or_default();
    });
    let raced = (done.1.recv_timeout(Duration::from_secs(30)))
        .map_err(|_| "the sign-in never finished: the deactivation could not land")?;
    assert_eq!(deactivated.1.try_recv(), Ok(true));
    // Whether the sign-in landed before the deactivation or ran after it,
    // nothing of it stands, even once the subject is active again.
    idp.register_subject(subject(CLERK))?;
    match raced {
        Err(Error::PrincipalSuspended) => {}
        Ok(session) => {
            assert!(!idp.is_family_active(session.family_id)?);
            assert_refused!(
                idp.rotate_refresh(&session.refresh, AUDIENCE),
                Error::FamilyRevoked
            );
        }
        Err(other) => return Err(other.into()),
    }
    Ok(())
}
