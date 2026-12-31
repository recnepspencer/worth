//! What an App Home's federated cache lets stand: a token stands while
//! the key that signed it is trusted, whichever token of its session the
//! App Home saw first, and a revocation the window has dropped never
//! readmits a token that a slower App Home clock still thinks is live.
use super::{federation::*, fixture::*, front_door::*, workloads::*};
use std::time::Duration;
use worth_http::HttpAuthenticator;
use worth_query_decl::Timestamp;
use worth_sso::*;

const ENDPOINT: &str = "https://idp.example.com/oauth/token";
/// How far the App Home's clock runs behind its identity home's.
const SKEW: Duration = Duration::from_secs(5);

/// Whose session the tokens are.
#[derive(Clone, Copy, Debug)]
enum Holder {
    User,
    Workload,
}

/// How the holder gets its next token.
enum Renew {
    Refresh(RefreshTokenSecret),
    Assert(HybridSigningKey),
}

/// Two tokens of one session: `older` signed by `retiring`, `newer` by
/// the key that replaced it, a second later.
struct Rotated {
    w: World,
    cache: FederatedRevocationCache,
    retiring: KeyId,
    older: String,
    newer: String,
}

fn assertion(key: &HybridSigningKey, jti: u8, now: Timestamp) -> Test<String> {
    let exp = Timestamp::from_unix_micros(now.unix_micros() + 60_000_000);
    Ok(key.client_assertion(WORKER, ENDPOINT, [jti; 16], exp)?)
}

/// The holder's first token, from the identity home's first key.
fn first(idp: &Idp, holder: Holder) -> Test<(String, Renew)> {
    let now = idp.home.clock()?;
    Ok(match holder {
        Holder::User => {
            idp.idp.register_subject(subject(CLERK))?;
            let auth = SubjectAuth {
                ttl: Duration::from_secs(60),
                refresh_ttl: Duration::from_secs(600),
                ..auth(subject(CLERK))
            };
            let issued = idp.idp.issue_session(auth)?;
            (issued.access, Renew::Refresh(issued.refresh))
        }
        Holder::Workload => {
            let key = workload_key()?;
            idp.idp
                .register_workload(spec(WORKER, key.verifying_key().clone())?)?;
            let token = idp
                .idp
                .workload_token(&assertion(&key, 1, now)?, ENDPOINT, None)?;
            (token.access, Renew::Assert(key))
        }
    })
}

fn rotated(holder: Holder) -> Test<Rotated> {
    let mut made = None;
    let w = World::admitting(|idp| {
        let (older, renew) = first(idp, holder)?;
        let retiring = idp.idp.rotate_signing_key()?;
        let pinned = idp.idp.ring().verifying_keys()?;
        let policy = RevocationPolicy {
            max_staleness: STALE,
        };
        let cache = FederatedRevocationCache::new(pinned, policy)?;
        made = Some((older, renew, retiring, cache.clone()));
        let policy = TokenPolicy::HybridPqOnly;
        Ok(SsoAuthenticator::federated_to_identity_home(
            cache, policy, AUDIENCE,
        ))
    })?;
    let (older, renew, retiring, cache) = made.ok_or("the world made a cache")?;
    w.admit(b"worth:workload:indexer", 9)?;
    w.idp.clock.advance(Duration::from_secs(1))?;
    let newer = match renew {
        Renew::Refresh(refresh) => w.idp.idp.rotate_refresh(&refresh, AUDIENCE)?.access,
        Renew::Assert(key) => {
            let signed = assertion(&key, 2, now(&w)?)?;
            w.idp.idp.workload_token(&signed, ENDPOINT, None)?.access
        }
    };
    let (old, new) = (
        UnverifiedToken::parse(&older)?,
        UnverifiedToken::parse(&newer)?,
    );
    assert_eq!((old.key_id(), new.key_id() == retiring), (retiring, false));
    Ok(Rotated {
        w,
        cache,
        retiring,
        older,
        newer,
    })
}

#[test]
fn a_session_across_a_key_rotation_stands_on_its_new_key_and_ends_on_the_retired_one() -> Test {
    for holder in [Holder::User, Holder::Workload] {
        for older_first in [true, false] {
            let case = (holder, older_first);
            let Rotated {
                w,
                cache,
                retiring,
                older,
                newer,
            } = rotated(holder)?;
            deliver(&w, &cache)?;
            let mut r = w.server.reactor()?;
            let arrivals = if older_first {
                [&older, &newer]
            } else {
                [&newer, &older]
            };
            let mut opened = Vec::new();
            for token in arrivals {
                assert_eq!(status(&mut r, token)?, "200", "{case:?}");
                opened.push(subscribe(&mut r, token)?);
            }
            let (older_stream, newer_stream) = match (older_first, opened.as_slice()) {
                (true, &[first, second]) => (first, second),
                (false, &[first, second]) => (second, first),
                _ => return Err("two streams".into()),
            };

            let idp = &w.idp.idp;
            let mut worker = idp.worker()?;
            while worker.step()? > 0 {}
            let current = now(&w)?;
            assert!(
                worker.wake_deadline().is_some_and(|at| at > current),
                "{case:?}"
            );
            idp.retire_signing_key(retiring)?;
            // A retired key triggers the scheduled watermark publish immediately.
            assert!(worker.step()? >= 1, "{case:?}");
            deliver(&w, &cache)?;
            assert_eq!(status(&mut r, &older)?, "401", "{case:?}");
            assert_eq!(status(&mut r, &newer)?, "200", "{case:?}");
            w.set_balance(70)?;
            assert!(!streams(&mut r, older_stream)?, "{case:?}");
            assert!(streams(&mut r, newer_stream)?, "{case:?}");
        }
    }
    Ok(())
}

/// The App Home's clock, `SKEW` behind the identity home's.
fn app_now(idp: &Idp) -> Test<Timestamp> {
    let micros = i64::try_from(SKEW.as_micros())?;
    Ok(Timestamp::from_unix_micros(
        idp.home.clock()?.unix_micros() - micros,
    ))
}

#[test]
fn a_revocation_the_window_dropped_never_readmits_a_token_a_slower_clock_thinks_live() -> Test {
    for deactivated in [false, true] {
        let idp = Idp::new()?;
        let policy = RevocationPolicy {
            max_staleness: STALE,
        };
        let cache = FederatedRevocationCache::new(idp.idp.ring().verifying_keys()?, policy)?;
        let credentials = SsoAuthenticator::federated_to_identity_home(
            cache.clone(),
            TokenPolicy::HybridPqOnly,
            AUDIENCE,
        );
        // The window keeps a logout for the family's access lifetime, and
        // a deactivation for the longest any access token lives.
        let ttl = if deactivated { MAX_ACCESS_TTL } else { TTL };
        idp.idp.register_subject(subject(CLERK))?;
        let issued = idp.idp.issue_session(SubjectAuth {
            ttl,
            refresh_ttl: MAX_ACCESS_TTL * 2,
            ..auth(subject(CLERK))
        })?;
        let headers = bearer(&issued.access)?;
        let publish = |idp: &Idp| -> Test<Timestamp> {
            let app = app_now(idp)?;
            cache.apply(&idp.idp.publish_watermark()?, app)?;
            Ok(app)
        };

        let app = publish(&idp)?;
        let caller = credentials.authenticate(&headers, app).ok_or("admitted")?;
        if deactivated {
            idp.idp.deactivate_subject(subject(CLERK))?;
        } else {
            idp.idp.logout(issued.family_id)?;
        }
        let app = publish(&idp)?;
        assert!(credentials.authenticate(&headers, app).is_none());
        assert!(!credentials.is_session_active(&caller, app));

        // The identity home's clock reaches the token's expiry and drops
        // the revocation; the App Home's clock has not reached it yet.
        idp.clock.advance(ttl)?;
        let app = publish(&idp)?;
        assert!(app < issued.expires_at, "deactivated: {deactivated}");
        assert!(
            credentials.authenticate(&headers, app).is_none(),
            "deactivated: {deactivated}"
        );
        assert!(
            !credentials.is_session_active(&caller, app),
            "deactivated: {deactivated}"
        );
    }
    Ok(())
}
