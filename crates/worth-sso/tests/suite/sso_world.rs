//! An application home behind a [`WorthSso`] on the clock its identity
//! home shares: the `/auth` and OAuth routes over the byte pipe, a PIN
//! sealed in a locker that only a step-up reveals, and the back-channel
//! logouts the provider delivers.
pub use super::sso_messages::*;
use super::{fixture::*, passkey_device::*};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use worth_http::{HttpLimits, WorthHttpRouter, WorthHttpServer};
use worth_query_decl::AuthChallengePolicy;
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef, RebacPolicy,
    Rights, ScopeKey, SecretField, WorthBinaryValue, WorthEntity, WorthProgram,
};
use worth_query_host::{Draft, Grant, GrantTarget, Home, HomeId, KmsScope, MAIN};
use worth_query_open::{
    CursorKey, FreshAuthIssuer, HomeConfig, LocalKmsProvider, ManualClock, RamDisk, RamMedia,
};
use worth_sso::*;
use worth_value::{decode_admitted, encode_column, DecodeBudget, RawBytes};

pub type Pin = BoundedString<64>;
pub const CANARY: &str = "PIN-4417-never-in-a-page";
pub const CLIENT: &str = "notes";
pub const CALLBACK: &str = "https://notes.example.com/cb";
pub const GOODBYE: &str = "https://notes.example.com/bye";
pub const BACKCHANNEL: &str = "https://notes.example.com/backchannel";
/// Only a defect waits this long.
pub const PATIENCE: Duration = Duration::from_secs(5);
/// How old a step-up proof may be, in microseconds.
const MAX_AGE: u64 = 60_000_000;

#[derive(WorthEntity)]
#[worth(name = "vault.locker")]
pub struct Locker {
    pub number: i64,
    pub pin: Option<SecretField<Pin>>,
}

#[worth_query_host::action(name = "vault.edit", writes(Locker))]
pub fn edit(d: &mut Draft<'_, Vault, Edit>) -> Result<EntityRef<Locker>, worth_query_host::Error> {
    d.insert(Locker {
        number: 1,
        pin: None,
    })
}

worth_program! {
    pub struct Vault;
    name: "vault",



    declare: [Locker, Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new())
}

/// One response: its status, head and body, and every byte as sent.
pub struct Reply {
    pub status: u16,
    pub head: String,
    pub body: Vec<u8>,
    pub raw: Vec<u8>,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        let prefix = format!("{}: ", name.to_ascii_lowercase());
        self.head.lines().find_map(|line| {
            let lower = line.to_ascii_lowercase();
            lower
                .starts_with(&prefix)
                .then(|| line.get(prefix.len()..))
                .flatten()
        })
    }

    /// The `worth_sso` cookie the response sets.
    pub fn cookie(&self) -> Test<String> {
        let set = self.header("Set-Cookie").ok_or("no cookie set")?;
        let value = set.strip_prefix("worth_sso=").ok_or("another cookie")?;
        Ok(value.split(';').next().unwrap_or_default().to_owned())
    }

    pub fn decode<T: WorthBinaryValue>(&self) -> Test<T> {
        assert_eq!(self.status, 200, "{}", self.head);
        Ok(decode_admitted(&self.body, DecodeBudget::STORED)?)
    }

    pub fn text(&self) -> Test<&str> {
        Ok(std::str::from_utf8(&self.body)?)
    }
}

pub fn binary<T: WorthBinaryValue>(value: &T) -> Test<Vec<u8>> {
    Ok(encode_column(value)?.into_vec())
}

pub fn inline(bytes: &[u8]) -> Test<RawBytes> {
    Ok(RawBytes::try_new(bytes.to_vec())?)
}

/// The OAuth client every world registers.
pub fn notes() -> OidcClient {
    OidcClient::new(CLIENT, CALLBACK)
        .scope("notes", None)
        .post_logout_redirect_uri(GOODBYE)
        .backchannel_logout_uri(BACKCHANNEL)
}

pub struct World {
    pub server: WorthHttpServer<Vault>,
    pub sso: WorthSso,
    pub app: Home<Vault>,
    pub clock: Arc<ManualClock>,
    pub issuer: Arc<FreshAuthIssuer<SsoStepUpAuthenticator>>,
    pub step_up: SsoStepUpAuthenticator,
    pub locker: EntityRef<Locker>,
    pub keys: Arc<LocalKmsProvider>,
    pub kms: KmsScope,
    pub owner: EntityId,
    /// Each back-channel logout: client, URI and logout token.
    pub delivered: Arc<Mutex<Vec<[String; 3]>>>,
}

impl World {
    pub fn open() -> Test<Self> {
        Self::with(|config| config)
    }

    /// A world whose provider `configure` adjusts.
    pub fn with(configure: impl FnOnce(SsoConfig) -> SsoConfig) -> Test<Self> {
        Self::serving(notes(), configure)
    }

    /// A world whose one OAuth client is `client`, not [`notes`].
    pub fn serving(
        client: OidcClient,
        configure: impl FnOnce(SsoConfig) -> SsoConfig,
    ) -> Test<Self> {
        let clock = Arc::new(ManualClock::new(NOW));
        let custody = Arc::new(Custody::new()?);
        let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([3; 32]));
        let (identity, _) =
            worth_query_open::HomeBuilder::<Identity>::new(RamMedia::new(&RamDisk::new()), config)
                .provide(custody.key_custody())
                .open()?;
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&delivered);
        let config = SsoConfig::new(ORIGIN)?
            .login_ui("/login")
            .audience(AUDIENCE)
            .client(client)
            .on_backchannel_logout(move |sent| {
                if let Ok(mut log) = log.lock() {
                    log.push([sent.client_id, sent.uri, sent.logout_token].map(str::to_owned));
                }
            });
        let sso = WorthSso::open(&identity, &custody.key_custody(), configure(config))?;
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
        let (app, _) =
            worth_query_open::HomeBuilder::<Vault>::new(RamMedia::new(&RamDisk::new()), config)
                .open()?;
        step_up.bind(&app)?;
        let owner = join(&app, 1)?;
        let keys = Arc::new(LocalKmsProvider::from_master_key([3; 32]));
        let kms = KmsScope::new("vault")?;
        let pin = Pin::new(CANARY)?;
        let session = app.session(owner)?;
        let locker = session.act(Edit {})?;
        session.write_secret::<Edit, _, _, _>(
            locker,
            Locker::PIN,
            Some(&pin),
            None,
            (&*keys, &kms),
        )?;
        let mut routes = WorthHttpRouter::<Vault>::new();
        sso.mount(&mut routes)?;
        let reveal = Arc::clone(&issuer);
        routes.secret::<Edit, _, _, _>(
            "/pin",
            move |_| Ok(locker),
            Locker::PIN,
            (keys.clone(), kms.clone()),
            move |who, intent, target, body| {
                StepUpAssertion::decode(body)
                    .ok()?
                    .prove(&reveal, who, intent, [target])
            },
        )?;
        let server = WorthHttpServer::new(
            app.clone(),
            routes,
            sso.authenticator(),
            HttpLimits::default(),
        )?;
        Ok(Self {
            server,
            sso,
            app,
            clock,
            issuer,
            step_up,
            locker,
            keys,
            kms,
            owner,
            delivered,
        })
    }
}

/// The browser's requests to a world's front door.
pub trait Front {
    /// Every byte of the response to `request`, on its own connection.
    fn exchange(&self, request: &[u8]) -> Test<Reply>;
    fn sso(&self) -> &WorthSso;

    fn send(&self, method: &str, path: &str, headers: &str, body: &[u8]) -> Test<Reply> {
        let mut request = format!(
            "{method} {path} HTTP/1.1\r\nHost: app.example.com\r\n{headers}Content-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        request.extend_from_slice(body);
        self.exchange(&request)
    }

    /// A `/auth` POST of a binary body, with the browser's cookie if any.
    fn post(&self, path: &str, cookie: Option<&str>, body: &[u8]) -> Test<Reply> {
        let cookie = cookie
            .map(|c| format!("Cookie: worth_sso={c}\r\n"))
            .unwrap_or_default();
        let headers = format!("Content-Type: application/octet-stream\r\n{cookie}");
        self.send("POST", path, &headers, body)
    }

    fn get(&self, path: &str, cookie: Option<&str>) -> Test<Reply> {
        let cookie = cookie
            .map(|c| format!("Cookie: worth_sso={c}\r\n"))
            .unwrap_or_default();
        self.send("GET", path, &cookie, b"")
    }

    fn form(&self, path: &str, body: &str) -> Test<Reply> {
        let headers = "Content-Type: application/x-www-form-urlencoded\r\n";
        self.send("POST", path, headers, body.as_bytes())
    }

    /// Registers subject `n` and signs it in with a fresh recovery code,
    /// as a new user bootstraps; returns the browser's cookie.
    fn recover(&self, n: u8) -> Test<String> {
        let idp = self.sso().identity();
        idp.register_subject(subject(n))?;
        let codes = idp.issue_recovery_codes(subject(n), 1)?;
        let code = codes.first().ok_or("one code")?.to_wire();
        let body = binary(&RecoveryRedeem {
            code: BoundedString::new(code.as_str())?,
        })?;
        self.post("/auth/recovery/redeem", None, &body)?.cookie()
    }

    /// Registers `device` to the browser holding `cookie`.
    fn enroll(&self, cookie: &str, device: &Device) -> Test<Reply> {
        let begun = self.post("/auth/passkey/register/begin", Some(cookie), b"")?;
        let (object, client_data) = device.create(&begun.decode::<CeremonyChallenge>()?.challenge);
        self.register(cookie, &object, &client_data)
    }

    fn register(&self, cookie: &str, object: &[u8], client_data: &[u8]) -> Test<Reply> {
        let created = NewPasskey {
            attestation_object: inline(object)?,
            client_data_json: inline(client_data)?,
        };
        self.post(
            "/auth/passkey/register/finish",
            Some(cookie),
            &binary(&created)?,
        )
    }

    fn login_challenge(&self) -> Test<[u8; 32]> {
        Ok(self
            .post("/auth/passkey/login/begin", None, b"")?
            .decode::<CeremonyChallenge>()?
            .challenge)
    }

    fn finish_login(&self, assertion: &PasskeyAssertion) -> Test<Reply> {
        self.post("/auth/passkey/login/finish", None, &binary(assertion)?)
    }

    /// Signs in with `device`: a new cookie and the session it holds.
    fn sign_in(&self, device: &mut Device) -> Test<(String, BrowserSession)> {
        let challenge = self.login_challenge()?;
        let reply = self.finish_login(&device.get(&challenge)?)?;
        Ok((reply.cookie()?, reply.decode()?))
    }
}

impl Front for World {
    fn exchange(&self, request: &[u8]) -> Test<Reply> {
        exchange(&self.server, request)
    }

    fn sso(&self) -> &WorthSso {
        &self.sso
    }
}

/// Every byte of the response to `request` on a connection of its own,
/// waiting on the reactor while a handler answers on a worker thread.
pub fn exchange<P: WorthProgram>(server: &WorthHttpServer<P>, request: &[u8]) -> Test<Reply> {
    let mut r = server.reactor()?;
    let id = r.connect(None)?;
    let (mut out, mut rest, mut turns) = (Vec::new(), request, 0);
    loop {
        turns += 1;
        assert!(turns < 2048, "the exchange did not finish");
        let p = r.step(id, rest, &mut out)?;
        rest = rest.split_at(p.consumed).1;
        let idle = rest.is_empty() && !p.wants_write && !p.needs_step;
        if p.closed || (idle && answered(&out)) {
            break;
        }
        if idle && !r.wait(Some(PATIENCE))? {
            return Err("the answer never came".into());
        }
    }
    r.disconnect(id);
    let at = out
        .windows(4)
        .position(|s| s == b"\r\n\r\n")
        .ok_or("no head")?;
    let head = String::from_utf8(out.get(..at).ok_or("head")?.to_vec())?;
    let status = head.split(' ').nth(1).ok_or("no status")?.parse()?;
    let body = out.get(at + 4..).ok_or("body")?.to_vec();
    Ok(Reply {
        status,
        head,
        body,
        raw: out,
    })
}

/// Whether `out` holds a whole response: its head, and the body its
/// `Content-Length` promises.
fn answered(out: &[u8]) -> bool {
    let Some(at) = out.windows(4).position(|s| s == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(out.get(..at).unwrap_or_default()).to_ascii_lowercase();
    let length = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length: "));
    let length = length
        .and_then(|l| l.trim().parse::<usize>().ok())
        .unwrap_or(0);
    out.len() >= at + 4 + length
}

/// Registers subject `n` in `app`, able to read, write and reveal.
pub fn join(app: &Home<Vault>, n: u8) -> Test<EntityId> {
    let who = app
        .govern(|tx| tx.set_principal(&subject(n).principal_key(), true))?
        .0;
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
        ("scope", GrantTarget::Scope(ScopeKey::DEFAULT)),
    ] {
        let id = worth_query_host::grant_named(format!("{n}.{label}").as_bytes());
        app.govern(|tx| tx.grant(&Grant::allow(id, who, Rights::of(&rights), target)))?;
    }
    Ok(who)
}
