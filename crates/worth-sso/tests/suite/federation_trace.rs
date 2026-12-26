//! Conformance with the `RevocationFederation` model in
//! `proofs/quint/sso/token_lifecycle.qnt`. One script drives a real
//! identity home's sign-outs, refreshes and watermarks into an App Home's
//! cache through a partition, a replayed delta, a late one and a pruned
//! revocation, observing what the App Home's authenticator admits. Its
//! ITF trace must equal the committed file, which `run_quint.py trace`
//! replays through `RevocationFederationTrace`. Set `WORTH_BLESS_TRACES=1`
//! to rewrite it after an intended change.
use super::{
    fixture::*,
    token_lifecycle_trace::{int, itf, set, string},
    workloads::bearer,
};
use std::time::Duration;
use worth_sso::*;

const TRACE: &str = include_str!("../../../../proofs/quint/sso/revocation_federation.itf.json");
/// The model's tick: an access token lives three, a cache stays fresh two.
const TICK: Duration = Duration::from_secs(10);

/// One call of the script; families are numbered from 1 as they signed in.
#[derive(Clone, Copy)]
enum Call {
    Publish,
    /// The delta the identity home signed under this epoch.
    Deliver(usize),
    End(usize),
    Refresh(usize),
    Advance,
    Partition,
    Heal,
}

const SCRIPT: [Call; 18] = [
    Call::Publish,
    Call::Deliver(1),
    Call::End(1),
    Call::Publish,
    Call::Deliver(2),
    Call::Advance,
    Call::Partition,
    Call::Publish,
    Call::Refresh(2),
    Call::Refresh(1),
    Call::Advance,
    Call::Heal,
    Call::Deliver(2),
    Call::Deliver(3),
    Call::Advance,
    Call::Publish,
    Call::Deliver(4),
    Call::Advance,
];

struct Bench {
    idp: Idp,
    cache: FederatedRevocationCache,
    app_home: SsoAuthenticator,
    sessions: Vec<IssuedSession>,
    sent: Vec<SignedRevocationDelta>,
    states: Vec<Vec<(&'static str, String)>>,
}

impl Bench {
    fn session(&mut self, n: usize) -> Test<&mut IssuedSession> {
        Ok(self.sessions.get_mut(n - 1).ok_or("no such family")?)
    }

    /// The call's op, family and named epoch, and what it answered.
    fn call(&mut self, call: Call) -> Test<((&'static str, usize, usize), &'static str)> {
        let now = self.idp.home.clock()?;
        Ok(match call {
            Call::Publish => {
                self.sent.push(self.idp.idp.publish_watermark()?);
                (("publish", 0, self.sent.len()), "ok")
            }
            Call::Deliver(epoch) => {
                let delta = self.sent.get(epoch - 1).ok_or("no such delta")?;
                let done = match self.cache.apply(delta, now) {
                    Ok(_) => "ok",
                    Err(Error::DeltaRefused) => "refused",
                    Err(other) => return Err(format!("unexpected: {other}").into()),
                };
                (("deliver", 0, epoch), done)
            }
            Call::End(n) => {
                let family = self.session(n)?.family_id;
                self.idp.idp.logout(family)?;
                (("end", n, 0), "ok")
            }
            Call::Refresh(n) => {
                let session = self.sessions.get(n - 1).ok_or("no such family")?;
                let done = match self.idp.idp.rotate_refresh(&session.refresh, AUDIENCE) {
                    Ok(next) => {
                        *self.session(n)? = next;
                        "ok"
                    }
                    Err(Error::FamilyRevoked) => "revoked",
                    Err(other) => return Err(format!("unexpected: {other}").into()),
                };
                (("refresh", n, 0), done)
            }
            Call::Advance => {
                self.idp.clock.advance(TICK)?;
                (("advance", 0, 0), "ok")
            }
            Call::Partition => (("partition", 0, 0), "ok"),
            Call::Heal => (("heal", 0, 0), "ok"),
        })
    }

    fn observe(&mut self, (op, family, named): (&str, usize, usize), done: &str) -> Test {
        let now = self.idp.home.clock()?;
        let mut admitted = Vec::new();
        for (index, session) in self.sessions.iter().enumerate() {
            if self.app_home.verify(&bearer(&session.access)?, now).is_ok() {
                admitted.push(index + 1);
            }
        }
        let health = self.cache.health(now);
        let pending = usize::from(!self.cache.missing_pages().is_empty());
        self.states.push(vec![
            ("op", string(op)),
            ("family", int(family)),
            ("named", int(named)),
            ("outcome", string(done)),
            ("admitted", set(&admitted)),
            ("epoch", int(usize::try_from(health.epoch)?)),
            ("pending", int(pending)),
            ("stale", health.staleness_breached.to_string()),
        ]);
        Ok(())
    }
}

#[test]
fn a_real_identity_home_and_app_home_follow_the_revocation_federation_model() -> Test {
    let idp = Idp::new()?;
    let policy = RevocationPolicy {
        max_staleness: 2 * TICK,
    };
    let cache = FederatedRevocationCache::new(idp.idp.ring().verifying_keys()?, policy)?;
    let app_home = SsoAuthenticator::federated_to_identity_home(
        cache.clone(),
        TokenPolicy::HybridPqOnly,
        AUDIENCE,
    );
    let mut sessions = Vec::new();
    for n in 1..=2 {
        idp.idp.register_subject(subject(n))?;
        let (ttl, refresh_ttl) = (3 * TICK, 60 * TICK);
        let auth = SubjectAuth {
            ttl,
            refresh_ttl,
            ..auth(subject(n))
        };
        sessions.push(idp.idp.issue_session(auth)?);
    }
    let mut bench = Bench {
        idp,
        cache,
        app_home,
        sessions,
        sent: Vec::new(),
        states: Vec::new(),
    };
    bench.observe(("open", 0, 0), "ok")?;
    for call in SCRIPT {
        let (args, done) = bench.call(call)?;
        bench.observe(args, done)?;
    }

    let produced = itf(&bench.states);
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        let committed = "../../proofs/quint/sso/revocation_federation.itf.json";
        std::fs::write(
            format!("{}/{committed}", env!("CARGO_MANIFEST_DIR")),
            &produced,
        )?;
        return Ok(());
    }
    assert_eq!(
        produced, TRACE,
        "revocation_federation.itf.json no longer matches production; replay it through the model and bless"
    );
    Ok(())
}

#[test]
fn multi_page_epoch_installs_atomically_and_preserves_pending_across_delayed_single_page() -> Test {
    let idp = Idp::new()?;
    let policy = RevocationPolicy {
        max_staleness: 2 * TICK,
    };
    let cache = FederatedRevocationCache::new(idp.idp.ring().verifying_keys()?, policy)?;
    let app_home = SsoAuthenticator::federated_to_identity_home(
        cache.clone(),
        TokenPolicy::HybridPqOnly,
        AUDIENCE,
    );
    let sub = subject(9);
    idp.idp.register_subject(sub.clone())?;
    let auth_req = || SubjectAuth {
        ttl: 3 * TICK,
        refresh_ttl: 60 * TICK,
        ..auth(sub.clone())
    };
    let mid = idp.idp.issue_session(auth_req())?;
    let mut bulk = Vec::new();
    for _ in 0..420 {
        bulk.push(idp.idp.issue_session(auth_req())?);
    }

    // Epoch 1: single-page baseline.
    let e1 = idp.idp.publish_watermark_pages()?;
    assert_eq!(e1.len(), 1);

    // Epoch 2: single-page revocation of `mid`.
    idp.idp.logout(mid.family_id)?;
    let e2 = idp.idp.publish_watermark_pages()?;
    assert_eq!(e2.len(), 1);

    // Epoch 3: multi-page revocation spanning >= 2 pages.
    for session in &bulk {
        idp.idp.logout(session.family_id)?;
    }
    let e3 = idp.idp.publish_watermark_pages()?;
    assert!(
        e3.len() >= 2,
        "expected multi-page epoch 3, got {}",
        e3.len()
    );
    let now = idp.home.clock()?;

    // Apply single-page epoch 1.
    let e1_p0 = e1.first().ok_or("epoch 1 page 0")?;
    assert_eq!(cache.apply_page(e1_p0, now)?.map(|h| h.epoch), Some(1));
    assert!(cache.missing_pages().is_empty());
    assert!(app_home.verify(&bearer(&mid.access)?, now).is_ok());

    // Partial delivery of epoch 3 (page 0 only) stages without installing epoch 3.
    let e3_p0 = e3.first().ok_or("epoch 3 page 0")?;
    assert_eq!(cache.apply_page(e3_p0, now)?, None);
    assert_eq!(cache.health(now).epoch, 1);
    assert_eq!(cache.missing_pages().len(), e3.len() - 1);
    let first_bulk = bulk.first().ok_or("first bulk")?;
    let last_bulk = bulk.last().ok_or("last bulk")?;
    assert!(
        app_home.verify(&bearer(&first_bulk.access)?, now).is_ok()
            && app_home.verify(&bearer(&last_bulk.access)?, now).is_ok(),
        "incomplete multi-page epoch must not install"
    );

    // Delayed single-page epoch 2 commits epoch 2 while preserving pending epoch 3!
    let e2_p0 = e2.first().ok_or("epoch 2 page 0")?;
    assert_eq!(cache.apply_page(e2_p0, now)?.map(|h| h.epoch), Some(2));
    assert_eq!(cache.health(now).epoch, 2);
    assert_eq!(cache.missing_pages().len(), e3.len() - 1);
    assert!(app_home.verify(&bearer(&mid.access)?, now).is_err());

    // Delivering the remaining pages of epoch 3 installs epoch 3 atomically.
    for (idx, page) in e3.iter().enumerate().skip(1) {
        let applied = cache.apply_page(page, now)?;
        if idx + 1 == e3.len() {
            assert_eq!(applied.map(|h| h.epoch), Some(3));
        } else {
            assert_eq!(applied, None);
        }
    }
    assert!(cache.missing_pages().is_empty());
    assert!(app_home.verify(&bearer(&first_bulk.access)?, now).is_err());
    assert!(app_home.verify(&bearer(&last_bulk.access)?, now).is_err());
    Ok(())
}
