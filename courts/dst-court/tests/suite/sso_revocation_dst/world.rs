//! A real identity home and an App Home following it through a network
//! the simulator owns, with the oracle's own record of every sign-in,
//! sign-out and delta beside them.

use std::sync::Arc;
use std::time::Duration;

use http::{header::AUTHORIZATION, HeaderMap, HeaderValue};
use worth_http::AuthenticatedCaller;
use worth_query_decl::Timestamp;
use worth_query_host::{Home, HomeId, KmsScope};
use worth_query_open::{CursorKey, HomeConfig, LocalKmsProvider, ManualClock, RamDisk, RamMedia};
use worth_sso::{
    FederatedRevocationCache, Identity, IdentityHome, IssuedSession, KeyCustody, RevocationPolicy,
    SignedRevocationDelta, SsoAuthenticator, SubjectAuth, SubjectId, TokenPolicy,
};
use worth_value::MasterKey;

use super::super::coverage::Coverage;

pub const AUDIENCE: &str = "app-home";
pub const SUBJECTS: u8 = 3;
pub const MOST_FAMILIES: usize = 12;
/// How stale the App Home lets its revocations grow; above the identity
/// home's ten second publish interval.
pub const MAX_STALENESS: i64 = 20_000_000;
pub const ACCESS_TTL: Duration = Duration::from_secs(30);
pub const REFRESH_TTL: Duration = Duration::from_secs(4 * 3600);

/// One signed-in family, as the oracle saw it begin and end.
pub struct Family {
    pub subject: u8,
    pub session: IssuedSession,
    /// The event that ended it, by the oracle's count.
    pub ended: Option<u64>,
    pub ended_at: Option<i64>,
    /// What ended it, as the coverage names it.
    pub ended_by: &'static str,
    /// The caller a request with its newest token was admitted as.
    pub stream: Option<AuthenticatedCaller>,
}

/// A delta the identity home signed: when, and after which event.
pub struct Sent {
    pub delta: SignedRevocationDelta,
    pub epoch: u64,
    pub issued_at: i64,
    pub event: u64,
}

/// The newest delta the oracle expects the cache to hold.
#[derive(Clone, Copy)]
pub struct Applied {
    pub epoch: u64,
    pub issued_at: i64,
    pub event: u64,
}

pub struct World {
    pub home: Home<Identity>,
    pub idp: IdentityHome,
    pub clock: Arc<ManualClock>,
    pub cache: FederatedRevocationCache,
    pub app_home: SsoAuthenticator,
    pub active: [bool; SUBJECTS as usize],
    pub families: Vec<Family>,
    pub sent: Vec<Sent>,
    /// Deltas the identity home has signed, dropped ones included.
    pub published: u64,
    pub partitioned: bool,
    pub applied: Option<Applied>,
    /// Events so far: every call that could change what a delta says.
    pub events: u64,
    pub coverage: Coverage,
}

pub fn subject(n: u8) -> SubjectId {
    SubjectId::new([1; 16], [n + 1; 16])
}

pub fn bearer(token: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let value = HeaderValue::from_str(&format!("Bearer {token}")).expect("a token is a header");
    headers.insert(AUTHORIZATION, value);
    headers
}

impl World {
    pub fn create() -> Self {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        let id = HomeId::from_bytes([9; 16]);
        let config = HomeConfig::new(id, clock.clone(), CursorKey::new([3; 32]))
            .birth_key(crate::suite::birth_key());
        let custody = KeyCustody {
            provider: Arc::new(LocalKmsProvider::from_master_key(MasterKey::hybrid(
                [7; 32],
            ))),
            scope: KmsScope::new("worth.sso.signing").expect("a scope"),
            home: id,
        };
        let (home, _) =
            worth_query_open::HomeBuilder::<Identity>::new(RamMedia::new(&RamDisk::new()), config)
                .provide(custody.clone())
                .open()
                .expect("the identity home opens");
        let idp = IdentityHome::open(home.clone(), custody).expect("the identity home serves");
        for n in 0..SUBJECTS {
            idp.register_subject(subject(n))
                .expect("a subject registers");
        }
        let max_staleness = Duration::from_micros(MAX_STALENESS as u64);
        let policy = RevocationPolicy { max_staleness };
        let pinned = idp.ring().verifying_keys().expect("the ring reads");
        let cache = FederatedRevocationCache::new(pinned, policy)
            .expect("a cache pins the identity home's keys");
        let app_home = SsoAuthenticator::federated_to_identity_home(
            cache.clone(),
            TokenPolicy::HybridPqOnly,
            AUDIENCE,
        );
        Self {
            home,
            idp,
            clock,
            cache,
            app_home,
            active: [true; SUBJECTS as usize],
            families: Vec::new(),
            sent: Vec::new(),
            published: 0,
            partitioned: false,
            applied: None,
            events: 0,
            coverage: Coverage::default(),
        }
    }

    pub fn now(&self) -> i64 {
        self.home.clock().expect("the clock reads").unix_micros()
    }

    pub fn advance_to(&self, at: i64) {
        let by = u64::try_from(at - self.now()).expect("time moves forward");
        self.clock
            .advance(Duration::from_micros(by))
            .expect("the clock advances");
    }

    pub fn auth(n: u8) -> SubjectAuth<'static> {
        SubjectAuth {
            subject: subject(n),
            purpose: None,
            audience: AUDIENCE,
            ttl: ACCESS_TTL,
            refresh_ttl: REFRESH_TTL,
        }
    }

    /// Ends every standing family `ends` selects, as of the next event.
    pub fn end(&mut self, by: &'static str, ends: impl Fn(&Family) -> bool) {
        self.events += 1;
        let (event, now) = (self.events, self.now());
        for family in self
            .families
            .iter_mut()
            .filter(|f| f.ended.is_none() && ends(f))
        {
            family.ended = Some(event);
            family.ended_at = Some(now);
            family.ended_by = by;
        }
    }

    /// When the oracle's newest applied delta stops vouching for the cache.
    pub fn fresh_until(&self) -> Option<i64> {
        self.applied.map(|a| a.issued_at + MAX_STALENESS)
    }

    pub fn fresh(&self) -> bool {
        self.fresh_until().is_some_and(|until| self.now() < until)
    }

    /// Whether the App Home must admit family `f`'s token expiring at
    /// `expires_at`: fresh, unexpired, and not ended before the delta it
    /// holds was signed.
    pub fn admits(&self, f: &Family, expires_at: i64) -> bool {
        let known = |applied: Applied| f.ended.is_some_and(|ended| ended <= applied.event);
        self.fresh() && self.now() < expires_at && !self.applied.is_some_and(known)
    }
}
