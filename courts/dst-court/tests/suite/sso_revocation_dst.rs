//! An App Home following its identity home's signed revocation watermark
//! across a network that partitions, delays, reorders, repeats, drops and
//! corrupts the deltas, while subjects sign in, refresh, sign out, sign
//! out everywhere and are deactivated, and the clock lands on every
//! staleness and expiry boundary to the microsecond.
//!
//! The oracle records the order of every call and the instant each delta
//! was signed. After every step it holds the App Home's cache and
//! authenticator to it: a delta applies exactly when its epoch is higher
//! and it is not yet stale, refusing changes nothing; the cache is fresh
//! until exactly `max_staleness` after its newest delta was signed; a
//! request and an open stream are admitted exactly while the cache is
//! fresh, the token unexpired and its family not ended before that delta;
//! so no family is admitted `max_staleness` after it ended.

mod world;

use dst_court::{Matrix, Rng, Trace};
use worth_http::HttpAuthenticator;
use worth_query_host::Timestamp;
use worth_sso::{Error, SignedRevocationDelta};

use super::matrix_run::run_matrix;
use world::{bearer, Applied, Family, Sent, World, MAX_STALENESS, MOST_FAMILIES, SUBJECTS};

pub const MATRIX: Matrix = Matrix::new("sso_revocation_dst", 24, 120);

#[test]
fn sso_revocation_dst() {
    let coverage = std::cell::RefCell::new(super::coverage::Coverage::default());
    run_matrix(&MATRIX, |seed, steps, trace| {
        coverage.borrow_mut().absorb(simulate(seed, steps, trace));
    });
    coverage.into_inner().covers(&[
        "delta applied",
        "replayed or rolled-back delta refused",
        "stale delta refused",
        "corrupted delta refused",
        "late delta applied after a partition healed",
        "admitted a microsecond before staleness",
        "refused at the staleness instant",
        "stream closed at the staleness instant",
        "partition failed closed on a live token",
        "sign-out reached the app home",
        "sign-out everywhere reached the app home",
        "deactivation reached the app home",
        "refresh of an ended family refused",
    ]);
}

#[derive(Clone, Copy, Debug)]
enum Op {
    SignIn(u8),
    Refresh(usize),
    Logout(usize),
    Everywhere(u8),
    Deactivate(u8),
    Publish,
    Deliver(usize),
    Corrupt(usize, usize),
    Drop(usize),
    Partition,
    Heal,
    /// By some microseconds, to a microsecond before the cache goes
    /// stale, to the instant it does, or to a token's expiry.
    Advance(u8, u64),
}

impl std::fmt::Display for Op {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

fn draw(rng: &mut Rng, w: &World) -> Op {
    let (families, sent) = (w.families.len() as u64, w.sent.len() as u64);
    let subject = rng.below(u64::from(SUBJECTS)) as u8;
    loop {
        return match rng.below(16) {
            0 | 1 if w.families.len() < MOST_FAMILIES => Op::SignIn(subject),
            2 if families > 0 => Op::Refresh(rng.below(families) as usize),
            3 if families > 0 => Op::Logout(rng.below(families) as usize),
            4 if rng.below(3) == 0 => Op::Everywhere(subject),
            5 if rng.below(6) == 0 => Op::Deactivate(subject),
            6 | 7 => Op::Publish,
            8..=10 if sent > 0 => Op::Deliver(rng.below(sent) as usize),
            11 if sent > 0 => Op::Corrupt(rng.below(sent) as usize, rng.next_u64() as usize),
            12 if sent > 0 => Op::Drop(rng.below(sent) as usize),
            13 => Op::Partition,
            14 => Op::Heal,
            15 => Op::Advance(rng.below(4) as u8, 1 + rng.below(5_000_000)),
            _ => continue,
        };
    }
}

fn simulate(seed: u64, steps: usize, trace: &mut Trace) -> super::coverage::Coverage {
    let mut rng = Rng::new(seed);
    let mut w = World::create();
    for step in 0..steps {
        let op = draw(&mut rng, &w);
        trace.op(step, op);
        let before = w.fresh();
        apply(&mut w, op);
        trace.note(format!(
            "now {}, applied epoch {:?}",
            w.now(),
            w.applied.map(|a| a.epoch)
        ));
        check(&mut w, op, before);
    }
    w.coverage
}

fn apply(w: &mut World, op: Op) {
    match op {
        Op::SignIn(n) => {
            let issued = w.idp.issue_session(World::auth(n));
            match (w.active[n as usize], issued) {
                (true, Ok(session)) => {
                    let family = Family {
                        subject: n,
                        session,
                        ended: None,
                        ended_at: None,
                        ended_by: "",
                        stream: None,
                    };
                    w.families.push(family);
                }
                (false, Err(Error::PrincipalSuspended)) => {}
                (active, other) => panic!("sign-in of active={active} answered {other:?}"),
            }
        }
        Op::Refresh(i) => {
            let (ended, refresh) = (
                w.families[i].ended.is_some(),
                &w.families[i].session.refresh,
            );
            match (ended, w.idp.rotate_refresh(refresh, world::AUDIENCE)) {
                (false, Ok(next)) => {
                    w.families[i].session = next;
                    w.families[i].stream = None;
                }
                (true, Err(Error::FamilyRevoked)) => {
                    w.coverage.note("refresh of an ended family refused")
                }
                (ended, other) => panic!("refresh of ended={ended} answered {other:?}"),
            }
        }
        Op::Logout(i) => {
            w.idp
                .logout(w.families[i].session.family_id)
                .expect("a sign-out");
            let id = w.families[i].session.family_id;
            w.end("sign-out reached the app home", |f| {
                f.session.family_id == id
            });
        }
        Op::Everywhere(n) => {
            w.idp
                .logout_everywhere(world::subject(n))
                .expect("a sign-out everywhere");
            w.end("sign-out everywhere reached the app home", |f| {
                f.subject == n
            });
        }
        Op::Deactivate(n) => {
            if w.active[n as usize] {
                w.idp
                    .deactivate_subject(world::subject(n))
                    .expect("a deactivation");
                w.active[n as usize] = false;
                w.end("deactivation reached the app home", |f| f.subject == n);
            }
        }
        Op::Publish => {
            let delta = w
                .idp
                .publish_watermark()
                .expect("a few families fit one delta");
            w.published += 1;
            let epoch = w.published;
            w.sent.push(Sent {
                delta,
                epoch,
                issued_at: w.now(),
                event: w.events,
            });
        }
        Op::Deliver(i) if !w.partitioned => deliver(w, i),
        Op::Corrupt(i, at) if !w.partitioned => {
            let mut bytes = w.sent[i].delta.as_bytes().to_vec();
            let at = at % bytes.len();
            bytes[at] ^= 0x5a;
            let health = w.cache.health(Timestamp::from_unix_micros(w.now()));
            let refused = w.cache.apply(
                &SignedRevocationDelta::from_bytes(&bytes),
                Timestamp::from_unix_micros(w.now()),
            );
            assert!(refused.is_err(), "a delta corrupted at byte {at} applied");
            assert_eq!(
                w.cache.health(Timestamp::from_unix_micros(w.now())),
                health,
                "a refused delta changed the cache"
            );
            w.coverage.note("corrupted delta refused");
        }
        Op::Drop(i) => {
            w.sent.remove(i);
        }
        Op::Deliver(..) | Op::Corrupt(..) => {}
        Op::Partition => w.partitioned = true,
        Op::Heal => w.partitioned = false,
        Op::Advance(how, by) => advance(w, how, by),
    }
}

fn deliver(w: &mut World, i: usize) {
    let now = w.now();
    let sent = &w.sent[i];
    let newer = w.applied.is_none_or(|a| sent.epoch > a.epoch);
    let expected = newer && now < sent.issued_at + MAX_STALENESS;
    let result = w.cache.apply(&sent.delta, Timestamp::from_unix_micros(now));
    match (expected, result) {
        (true, Ok(health)) => {
            assert_eq!(health.epoch, sent.epoch, "the applied epoch");
            let stale_before = !w.fresh();
            w.applied = Some(Applied {
                epoch: sent.epoch,
                issued_at: sent.issued_at,
                event: sent.event,
            });
            w.coverage.note("delta applied");
            if stale_before && now > sent.issued_at {
                w.coverage
                    .note("late delta applied after a partition healed");
            }
        }
        (false, Err(Error::DeltaRefused)) if !newer => {
            w.coverage.note("replayed or rolled-back delta refused")
        }
        (false, Err(Error::DeltaRefused)) => w.coverage.note("stale delta refused"),
        (expected, other) => panic!(
            "delivering epoch {} expected {expected}, got {other:?}",
            sent.epoch
        ),
    }
}

fn advance(w: &mut World, how: u8, by: u64) {
    let now = w.now();
    let expiry = w
        .families
        .iter()
        .map(|f| f.session.expires_at.unix_micros())
        .find(|&at| at > now);
    let target = match (how, w.fresh_until(), expiry) {
        (1, Some(until), _) if until - 1 > now => until - 1,
        (2, Some(until), _) if until > now => until,
        (3, _, Some(at)) => at,
        _ => now + by as i64,
    };
    w.advance_to(target);
}

fn check(w: &mut World, op: Op, fresh_before: bool) {
    let now = w.now();
    let at = Timestamp::from_unix_micros(now);
    let health = w.cache.health(at);
    assert_eq!(
        health.epoch,
        w.applied.map_or(0, |a| a.epoch),
        "the cache's epoch"
    );
    assert_eq!(health.staleness_breached, !w.fresh(), "staleness at {now}");
    let fresh_until = w.cache.fresh_until().map(Timestamp::unix_micros);
    assert_eq!(fresh_until, w.fresh_until(), "when the cache goes stale");
    let at_boundary = fresh_before && w.fresh_until() == Some(now);
    let mut reached = Vec::new();
    for i in 0..w.families.len() {
        let family = &w.families[i];
        let expires_at = family.session.expires_at.unix_micros();
        let live = now < expires_at;
        let expected = w.admits(family, expires_at);
        if let Some(ended_at) = family.ended_at
            && now >= ended_at + MAX_STALENESS
        {
            assert!(!expected, "the oracle admits a family ended at {ended_at}");
        }
        if let Some(caller) = &family.stream {
            let stands = w.app_home.is_session_active(caller, at);
            let until = caller.expires_at.map(Timestamp::unix_micros);
            let expected = w.admits(family, until.unwrap_or(i64::MIN));
            assert_eq!(stands, expected, "family {i}'s stream stands at {now}");
            let deadline = w
                .app_home
                .standing_deadline(caller, at)
                .map(Timestamp::unix_micros);
            assert_eq!(deadline, fresh_until, "family {i}'s stream deadline");
            if at_boundary && !stands && until.is_some_and(|until| now < until) {
                reached.push("stream closed at the staleness instant");
            }
        }
        let admitted = w.app_home.verify(&bearer(&family.session.access), at);
        assert_eq!(
            admitted.is_ok(),
            expected,
            "family {i} at {now}: {admitted:?}"
        );
        if matches!(op, Op::Advance(..)) && admitted.is_ok() && w.fresh_until() == Some(now + 1) {
            reached.push("admitted a microsecond before staleness");
        }
        if at_boundary && live {
            reached.push("refused at the staleness instant");
        }
        if w.partitioned && !w.fresh() && w.applied.is_some() && live && family.ended.is_none() {
            reached.push("partition failed closed on a live token");
        }
        let known = w
            .applied
            .zip(family.ended)
            .is_some_and(|(a, ended)| ended <= a.event);
        if known && live && w.fresh() {
            reached.push(family.ended_by);
        }
        if let Ok(caller) = admitted {
            w.families[i].stream = Some(caller);
        }
    }
    for situation in reached {
        w.coverage.note(situation);
    }
}
