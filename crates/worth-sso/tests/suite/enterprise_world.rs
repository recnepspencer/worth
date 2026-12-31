//! A bank home behind a [`WorthSso`] that federates two external OpenID
//! providers and serves their SCIM clients: the board over requests and
//! `/ws` streams, a safe whose sealed combination only a passkey step-up
//! reveals, and the sign-ins a browser makes at each provider.
use super::{
    fixture::*,
    mock_idp::*,
    passkey_device::ORIGIN,
    sso_world::{exchange, BrowserSession, Front, Reply},
    workloads::workload_key,
};
use bank_program::{
    Account, Bank, BankOp, Board, BoundedString, EntityRef, RatesHook, Safe, Seal, Update,
};
use std::{sync::Arc, time::Duration};
use worth_http::{
    DescribableCodec, HttpLimits, JsonPage, QueryCodec, WorthHttpRouter, WorthHttpServer,
};
use worth_query_decl::BoundedVec;
use worth_query_decl::{Ability, AuthChallengePolicy, EntityId, PurposeId, Rights, ScopeKey};
use worth_query_host::{Grant, GrantTarget, Home, HomeId, KmsScope, Pace, Run, MAIN};
use worth_query_open::{
    CursorKey, FreshAuthIssuer, HomeConfig, LocalKmsProvider, ManualClock, RamDisk, RamMedia,
};
use worth_sso::*;

pub const OKTA: &str = "okta";
pub const ENTRA: &str = "entra";
/// The purpose the SCIM routes are mounted for.
pub const SCIM: PurposeId = PurposeId::new(9);
pub const COMBINATION: &str = "31-7-22-never-in-a-page";
const SCOPE: ScopeKey = ScopeKey::DEFAULT;
/// How old a step-up proof may be, in microseconds.
const MAX_AGE: u64 = 60_000_000;

pub struct Page;
impl DescribableCodec<Board> for Page {
    fn query() -> Board {
        Board
    }
}
impl QueryCodec<Board> for Page {
    const PAGE: Option<JsonPage<Board>> = Some(JsonPage::of::<Self>());
}

/// A sign-in begun at a provider: where the browser was sent, and the
/// state cookie it was given.
pub struct Begun {
    pub location: String,
    pub state: String,
    pub nonce: String,
}

impl Begun {
    /// The value of the query parameter `name` the browser was sent with.
    pub fn param(&self, name: &str) -> Option<&str> {
        let query = self.location.split_once('?')?.1;
        let prefix = format!("{name}=");
        query.split('&').find_map(|pair| pair.strip_prefix(&prefix))
    }
}

pub struct Enterprise {
    pub server: WorthHttpServer<Bank>,
    pub sso: WorthSso,
    /// The identity home the SSO keeps its principals and groups in.
    pub identity: Home<Identity>,
    pub bank: Home<Bank>,
    pub clock: Arc<ManualClock>,
    /// Signs ES256 tokens and claims groups.
    pub okta: Arc<Provider>,
    /// Signs EdDSA tokens and claims no groups.
    pub entra: Arc<Provider>,
    pub safe: EntityRef<Safe>,
    account: EntityRef<Account>,
    clerk: EntityId,
    /// Each SCIM client's key, by workload name.
    pub scim: Vec<(&'static str, HybridSigningKey)>,
}

/// Registers the principal `key` in the bank home, able to read and
/// write its rows and reveal its secrets; `n` names its grants.
pub fn member(home: &Home<Bank>, key: &[u8], n: u8) -> Test<EntityId> {
    let who = home.govern(|tx| tx.set_principal(key, true))?.0;
    let rights = [
        Ability::Enter,
        Ability::Read,
        Ability::ReadSensitive,
        Ability::Write,
        Ability::Commit,
        Ability::Reveal,
    ];
    for (label, target) in [
        ("branch", GrantTarget::Branch(MAIN)),
        ("scope", GrantTarget::Scope(SCOPE)),
    ] {
        let id = worth_query_host::grant_named(format!("{n}.{label}").as_bytes());
        home.govern(|tx| tx.grant(&Grant::allow(id, who, Rights::of(&rights), target)))?;
    }
    Ok(who)
}

/// Registers the SCIM client `name`, holding `purpose`, and its key.
pub fn client(
    idp: &IdentityHome,
    name: &'static str,
    purpose: PurposeId,
) -> Test<(&'static str, HybridSigningKey)> {
    let key = workload_key()?;
    let credential = key.verifying_key().clone();
    let (kind, ttl) = (WorkloadKind::Worker, Duration::from_secs(60));
    idp.register_workload(WorkloadSpec::new(
        name,
        kind,
        credential,
        purpose,
        SCIM_AUDIENCE,
        ttl,
    )?)?;
    Ok((name, key))
}

impl Enterprise {
    pub fn open() -> Test<Self> {
        let clock = Arc::new(ManualClock::new(NOW));
        let custody = Arc::new(Custody::new()?);
        let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([3; 32]));
        let (identity, _) =
            worth_query_open::HomeBuilder::<Identity>::new(RamMedia::new(&RamDisk::new()), config)
                .provide(custody.key_custody())
                .open()?;
        Self::with_identity(identity, clock, SsoConfig::new(ORIGIN)?)
    }

    pub fn with_identity(
        identity: Home<Identity>,
        clock: Arc<ManualClock>,
        config: SsoConfig,
    ) -> Test<Self> {
        let custody = Arc::new(Custody::new()?);
        let okta = Provider::new(
            "okta.example.com",
            "bank-okta",
            SigningKey::es256("okta-1")?,
        );
        let entra = Provider::new(
            "entra.example.com",
            "bank-entra",
            SigningKey::eddsa("entra-1")?,
        );
        let net = Arc::new(Net(vec![okta.clone(), entra.clone()]));
        let config = config
            .login_ui("/login")
            .audience(AUDIENCE)
            .federation_transport(net.transport());
        let sso = WorthSso::open(&identity, &custody.key_custody(), config)?;
        let idp = sso.identity();
        for (provider, id, algs, groups) in [
            (&okta, OKTA, &[InteropAlg::Es256][..], Some("groups")),
            (&entra, ENTRA, &[InteropAlg::EdDsa][..], None),
        ] {
            idp.register_federation(OidcProviderConfig {
                id,
                issuer: &provider.issuer,
                client_id: provider.client_id,
                allowed_algs: algs,
                group_claim: groups,
            })?;
        }
        let scim = vec![client(idp, OKTA, SCIM)?, client(idp, ENTRA, SCIM)?];
        let step_up = sso.step_up_authenticator();
        let issuer = Arc::new(FreshAuthIssuer::new(step_up.clone()));
        let policy = AuthChallengePolicy::new(MAX_AGE)
            .trusting(&issuer)
            .single_use();
        let config = HomeConfig::new(
            HomeId::from_bytes([8; 16]),
            clock.clone(),
            CursorKey::new([4; 32]),
        )
        .fresh_auth(policy);
        let (bank, _) =
            worth_query_open::HomeBuilder::<Bank>::new(RamMedia::new(&RamDisk::new()), config)
                .provide(RatesHook::default())
                .open()?;
        step_up.bind(&bank)?;
        let clerk = member(&bank, &subject(1).principal_key(), 1)?;
        let session = bank.session(clerk)?;
        let owner = EntityRef::new(
            session
                .act(Run::fresh(Update {
                    scope: None,
                    ops: BoundedVec::new(vec![BankOp::InsertCustomer { number: 1 }])?,
                }))?
                .executed()?
                .0
                .into_iter()
                .next()
                .ok_or("missing customer")?,
        )?;
        let account = EntityRef::new(
            session
                .act(Run::fresh(Update {
                    scope: None,
                    ops: BoundedVec::new(vec![BankOp::InsertAccount {
                        owner,
                        region: 4,
                        balance: 50,
                        note: 9,
                        tax: 42,
                    }])?,
                }))?
                .executed()?
                .0
                .into_iter()
                .next()
                .ok_or("missing account")?,
        )?;
        let keys = Arc::new(LocalKmsProvider::from_master_key([3; 32]));
        let kms = KmsScope::new("bank")?;
        let combination = BoundedString::<64>::new(COMBINATION)?;
        let safe = session.act(Run::fresh(Seal {}))?.executed()?.0;
        session
            .write_secret::<Seal, _, _, _>(
                safe,
                Safe::COMBINATION,
                Some(&combination),
                None,
                (&*keys, &kms),
            )?
            .executed()?;
        let mut routes = WorthHttpRouter::<Bank>::new();
        routes.paced_query::<Board, Page>("/board", Pace::immediate())?;
        sso.mount(&mut routes)?;
        mount_scim_routes(&mut routes, idp, SCIM)?;
        routes.secret::<Seal, _, _, _>(
            "/safe",
            move |_| Ok(safe),
            Safe::COMBINATION,
            (keys, kms),
            move |who, intent, target, body| {
                StepUpAssertion::decode(body)
                    .ok()?
                    .prove(&issuer, who, intent, [target])
            },
        )?;
        let authenticator = sso.authenticator();
        let server =
            WorthHttpServer::new(bank.clone(), routes, authenticator, HttpLimits::default())?;
        Ok(Self {
            server,
            sso,
            identity,
            bank,
            clock,
            okta,
            entra,
            safe,
            account,
            clerk,
            scim,
        })
    }

    /// A change every open stream of the board is sent.
    pub fn set_balance(&self, balance: i64) -> Test {
        (self.bank.session(self.clerk)?)
            .act(Run::fresh(Update {
                scope: None,
                ops: BoundedVec::new(vec![BankOp::SetBalance {
                    account: self.account,
                    balance,
                }])?,
            }))?
            .executed()?;
        Ok(())
    }

    pub fn provider(&self, id: &str) -> &Provider {
        if id == OKTA {
            &self.okta
        } else {
            &self.entra
        }
    }

    pub fn now(&self) -> Test<worth_query_decl::Timestamp> {
        Ok(self.bank.clock()?)
    }

    /// Sends the browser to provider `id`.
    pub fn begin(&self, id: &str) -> Test<Begun> {
        let reply = self.get(&format!("/auth/federation/start/{id}"), None)?;
        assert_eq!(reply.status, 302, "{}", reply.head);
        let location = reply.header("Location").ok_or("no location")?.to_owned();
        let set = reply.header("Set-Cookie").ok_or("no state cookie")?;
        let state = set.strip_prefix("worth_sso_rp=").ok_or("another cookie")?;
        let state = state.split(';').next().unwrap_or_default().to_owned();
        let mut begun = Begun {
            location,
            state,
            nonce: String::new(),
        };
        begun.nonce = begun.param("nonce").ok_or("no nonce")?.to_owned();
        assert_eq!(begun.param("state"), Some(&*begun.state));
        Ok(begun)
    }

    /// The provider's redirect back with `code` and `state`, from the
    /// browser holding the state cookie `cookie`.
    pub fn callback(&self, id: &str, code: &str, state: &str, cookie: &str) -> Test<Reply> {
        let path = format!("/auth/federation/callback/{id}?code={code}&state={state}");
        self.send(
            "GET",
            &path,
            &format!("Cookie: worth_sso_rp={cookie}\r\n"),
            b"",
        )
    }

    /// Signs `sub` in at provider `id` with an ID token whose correct
    /// claims `change` adjusts; the callback's response.
    pub fn federate(&self, id: &str, sub: &str, change: impl FnOnce(&mut Claims)) -> Test<Reply> {
        let begun = self.begin(id)?;
        let provider = self.provider(id);
        let mut claims = provider.claims(sub, &begun.nonce, self.now()?);
        change(&mut claims);
        provider.answer("code-1", &provider.sign(&claims)?, "access-1");
        self.callback(id, "code-1", &begun.state, &begun.state)
    }

    /// The browser's cookie and session after a sign-in that succeeded.
    pub fn signed_in(&self, reply: &Reply) -> Test<(String, BrowserSession)> {
        assert_eq!(
            (reply.status, reply.header("Location")),
            (302, Some("/login")),
            "{}",
            reply.head
        );
        let cookie = reply.cookie()?;
        let session = self.get("/auth/session", Some(&cookie))?.decode()?;
        Ok((cookie, session))
    }

    /// A token for the SCIM client of workload `name`.
    pub fn scim_token(&self, name: &str, jti: u8) -> Test<String> {
        self.scim_token_acting(name, jti, None)
    }

    /// A token of SCIM client `name`, acting for the user `delegation`
    /// names when one is given.
    pub fn scim_token_acting(
        &self,
        name: &str,
        jti: u8,
        delegation: Option<[u8; 16]>,
    ) -> Test<String> {
        let key = self
            .scim
            .iter()
            .find(|(n, _)| *n == name)
            .ok_or("no such client")?;
        let exp =
            worth_query_decl::Timestamp::from_unix_micros(self.now()?.unix_micros() + 60_000_000);
        let endpoint = format!("{ORIGIN}/oauth/token");
        let assertion = key.1.client_assertion(name, &endpoint, [jti; 16], exp)?;
        Ok(self
            .sso
            .identity()
            .workload_token(&assertion, &endpoint, delegation)?
            .access)
    }

    /// A SCIM request with `token`, its body sent as `application/scim+json`.
    pub fn scim(&self, method: &str, path: &str, token: &str, body: &str) -> Test<Reply> {
        let headers =
            format!("Authorization: Bearer {token}\r\nContent-Type: application/scim+json\r\n");
        self.send(method, path, &headers, body.as_bytes())
    }
}

impl Front for Enterprise {
    fn exchange(&self, request: &[u8]) -> Test<Reply> {
        exchange(&self.server, request)
    }

    fn sso(&self) -> &WorthSso {
        &self.sso
    }
}
