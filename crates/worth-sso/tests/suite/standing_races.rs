//! The identity home decides every standing it acts on inside the attempt
//! that acts: a deactivation landing between a sign-in's check and its
//! commit runs the sign-in again, which refuses it and lands nothing. One
//! home read through two handles agrees at once on every family, subject
//! and key. Each race lands on the calling thread, with no sleep.
use super::fixture::*;
use std::sync::{Arc, Mutex, PoisonError};
use worth_query_host::Home;
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::TransactionFeed;
use worth_sso::*;
use worth_value::{Clock, Error as ValueError, ManualClock, MonotonicInstant};

type Interruption = Box<dyn FnOnce() + Send>;

/// A clock that, once armed, lands one interruption at the given wall
/// reading after it: another caller's operation, between two steps of
/// the call reading the clock. It counts every reading.
pub struct Interrupting {
    clock: ManualClock,
    armed: Mutex<Option<(u32, Interruption)>>,
    readings: Mutex<u32>,
}

impl Interrupting {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            clock: ManualClock::new(NOW),
            armed: Mutex::new(None),
            readings: Mutex::new(0),
        })
    }

    pub fn arm(&self, at_reading: u32, interrupt: impl FnOnce() + Send + 'static) {
        let mut armed = self.armed.lock().unwrap_or_else(PoisonError::into_inner);
        *armed = Some((at_reading, Box::new(interrupt)));
    }

    /// Whether the armed interruption landed.
    pub fn landed(&self) -> bool {
        self.armed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
    }

    /// How many readings `run` takes.
    pub fn readings<T>(&self, run: impl FnOnce() -> T) -> (T, u32) {
        let count = || *self.readings.lock().unwrap_or_else(PoisonError::into_inner);
        let before = count();
        let answer = run();
        (answer, count() - before)
    }
}

impl Clock for Interrupting {
    fn monotonic(&self) -> MonotonicInstant {
        self.clock.monotonic()
    }

    fn wall(&self) -> Result<worth_query_decl::Timestamp, ValueError> {
        *self.readings.lock().unwrap_or_else(PoisonError::into_inner) += 1;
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

/// An identity home on an interrupting clock.
pub struct Raced {
    pub idp: IdentityHome,
    pub home: Home<Identity>,
    pub clock: Arc<Interrupting>,
}

impl Raced {
    pub fn open() -> Test<Self> {
        let clock = Interrupting::new();
        let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([3; 32]));
        let custody = Arc::new(Custody::new()?).key_custody();
        let (home, _) =
            worth_query_open::HomeBuilder::<Identity>::new(RamMedia::new(&RamDisk::new()), config)
                .provide(custody.clone())
                .open()?;
        let idp = IdentityHome::open(home.clone(), custody)?;
        Ok(Self { idp, home, clock })
    }
}

type Attempted = fn(&IdentityHome) -> Result<(), Error>;

/// Each call that begins a session or a code for an active subject, and
/// the clock reading inside its attempt, after its subject check.
const ACTING: [(&str, Attempted, u32); 2] = [
    (
        "sign-in",
        |idp| idp.issue_session(auth(subject(1))).map(drop),
        2,
    ),
    ("code", |idp| idp.issue_code(auth(subject(1))).map(drop), 2),
];

/// Deactivates subject 1 in `home`'s directory alone, signing nothing
/// out: only the standing a call read can stop it.
fn deactivate(home: &Home<Identity>) -> Result<(), worth_query_host::Error> {
    let g = worth_query_ops::OpsHome::new(home).governance();
    g.deactivate_principal(g.find_principal(&subject(1).principal_key())?.0)
}

#[test]
fn a_deactivation_landing_mid_attempt_reruns_the_call_which_refuses_and_lands_nothing() -> Test {
    for (name, call, reading) in ACTING {
        // The readings of a deactivation, and of the call it then refuses
        // outright.
        let r = Raced::open()?;
        r.idp.register_subject(subject(1))?;
        let deactivating = r.clock.readings(|| deactivate(&r.home)).1;
        let (outright, refusing) = r.clock.readings(|| call(&r.idp));
        assert_refused!(outright, Error::PrincipalSuspended, name);

        let r = Raced::open()?;
        r.idp.register_subject(subject(1))?;
        let landed: Arc<Mutex<Option<TransactionFeed>>> = Arc::default();
        let (home, after) = (r.home.clone(), landed.clone());
        r.clock.arm(reading, move || {
            deactivate(&home).unwrap_or_default();
            let feed = worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .subscribe_transactions()
                .ok();
            *after.lock().unwrap_or_else(PoisonError::into_inner) = feed;
        });
        let (raced, readings) = r.clock.readings(|| call(&r.idp));
        assert!(r.clock.landed(), "{name}: the deactivation landed");
        assert_refused!(raced, Error::PrincipalSuspended, name);
        assert!(
            readings > deactivating + refusing,
            "{name}: the attempt that saw its subject active ran again"
        );
        let feed = landed.lock().unwrap_or_else(PoisonError::into_inner).take();
        let feed = feed.ok_or("the deactivation subscribed")?;
        assert_eq!(feed.poll()?, Ok(Vec::new()), "{name}: nothing landed");
        r.idp.register_subject(subject(1))?;
        feed.poll()?.map_err(|_| "the window kept every event")?;
        call(&r.idp)?;
        let published = feed.poll()?.map_err(|_| "the window kept every event")?;
        assert!(!published.is_empty(), "{name}: a call that lands is told");
    }
    Ok(())
}

/// A second handle on `idp`'s home, as another process would open it.
fn second_handle(idp: &Idp) -> Test<IdentityHome> {
    Ok(IdentityHome::open(
        idp.home.clone(),
        idp.custody.key_custody(),
    )?)
}

#[test]
fn a_family_ended_through_another_handle_is_refused_at_once() -> Test {
    let idp = Idp::new()?;
    let other = second_handle(&idp)?;
    let (phone, laptop) = (idp.sign_in(1)?, idp.sign_in(2)?);
    let view = idp.idp.revocations();
    assert!(view.is_active(&phone.family_id, NOW));
    assert!(view.is_active(&laptop.family_id, NOW));
    other.logout(phone.family_id)?;
    other.deactivate_subject(subject(2))?;
    assert!(!view.is_active(&phone.family_id, NOW));
    assert!(!view.is_active(&laptop.family_id, NOW));
    assert!(!idp.idp.is_family_active(phone.family_id)?);
    Ok(())
}

#[test]
fn a_key_rotated_and_retired_through_another_handle_moves_every_ring_at_once() -> Test {
    let idp = Idp::new()?;
    let (other, tokens) = (second_handle(&idp)?, idp.tokens());
    let before = idp.sign_in(1)?;
    let old = other.rotate_signing_key()?;
    let ring = idp.idp.ring();
    assert_eq!(ring.active_key()?, other.ring().active_key()?);
    assert_eq!(ring.state(old)?, Some(KeyState::Retiring));
    let mut worker = idp.idp.worker()?;
    let published = idp.idp.publish_watermark()?;
    while worker.step()? > 0 {}
    assert!(
        worker.wake_deadline().is_some_and(|at| at > NOW),
        "nothing is due out"
    );
    other.retire_signing_key(old)?;
    assert_eq!(ring.state(old)?, Some(KeyState::Retired));
    assert_refused!(
        tokens.verify(&before.access, NOW),
        Error::RetiredKey(refused) if refused == old
    );
    assert!(
        worker.step()? >= 1,
        "a retirement triggers immediate publish"
    );
    assert_ne!(idp.idp.publish_watermark()?, published);
    Ok(())
}
