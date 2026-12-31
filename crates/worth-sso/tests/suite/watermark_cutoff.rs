//! A watermark is signed as of one instant: the revocations it holds are
//! the ones live at its own `issued_at`, whatever the clock did meanwhile.
use std::sync::{
    atomic::{AtomicI64, Ordering},
    Arc,
};
use std::time::Duration;

use worth_query_decl::Timestamp;
use worth_query_open::{Clock, CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_sso::*;

use super::{
    fixture::{auth, subject, Custody, Test, AUDIENCE, HOME},
    workloads::bearer,
};

const START: i64 = 10_000_000;
/// How far each clock read moves the clock while a watermark publishes.
const LEAP: i64 = 1_000_000;

/// A clock every read of `wall` moves by `step` microseconds.
struct SteppingClock {
    base: ManualClock,
    micros: AtomicI64,
    step: AtomicI64,
}

impl Clock for SteppingClock {
    fn monotonic(&self) -> worth_value::MonotonicInstant {
        self.base.monotonic()
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        let step = self.step.load(Ordering::SeqCst);
        let read = self.micros.fetch_add(step, Ordering::SeqCst);
        Ok(Timestamp::from_unix_micros(read))
    }
}

/// Each round ends one session, then publishes with its token's expiry
/// falling one clock read later than in the round before, so the expiry
/// falls between every two successive reads a publish makes. A delta issued
/// while the token still lives must revoke it.
#[test]
fn a_watermark_revokes_every_token_alive_at_its_issue_time_as_the_clock_advances() -> Test {
    let clock = Arc::new(SteppingClock {
        base: ManualClock::new(Timestamp::from_unix_micros(START)),
        micros: AtomicI64::new(START),
        step: AtomicI64::new(1),
    });
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([78; 32]));
    let custody = Arc::new(Custody::new()?).key_custody();
    let (home, _) =
        worth_query_open::HomeBuilder::<Identity>::new(RamMedia::new(&RamDisk::new()), config)
            .provide(custody.clone())
            .open()?;
    let idp = IdentityHome::open(home, custody)?;
    let sub = subject(7);
    idp.register_subject(sub)?;
    let session = |secs| {
        idp.issue_session(SubjectAuth {
            ttl: Duration::from_secs(secs),
            refresh_ttl: Duration::from_secs(300),
            ..auth(sub)
        })
    };

    let (mut alive, mut expired) = (0, 0);
    for reads_before_expiry in 0..12 {
        let revoked = session(30)?;
        let control = session(120)?;
        idp.logout(revoked.family_id)?;
        let last_instant = revoked.expires_at.unix_micros() - 1;
        clock
            .micros
            .store(last_instant - reads_before_expiry * LEAP, Ordering::SeqCst);
        clock.step.store(LEAP, Ordering::SeqCst);
        let signed = idp.publish_watermark()?;
        clock.step.store(1, Ordering::SeqCst);

        let policy = RevocationPolicy {
            max_staleness: Duration::from_secs(60),
        };
        let cache = FederatedRevocationCache::new(idp.ring().verifying_keys()?, policy)?;
        let now = clock.wall()?;
        let lag = i64::try_from(cache.apply(&signed, now)?.lag_micros)?;
        let issued_at = Timestamp::from_unix_micros(now.unix_micros() - lag);
        if issued_at >= revoked.expires_at {
            expired += 1;
            continue;
        }
        alive += 1;
        let door = SsoAuthenticator::federated_to_identity_home(
            cache,
            TokenPolicy::HybridPqOnly,
            AUDIENCE,
        );
        door.verify(&bearer(&control.access)?, issued_at)?;
        let answer = door.verify(&bearer(&revoked.access)?, issued_at);
        assert!(
            matches!(answer, Err(Error::FamilyRevoked)),
            "expiry {reads_before_expiry} reads in: {answer:?}"
        );
    }
    assert!(
        alive > 0 && expired > 0,
        "the expiry must cross the issue time: {alive} alive, {expired} expired"
    );
    Ok(())
}
