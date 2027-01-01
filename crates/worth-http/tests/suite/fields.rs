use super::bank::{caller, Test};
use std::sync::Arc;
use worth_http::*;
use worth_query_decl::AuthChallengePolicy;
use worth_query_decl::{
    worth_program, Ability, BlobField, BoundedString, BranchAuthorization, EntityId, EntityRef,
    RebacPolicy, Rights, ScopeKey, SecretField, Timestamp, WorthAction, WorthEntity,
};
use worth_query_host::{
    BranchId, Draft, Error as HostError, Grant, GrantTarget, Home, HomeId, KmsScope, MAIN,
};
use worth_query_open::{
    AuthenticatedEvent, CursorKey, FreshAuthIssuer, FreshAuthRequest, FreshAuthenticator,
    HomeConfig, LocalKmsProvider, ManualClock, RamDisk, RamMedia,
};
use worth_query_ops::ReclaimLimits;

mod downloads;
mod outcomes;
mod secrets;
mod uploads;

type Pin = BoundedString<64>;

#[derive(WorthEntity)]
#[worth(name = "files.vault")]
struct Vault {
    number: i64,
    #[worth(sensitive)]
    file: Option<BlobField<i64>>,
    other: Option<BlobField<i64>>,
    pin: Option<SecretField<Pin>>,
}

#[derive(WorthAction)]
#[worth(name = "files.edit", writes(Vault))]
struct Edit {}

#[worth_query_host::action(name = "files.insert_vault", writes(Vault))]
fn insert_vault(
    d: &mut Draft<'_, Files, InsertVault>,
    number: i64,
) -> Result<EntityRef<Vault>, HostError> {
    d.insert(Vault {
        number,
        file: None,
        other: None,
        pin: None,
    })
}

#[worth_query_host::action(name = "files.delete_vault", writes(Vault))]
fn delete_vault(
    d: &mut Draft<'_, Files, DeleteVault>,
    vault: EntityRef<Vault>,
) -> Result<(), HostError> {
    d.delete(vault)
}

#[worth_query_decl::listing(name="files.list",from=Vault,public,order_by(number),select(number,pin),limit=10)]
struct List;

worth_program! {
    struct Files;
    name: "files",

    declare: [Vault, Edit, InsertVault, DeleteVault, List],
    authorization: BranchAuthorization::all_from(RebacPolicy::new())
}

/// When the owner's other credential expires.
const LAPSE: Timestamp = Timestamp::from_unix_micros(1_000_042);

struct Auth;
impl HttpAuthenticator for Auth {
    fn authenticate(&self, headers: &http::HeaderMap, _: Timestamp) -> Option<AuthenticatedCaller> {
        match headers.get("authorization")?.as_bytes() {
            b"owner" => Some(caller(b"owner")),
            b"lapsing" => Some(AuthenticatedCaller {
                expires_at: Some(LAPSE),
                ..caller(b"owner")
            }),
            b"standing" => Some(AuthenticatedCaller {
                session_id: Some([1; 16]),
                ..caller(b"owner")
            }),
            b"viewer" => Some(caller(b"viewer")),
            _ => None,
        }
    }

    /// The `standing` login never expires but stops standing at `LAPSE`.
    fn is_session_active(&self, caller: &AuthenticatedCaller, now: Timestamp) -> bool {
        let standing = caller.session_id.is_none() || now < LAPSE;
        standing && caller.expires_at.is_none_or(|at| now < at)
    }

    fn standing_deadline(&self, caller: &AuthenticatedCaller, _: Timestamp) -> Option<Timestamp> {
        caller.session_id.map(|_| LAPSE)
    }
}

impl FreshAuthenticator for Auth {
    type Credential = [u8];
    fn authenticate(
        &self,
        _: FreshAuthRequest<'_>,
        credential: &[u8],
    ) -> Option<AuthenticatedEvent> {
        let nonce = match credential {
            b"first" => 100,
            b"second" => 101,
            _ => return None,
        };
        Some(AuthenticatedEvent::new(
            nonce,
            Timestamp::from_unix_micros(42),
        ))
    }
}

struct World {
    server: WorthHttpServer<Files>,
    home: Home<Files>,
    owner: EntityId,
    viewer: EntityId,
    vault: EntityRef<Vault>,
    keys: Arc<LocalKmsProvider>,
}

fn database(
    media: impl worth_store::Media + 'static,
    home: u8,
    once: bool,
) -> Test<(Home<Files>, FreshAuthIssuer<Auth>)> {
    database_at(
        media,
        home,
        once,
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(42))),
    )
}

fn database_at(
    media: impl worth_store::Media + 'static,
    home: u8,
    once: bool,
    clock: Arc<ManualClock>,
) -> Test<(Home<Files>, FreshAuthIssuer<Auth>)> {
    let issuer = FreshAuthIssuer::new(Auth);
    let policy = AuthChallengePolicy::new(1000).trusting(&issuer);
    let config = HomeConfig::new(
        HomeId::from_bytes([home; 16]),
        clock,
        CursorKey::new([7; 32]),
    )
    .birth_key(crate::suite::paired_key()?)
    .delivery(worth_query_open::DeliveryPolicy {
        recent_steps: 1,
        ..Default::default()
    })
    .fresh_auth(if once { policy.single_use() } else { policy });
    let (home, _) = worth_query_open::HomeBuilder::<Files>::new(media, config).open()?;
    Ok((home, issuer))
}

fn open(disk: &RamDisk, home: u8, once: bool) -> Test<World> {
    open_on(RamMedia::new(disk), home, once)
}

fn open_on(media: impl worth_store::Media + 'static, home: u8, once: bool) -> Test<World> {
    let (home, issuer) = database(media, home, once)?;
    let owner = home.govern(|tx| tx.set_principal(b"owner", true))?.0;
    let viewer = home.govern(|tx| tx.set_principal(b"viewer", true))?.0;
    for (who, name) in [(owner, "owner"), (viewer, "viewer")] {
        let mut rights = vec![Ability::Enter, Ability::Read];
        if who == owner {
            rights.extend([
                Ability::ReadSensitive,
                Ability::Write,
                Ability::Commit,
                Ability::Reveal,
                Ability::Fork,
                Ability::Delete,
            ]);
        }
        for (label, target) in [
            ("branch", GrantTarget::Branch(MAIN)),
            ("scope", GrantTarget::Scope(ScopeKey::DEFAULT)),
        ] {
            home.govern(|tx| {
                tx.grant(&Grant::allow(
                    worth_query_host::grant_named(format!("{name}.{label}").as_bytes()),
                    who,
                    Rights::of(&rights),
                    target,
                ))
            })?;
        }
    }
    let session = home.session(owner)?;
    let vault = session.act(InsertVault { number: 1 })?;
    make(home, owner, viewer, vault, issuer, MAIN)
}

fn make(
    home: Home<Files>,
    owner: EntityId,
    viewer: EntityId,
    vault: EntityRef<Vault>,
    issuer: FreshAuthIssuer<Auth>,
    branch: BranchId,
) -> Test<World> {
    let mut routes = WorthHttpRouter::<Files>::new();
    routes.query::<List>("/list")?;
    routes.blob::<Edit, _, _, _>(
        "/file",
        BlobTarget::Fixed(branch, vault),
        Vault::FILE,
        [6; 32],
    )?;
    routes.blob::<Edit, _, _, _>(
        "/other",
        BlobTarget::Fixed(branch, vault),
        Vault::OTHER,
        [6; 32],
    )?;
    let keys = Arc::new(LocalKmsProvider::from_master_key([3; 32]));
    routes.secret::<Edit, _, _, _>(
        "/pin",
        move |_| Ok(vault),
        Vault::PIN,
        (keys.clone(), KmsScope::new("files")?),
        move |who, intent, target, input| issuer.issue(input, who, intent, [target]).ok(),
    )?;
    let limits = HttpLimits {
        max_body_bytes: 256,
        max_header_bytes: 512,
        max_upload_bytes: 64 * 1024 * 1024,
        ..HttpLimits::default()
    };
    let server = WorthHttpServer::new(home.clone(), routes, Auth, limits)?;
    Ok(World {
        server,
        home,
        owner,
        viewer,
        vault,
        keys,
    })
}

fn world() -> Test<World> {
    open(&RamDisk::new(), 1, true)
}

fn request(method: &str, path: &str, who: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let mut bytes = format!("{method} {path} HTTP/1.1\r\nHost: files\r\nAuthorization: {who}\r\n{headers}Content-Length: {}\r\n\r\n",body.len()).into_bytes();
    bytes.extend_from_slice(body);
    bytes
}

fn exchange(w: &World, input: &[u8], status: u16) -> Test<Vec<u8>> {
    let mut r = w.server.reactor()?;
    let id = r.connect(None)?;
    let mut out = Vec::new();
    let mut rest = input;
    let mut turns = 0;
    loop {
        turns += 1;
        assert!(turns < 2048, "transfer did not finish");
        let before = out.len();
        let p = r.step(id, rest, &mut out)?;
        assert!(p.needs_step || p.consumed > 0 || out.len() > before);
        rest = rest.split_at(p.consumed).1;
        if p.closed || (rest.is_empty() && !p.wants_write && !p.needs_step) {
            break;
        }
    }
    assert!(
        out.starts_with(format!("HTTP/1.1 {status} ").as_bytes()),
        "{}",
        String::from_utf8_lossy(out.split(|b| *b == b'\n').next().ok_or("response")?)
    );
    if status < 400 {
        assert!(rest.is_empty());
    }
    Ok(out)
}

fn split(reply: &[u8]) -> Test<(&str, &[u8])> {
    let at = reply
        .windows(4)
        .position(|s| s == b"\r\n\r\n")
        .ok_or("head")?;
    let (head, body) = reply.split_at(at + 4);
    Ok((std::str::from_utf8(head)?, body))
}

fn header<'a>(reply: &'a [u8], prefix: &str) -> Test<&'a str> {
    split(reply)?
        .0
        .lines()
        .find_map(|s| s.strip_prefix(prefix))
        .ok_or_else(|| "header".into())
}

const FORM: &str = "Content-Type: multipart/form-data; boundary=\"abc\"\r\n";
const PART: &[u8] = b"--abc\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a;b\"\r\nContent-Type: application/octet-stream\r\n\r\n";
const END: &[u8] = b"\r\n--abc--\r\n";

fn post(w: &World, data: &[u8]) -> Test {
    exchange(
        w,
        &request("POST", "/file", "owner", FORM, &[PART, data, END].concat()),
        204,
    )?;
    Ok(())
}

fn get(w: &World, headers: &str, status: u16) -> Test<Vec<u8>> {
    exchange(w, &request("GET", "/file", "owner", headers, b""), status)
}

#[test]
fn attachment_receipts_include_blob_and_secret_publications() -> Test {
    let w = world()?;
    let s = w.home.session(w.owner)?;
    let mut writer = s.upload_blob()?;
    writer.push(b"published")?;
    let staged = writer.commit()?;
    let (_, blob) =
        s.observe_publication(|s| s.attach_blob::<Edit, _, _, _>(w.vault, Vault::FILE, staged))?;
    assert!(blob.ok_or("missing blob receipt")?.changed());
    let plain = Pin::new("1234")?;
    let scope = KmsScope::new("files")?;
    let (_, secret) = s.observe_publication(|s| {
        s.write_secret::<Edit, _, _, _>(w.vault, Vault::PIN, Some(&plain), None, (&*w.keys, &scope))
    })?;
    assert!(secret.ok_or("missing secret receipt")?.changed());
    Ok(())
}
