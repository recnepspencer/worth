//! An App Home following its identity home's signed revocation
//! watermark: it trusts only deltas both halves of a pinned key sign,
//! each with a higher epoch, and from the instant its newest delta is
//! older than its policy allows it refuses every token and closes every
//! stream, until a fresh delta resumes what was never revoked.
use super::{fixture::*, front_door::*, workloads::*};
use bank_program::Bank;
use std::time::Duration;
use worth_http::Reactor;
use worth_query_decl::Timestamp;
use worth_sso::*;

pub const STALE: Duration = Duration::from_secs(20);
const ENDPOINT: &str = "https://idp.example.com/oauth/token";
const ED25519_HALF: usize = 64;

/// A bank home that admits by a cache pinning its identity home's keys.
pub fn federated() -> Test<(World, FederatedRevocationCache)> {
    let mut made = None;
    let w = World::admitting(|idp| {
        let pinned = idp.idp.ring().verifying_keys()?;
        let policy = RevocationPolicy {
            max_staleness: STALE,
        };
        let cache = FederatedRevocationCache::new(pinned, policy)?;
        made = Some(cache.clone());
        let policy = TokenPolicy::HybridPqOnly;
        Ok(SsoAuthenticator::federated_to_identity_home(
            cache, policy, AUDIENCE,
        ))
    })?;
    Ok((w, made.ok_or("the world made a cache")?))
}

pub fn now(w: &World) -> Test<Timestamp> {
    Ok(w.idp.home.clock()?)
}

/// Publishes the identity home's watermark and delivers it.
pub fn deliver(w: &World, cache: &FederatedRevocationCache) -> Test<RevocationHealth> {
    let delta = w.idp.idp.publish_watermark()?;
    Ok(cache.apply(&delta, now(w)?)?)
}

/// Signs subject `n` in with tokens that outlive the staleness bound.
pub fn sign_in(w: &World, n: u8) -> Test<IssuedSession> {
    w.idp.idp.register_subject(subject(n))?;
    let (ttl, refresh_ttl) = (Duration::from_secs(60), Duration::from_secs(600));
    let auth = SubjectAuth {
        ttl,
        refresh_ttl,
        ..auth(subject(n))
    };
    Ok(w.idp.idp.issue_session(auth)?)
}

fn after(at: Timestamp, by: Duration) -> Test<Timestamp> {
    Ok(Timestamp::from_unix_micros(
        at.unix_micros() + i64::try_from(by.as_micros())?,
    ))
}

/// `delta` with the byte `from_end` bytes before its end inverted.
fn flipped(delta: &SignedRevocationDelta, from_end: usize) -> Test<SignedRevocationDelta> {
    let bytes = delta.as_bytes();
    let at = bytes
        .len()
        .checked_sub(from_end)
        .ok_or("inside the delta")?;
    Ok(SignedRevocationDelta::from_bytes(&flip(bytes, at)?))
}

fn turn(r: &mut Reactor<'_, Bank>, id: worth_http::ConnectionId) -> Test<(bool, Vec<u8>)> {
    step(r, id, &[])
}

#[test]
fn a_tampered_rolled_back_or_stale_delta_is_refused_and_refreshes_nothing() -> Test {
    let (w, cache) = federated()?;
    let first = w.idp.idp.publish_watermark()?;
    let health = cache.apply(&first, now(&w)?)?;
    assert_eq!(
        (health.epoch, health.lag_micros, health.staleness_breached),
        (1, 0, false)
    );
    let fresh = cache.fresh_until();
    assert_eq!(fresh, Some(after(NOW, STALE)?));

    w.idp.clock.advance(Duration::from_secs(5))?;
    let second = w.idp.idp.publish_watermark()?;
    let tampered = [
        flipped(&second, 1)?,
        flipped(&second, ED25519_HALF + 1)?,
        flipped(&second, second.as_bytes().len() - 4)?,
    ];
    for (n, delta) in tampered.iter().enumerate() {
        assert_refused!(cache.apply(delta, now(&w)?), Error::DeltaRefused, n);
        assert_eq!(cache.fresh_until(), fresh, "tampered delta {n}");
    }
    assert_refused!(cache.apply(&first, now(&w)?), Error::DeltaRefused);
    assert_eq!(cache.apply(&second, now(&w)?)?.epoch, 2);
    assert_refused!(cache.apply(&second, now(&w)?), Error::DeltaRefused);
    let fresh = cache.fresh_until();

    let stranger = Idp::new()?.idp.publish_watermark()?;
    assert_refused!(cache.apply(&stranger, now(&w)?), Error::DeltaRefused);
    let third = w.idp.idp.publish_watermark()?;
    w.idp.clock.advance(STALE)?;
    assert_refused!(cache.apply(&third, now(&w)?), Error::DeltaRefused);
    assert_eq!(cache.fresh_until(), fresh);
    let health = cache.health(now(&w)?);
    assert_eq!(
        (health.epoch, health.lag_micros, health.staleness_breached),
        (2, 20_000_000, true)
    );
    Ok(())
}

#[test]
fn a_cache_refuses_a_staleness_its_identity_home_cannot_meet() -> Test {
    let pinned = Idp::new()?.idp.ring().verifying_keys()?;
    let policy = RevocationPolicy {
        max_staleness: PUBLISH_INTERVAL,
    };
    assert_refused!(
        FederatedRevocationCache::new(pinned, policy),
        Error::InvalidConfig
    );
    assert_eq!(
        RevocationPolicy::default().max_staleness,
        Duration::from_secs(30)
    );
    Ok(())
}

#[test]
fn admission_fails_closed_at_the_instant_the_cache_goes_stale() -> Test {
    let (w, cache) = federated()?;
    let clerk = sign_in(&w, CLERK)?;
    let mut r = w.server.reactor()?;
    assert_eq!(status(&mut r, &clerk.access)?, "401");
    deliver(&w, &cache)?;
    assert_eq!(status(&mut r, &clerk.access)?, "200");
    let id = subscribe(&mut r, &clerk.access)?;
    // Staleness comes before the 30 second keepalive, so it sets the wake.
    assert_eq!(r.next_timeout()?, Some(STALE));

    w.idp.clock.advance(STALE.saturating_sub(TICK))?;
    assert_eq!(r.next_timeout()?, Some(TICK));
    assert_eq!(turn(&mut r, id)?, (false, Vec::new()));
    assert_eq!(status(&mut r, &clerk.access)?, "200");
    assert!(!cache.health(now(&w)?).staleness_breached);

    w.idp.clock.advance(TICK)?;
    assert_eq!(r.next_timeout()?, Some(Duration::ZERO));
    assert_eq!(turn(&mut r, id)?, (true, REVOKED.to_vec()));
    assert_eq!(status(&mut r, &clerk.access)?, "401");
    assert!(cache.health(now(&w)?).staleness_breached);
    Ok(())
}

#[test]
fn a_fresh_watermark_after_a_partition_resumes_only_what_was_never_revoked() -> Test {
    let (w, cache) = federated()?;
    w.admit(&subject(3).principal_key(), 3)?;
    let ended = sign_in(&w, CLERK)?;
    let kept = sign_in(&w, TELLER)?;
    let deactivated = sign_in(&w, 3)?;
    deliver(&w, &cache)?;
    let mut r = w.server.reactor()?;
    let kept_stream = subscribe(&mut r, &kept.access)?;
    let ended_stream = subscribe(&mut r, &ended.access)?;

    // Partitioned: the identity home ends one sign-in and deactivates one
    // subject, and no delta reaches the App Home.
    w.idp.idp.logout(ended.family_id)?;
    w.idp.idp.deactivate_subject(subject(3))?;
    // What the App Home has not learned it admits, for at most the bound.
    assert_eq!(status(&mut r, &ended.access)?, "200");
    w.idp.clock.advance(STALE)?;
    for issued in [&ended, &kept, &deactivated] {
        assert_eq!(status(&mut r, &issued.access)?, "401");
    }
    assert_eq!(turn(&mut r, kept_stream)?, (true, REVOKED.to_vec()));
    assert_eq!(turn(&mut r, ended_stream)?, (true, REVOKED.to_vec()));

    assert_eq!(deliver(&w, &cache)?.epoch, 2);
    assert_eq!(status(&mut r, &kept.access)?, "200");
    assert_eq!(status(&mut r, &ended.access)?, "401");
    // The App Home still lists subject 3 active; the delta's cutoff ends it.
    assert_eq!(status(&mut r, &deactivated.access)?, "401");
    assert_refused!(
        w.idp.idp.issue_session(auth(subject(3))),
        Error::PrincipalSuspended
    );
    let again = sign_in(&w, CLERK)?;
    assert_eq!(status(&mut r, &again.access)?, "200");
    let stream = subscribe(&mut r, &again.access)?;
    w.set_balance(70)?;
    assert!(streams(&mut r, stream)?);
    Ok(())
}

#[test]
fn a_delegated_workload_token_ends_with_its_users_sign_out_but_its_own_does_not() -> Test {
    let (w, cache) = federated()?;
    let idp = &w.idp.idp;
    let key = workload_key()?;
    idp.register_workload(spec(WORKER, key.verifying_key().clone())?)?;
    w.admit(b"worth:workload:indexer", 9)?;
    let user = sign_in(&w, TELLER)?;
    let until = after(now(&w)?, Duration::from_secs(30))?;
    let past = after(user.refresh_expires_at, TICK)?;
    assert_refused!(
        idp.delegate(WORKER, user.family_id, past),
        Error::SessionRefused
    );
    let delegation = idp.delegate(WORKER, user.family_id, until)?;

    let signed = |jti: u8| -> Test<String> {
        let exp = after(now(&w)?, Duration::from_secs(60))?;
        Ok(key.client_assertion(WORKER, ENDPOINT, [jti; 16], exp)?)
    };
    let own = idp.workload_token(&signed(1)?, ENDPOINT, None)?;
    let acting = idp.workload_token(&signed(2)?, ENDPOINT, Some(delegation))?;
    assert_refused!(
        idp.workload_token(&signed(2)?, ENDPOINT, None),
        Error::AssertionReplayed
    );
    assert_refused!(
        idp.workload_token(&signed(3)?, "https://other/oauth/token", None),
        Error::AudienceRefused
    );
    assert_eq!(own.expires_at, after(now(&w)?, WORKLOAD_TTL)?);
    assert_eq!(acting.expires_at, until);
    let claims = idp
        .verifier(TokenPolicy::HybridPqOnly, AUDIENCE)
        .verify(&acting.access, now(&w)?)?;
    // It acts as the workload, for the workload's purpose, on the user's behalf.
    assert_eq!(&*claims.principal_key, b"worth:workload:indexer");
    assert_eq!(claims.purpose, Some(PURPOSE));
    let behalf = claims
        .workload
        .and_then(|c| c.on_behalf_of)
        .ok_or("on behalf of")?;
    assert_eq!(
        (&*behalf.subject, behalf.until),
        (&*subject(TELLER).principal_key(), until)
    );

    deliver(&w, &cache)?;
    let mut r = w.server.reactor()?;
    assert_eq!(status(&mut r, &acting.access)?, "200");
    idp.logout_everywhere(subject(TELLER))?;
    deliver(&w, &cache)?;
    assert_eq!(status(&mut r, &acting.access)?, "401");
    assert_eq!(status(&mut r, &user.access)?, "401");
    assert_eq!(status(&mut r, &own.access)?, "200");
    assert_refused!(
        idp.workload_token(&signed(4)?, ENDPOINT, Some(delegation)),
        Error::FamilyRevoked
    );

    idp.revoke_workload(WORKER)?;
    deliver(&w, &cache)?;
    assert_eq!(status(&mut r, &own.access)?, "401");
    assert_refused!(
        idp.workload_token(&signed(5)?, ENDPOINT, None),
        Error::WorkloadRevoked
    );
    Ok(())
}

#[test]
fn the_identity_worker_wakes_at_the_published_heartbeat_interval() -> Test {
    let idp = Idp::new()?;
    let mut worker = idp.idp.worker()?;
    for _ in 0..2 {
        assert!(worker.step()? > 0);
        // Publication itself signals the worker to re-read its schedule.
        worker.step()?;
        assert_eq!(worker.wake_in(idp.home.clock()?), Some(PUBLISH_INTERVAL));
        idp.clock.advance(PUBLISH_INTERVAL)?;
    }
    Ok(())
}
