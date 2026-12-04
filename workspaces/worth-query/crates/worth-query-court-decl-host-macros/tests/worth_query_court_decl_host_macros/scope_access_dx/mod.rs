//! Stock scope access end to end: typed grants gate a remote governed read and
//! live watch woken by a declarative body's effect, revocation fails closed, the read-only level refuses watches,
//! and a restarted owner issues fresh grants without idempotency-key reuse.
mod change_stream;
mod managed_watch;
mod program;
mod schema;
mod settlement_court;
mod shared;

use std::time::Duration;
use worth_foundational::facade::HomeIdentity;
use worth_query_host::facade::WorthQueryHomeCloseOptions;
use worth_query_host::Home;

use worth_query_decl::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_host::facade::{
    admission::authenticated_principal::{
        WorthQueryAuthenticationAudience, WorthQueryAuthenticationMethod,
    },
    shared_access::{
        AuthorizationRefusalReason, RemoteAuthConfig, RemoteAuthKey, RemoteAuthToken,
        RemoteTokenIssueRequest, RemoteWatchPollOutcome, ScopeAccess, SharedAccessDenial,
        WorthQueryRemoteClient, WorthQueryRemoteServer,
    },
};

use program::{identity, open, owner, BoardAudience, BoardHome, BoardProgram, LocalProcess};
use program::{ALICE, PROJECT};
use schema::BoardSchema;
use shared::{RenameProject, SharedParams, SharedProject};

fn auth() -> RemoteAuthConfig {
    RemoteAuthConfig::new(
        WorthQueryAuthenticationAudience::of(BoardAudience),
        WorthQueryAuthenticationMethod::of(LocalProcess),
        RemoteAuthKey::new("k1", [0x5c; 32]).unwrap(),
    )
}

fn token(
    home_identity: HomeIdentity,
    auth: &RemoteAuthConfig,
    who: WorthQueryExternalPrincipalIdentity,
) -> RemoteAuthToken {
    auth.issue_token(RemoteTokenIssueRequest {
        key_id: "k1".to_owned(),
        home_identity,
        pinned_incarnation: None,
        principal: who,
        ttl: Duration::from_secs(600),
        nonce: [7; 16],
    })
    .unwrap()
}

type Server<'home> = WorthQueryRemoteServer<'home, BoardSchema, BoardProgram>;

fn read(
    server: &mut Server<'_>,
    client: &mut WorthQueryRemoteClient,
) -> Result<Vec<SharedProject>, SharedAccessDenial> {
    client.send_query::<BoardSchema, BoardProgram>(&PROJECT.to_owned(), &SharedParams)?;
    assert!(server.serve_once(Duration::from_secs(2)).unwrap());
    client.recv_query::<BoardSchema, BoardProgram>()
}

fn project(name: &str) -> Vec<SharedProject> {
    vec![SharedProject {
        id: PROJECT.to_owned(),
        name: name.to_owned(),
    }]
}

fn rename(home: &BoardHome, name: &str) {
    home.session(owner(home))
        .run(RenameProject {
            project: PROJECT.to_owned(),
            name: name.to_owned(),
            listing: "draft".into(),
        })
        .unwrap_or_else(|denial| panic!("rename: {denial:?}"));
}

#[test]
fn stock_scope_grants_gate_remote_read_watch_and_revoke_across_restart() {
    let mut path = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("scope-access-dx");
    path.set_extension(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&path);
    let auth = auth();

    let home = open(&path);
    let watch_grant = home
        .shared_access()
        .grant_scope_access(
            PROJECT.to_owned(),
            identity(ALICE),
            ScopeAccess::ReadAndWatch,
        )
        .expect("owner grants read and watch");
    let mut server = home
        .shared_access()
        .serve_remote("127.0.0.1:0".parse().unwrap(), auth.clone())
        .unwrap();
    let mut client = WorthQueryRemoteClient::connect(
        server.local_addr(),
        token(home.home_identity().unwrap(), &auth, identity(ALICE)),
    )
    .unwrap();
    assert_eq!(read(&mut server, &mut client).unwrap(), project("Launch"));

    client
        .send_watch_open::<BoardSchema, BoardProgram>(&PROJECT.to_owned(), &SharedParams)
        .unwrap();
    assert!(server.serve_once(Duration::from_secs(2)).unwrap());
    let mut watch = client
        .recv_watch_open::<BoardSchema, BoardProgram>()
        .unwrap();
    assert_eq!(watch.initial_rows(), project("Launch").as_slice());
    // The declarative rename body emits the typed effect the live read keys on.
    rename(&home, "Liftoff");
    watch.send_poll().unwrap();
    assert!(server.serve_once(Duration::from_secs(2)).unwrap());
    assert_eq!(
        watch.recv_poll().unwrap(),
        RemoteWatchPollOutcome::Delivered(project("Liftoff"))
    );
    drop(watch);

    home.shared_access()
        .revoke_scope_access(watch_grant.id())
        .expect("owner revokes");
    assert!(matches!(
        read(&mut server, &mut client),
        Err(SharedAccessDenial::AuthorizationRefused(_))
    ));
    server.close();
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();

    // A restarted owner reissues grants: keys derive from grant identity, not
    // the reset process-local sequence, so no durable key is reused.
    let home = open(&path);
    home.shared_access()
        .grant_scope_access(PROJECT.to_owned(), identity(ALICE), ScopeAccess::ReadOnly)
        .expect("restarted owner grants read only");
    let mut server = home
        .shared_access()
        .serve_remote("127.0.0.1:0".parse().unwrap(), auth.clone())
        .unwrap();
    let mut client = WorthQueryRemoteClient::connect(
        server.local_addr(),
        token(home.home_identity().unwrap(), &auth, identity(ALICE)),
    )
    .unwrap();
    assert_eq!(read(&mut server, &mut client).unwrap(), project("Liftoff"));
    client
        .send_watch_open::<BoardSchema, BoardProgram>(&PROJECT.to_owned(), &SharedParams)
        .unwrap();
    assert!(server.serve_once(Duration::from_secs(2)).unwrap());
    assert!(matches!(
        client
            .recv_watch_open::<BoardSchema, BoardProgram>()
            .map(|_| ()),
        Err(SharedAccessDenial::AuthorizationRefused(_))
    ));
    server.close();
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn memory_home_grant_sequences_have_distinct_home_namespaces() {
    let one = program::open_memory();
    let two = program::open_memory();
    let grant = |home: &BoardHome| {
        home.shared_access()
            .grant_scope_access(PROJECT.to_owned(), identity(ALICE), ScopeAccess::ReadOnly)
            .expect("each Home owns the same logical grant input")
    };
    let first = grant(&one);
    let second = grant(&two);
    let namespace = |id: &str| {
        let parts: Vec<_> = id.split('-').collect();
        assert_eq!(&parts[2..4], &["0", "1"]);
        parts[1].to_owned()
    };
    assert_ne!(
        namespace(first.id().as_str()),
        namespace(second.id().as_str())
    );
}

#[test]
fn program_typed_home_grants_serves_and_revokes_across_reopen() {
    let path = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("scope-access-program-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    let auth = auth();

    let home = Home::<BoardProgram>::open_directory(&path, program::config()).unwrap();
    let grant = home
        .shared_access()
        .grant_scope_access(PROJECT.to_owned(), identity(ALICE), ScopeAccess::ReadOnly)
        .expect("typed Home grants Alice read access");
    let credential = token(grant.home_identity().unwrap(), &auth, identity(ALICE));
    let mut server = home
        .shared_access()
        .serve_remote("127.0.0.1:0".parse().unwrap(), auth.clone())
        .unwrap();
    let mut client =
        WorthQueryRemoteClient::connect(server.local_addr(), credential.clone()).unwrap();
    assert_eq!(read(&mut server, &mut client).unwrap(), project("Launch"));

    home.shared_access()
        .revoke_scope_access(grant.id())
        .expect("typed Home revokes the grant");
    assert!(matches!(
        read(&mut server, &mut client),
        Err(SharedAccessDenial::AuthorizationRefused(
            AuthorizationRefusalReason::CapabilityDenied
        ))
    ));
    server.close();
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();

    let reopened = Home::<BoardProgram>::open_directory(&path, program::config()).unwrap();
    let mut server = reopened
        .shared_access()
        .serve_remote("127.0.0.1:0".parse().unwrap(), auth)
        .unwrap();
    let mut client = WorthQueryRemoteClient::connect(server.local_addr(), credential).unwrap();
    assert!(matches!(
        read(&mut server, &mut client),
        Err(SharedAccessDenial::AuthorizationRefused(
            AuthorizationRefusalReason::CapabilityDenied
        ))
    ));
    server.close();
    reopened
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
    std::fs::remove_dir_all(path).unwrap();
}
