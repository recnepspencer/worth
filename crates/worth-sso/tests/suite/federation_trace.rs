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
        self.states.push(vec![
            ("op", string(op)),
            ("family", int(family)),
            ("named", int(named)),
            ("outcome", string(done)),
            ("admitted", set(&admitted)),
            ("epoch", int(usize::try_from(health.epoch)?)),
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
