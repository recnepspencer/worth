mod cost;
mod cursor;
mod paired;
mod partition;
mod secret;

use std::{sync::Arc, time::Duration};

use bytes::Bytes;
use http::StatusCode;
use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
use tokio::{task::JoinHandle, time::Instant};
use worth_http::facade::{HttpServerError, WorthHttpRouter, WorthHttpServer};
use worth_net::facade::{
    BackpressurePolicy, FramedRpcResponse, MtlsClientConfig, ProjectionClientPolicy,
    ProjectionFrame, ProjectionFreshnessPolicy, ProjectionLeaseSigner, ProjectionRevocationReason,
    ProjectionRoute, ProjectionRoutePolicy, WorthNetClient, WorthNetClientError,
};
use worth_query_host::facade::{
    branches::BranchName, product::WorthQueryProductBranch, WorthQueryOwnedSession,
};

use super::{
    mtls::{principals, CertificateAuthority},
    wire::{Capture, Fragmented, PEER},
    world::{
        self, ChangeDocument, DocumentSchema, DocumentView, Documents, ReadDocument,
        ReadRestricted, SetGrant,
    },
};

const PATH: &str = "/projections/document";
const SECRET_PATH: &str = "/projections/secret";
const LEASE_TTL: Duration = Duration::from_secs(120);

#[tokio::test]
async fn removing_a_branch_grant_withdraws_a_record_that_still_exists() {
    let authority = CertificateAuthority::new();
    let signer = signer();
    let home = ProjectionHome::new(
        1,
        &authority,
        signer.clone(),
        BackpressurePolicy::CoalesceLatest,
    );
    let (client, server) = home.connect(&authority, "visitor", 17).await;
    let mut stream = client
        .open_projection::<DocumentView>(
            PATH.parse().unwrap(),
            ReadRestricted { document: 1 },
            ProjectionFreshnessPolicy::FreshSnapshot,
            ProjectionClientPolicy {
                signer: signer.public_key(),
                maximum_ttl: LEASE_TTL,
            },
            deadline(),
        )
        .await
        .unwrap();
    assert!(matches!(
        stream.next_frame(deadline()).await.unwrap(),
        Some(ProjectionFrame::Snapshot { .. })
    ));
    assert!(stream.read("document").unwrap().is_some());

    home.operator
        .try_with_session(|session| {
            session.run(SetGrant {
                document: 1,
                writer: 2,
                enabled: false,
            })
        })
        .unwrap();
    let Some(ProjectionFrame::Delta {
        peer_seq,
        withdraws,
        upserts,
        ..
    }) = stream.next_frame(deadline()).await.unwrap()
    else {
        panic!("missing immediate withdrawal")
    };
    assert_eq!(peer_seq, 1);
    assert_eq!(withdraws, ["document"]);
    assert!(upserts.is_empty());
    assert!(stream.read("document").unwrap().is_none());
    assert!(stream.next_frame(deadline()).await.unwrap().is_none());
    let visible = home
        .operator
        .try_with_session(|session| session.query(ReadDocument { document: 1 }))
        .unwrap();
    assert_eq!(visible.len(), 1);
    stream.close().await;
    close(client, server).await;
    home.shutdown().await;
}

#[tokio::test]
async fn projection_snapshot_crosses_authenticated_fragmentations() {
    let authority = CertificateAuthority::new();
    let home = ProjectionHome::new(1, &authority, signer(), BackpressurePolicy::CoalesceLatest);
    let mut expected = None;
    for seed in 0..crate::wire::FRAGMENTATION_SEEDS {
        let (client, server) = home.connect(&authority, "writer", seed).await;
        let mut stream = raw_projection(&client).await;
        let frame = next(&mut stream).await;
        let ProjectionFrame::Snapshot { rows, cursor, .. } =
            serde_json::from_slice::<ProjectionFrame<DocumentView>>(&frame).unwrap()
        else {
            panic!("new subscription must open with a snapshot");
        };
        assert_eq!(rows["document"].revision, 0);
        assert_eq!(cursor.peer_seq(), 0);
        assert_eq!(&frame, expected.get_or_insert_with(|| frame.clone()));
        drop(stream);
        close(client, server).await;
    }
    home.shutdown().await;
}

#[tokio::test]
async fn registry_admission_precedes_framed_decode_and_revocation_ends_the_stream() {
    let authority = CertificateAuthority::new();
    let signer = signer();
    let home = ProjectionHome::new(
        1,
        &authority,
        signer.clone(),
        BackpressurePolicy::CoalesceLatest,
    );
    let (unregistered, unregistered_server) = home.connect(&authority, "unregistered", 29).await;
    assert!(matches!(
        unregistered
            .open_rpc(PATH.parse().unwrap(), b"invalid JSON", deadline())
            .await,
        Err(WorthNetClientError::Refused(StatusCode::UNAUTHORIZED))
    ));
    close(unregistered, unregistered_server).await;

    let (client, server) = home.connect(&authority, "visitor", 29).await;
    let mut stream = client
        .open_projection::<DocumentView>(
            PATH.parse().unwrap(),
            ReadRestricted { document: 1 },
            ProjectionFreshnessPolicy::FreshSnapshot,
            ProjectionClientPolicy {
                signer: signer.public_key(),
                maximum_ttl: LEASE_TTL,
            },
            deadline(),
        )
        .await
        .unwrap();
    assert!(matches!(
        stream.next_frame(deadline()).await.unwrap(),
        Some(ProjectionFrame::Snapshot { .. })
    ));
    assert_eq!(stream.read("document").unwrap().unwrap().revision, 0);
    home.revoke("visitor");
    assert!(matches!(
        stream.next_frame(deadline()).await.unwrap(),
        Some(ProjectionFrame::Revoked {
            reason: ProjectionRevocationReason::AuthorityChanged
        })
    ));
    assert!(stream.read("document").is_err());
    assert!(stream.next_frame(deadline()).await.unwrap().is_none());
    stream.close().await;
    close(client, server).await;
    home.shutdown().await;
}

async fn raw_projection(client: &WorthNetClient) -> FramedRpcResponse {
    let payload = serde_json::to_vec(&serde_json::json!({
        "query": {"document": 1},
        "freshness": "fresh_snapshot",
        "challenge": vec![42_u8; 32],
    }))
    .unwrap();
    client
        .open_rpc(PATH.parse().unwrap(), &payload, deadline())
        .await
        .unwrap()
}

async fn next(stream: &mut FramedRpcResponse) -> Bytes {
    stream
        .next_frame(deadline())
        .await
        .unwrap()
        .expect("projection frame")
}

async fn close(client: WorthNetClient, server: JoinHandle<Result<(), HttpServerError>>) {
    client.close(deadline()).await.unwrap();
    assert!(matches!(
        server.await.unwrap(),
        Ok(()) | Err(HttpServerError::Connection)
    ));
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

fn signer() -> Arc<ProjectionLeaseSigner> {
    let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    Arc::new(ProjectionLeaseSigner::from_pkcs8(key.as_ref()).unwrap())
}

struct ProjectionHome {
    server: world::Server,
    operator: WorthQueryOwnedSession<DocumentSchema, Documents>,
}

impl ProjectionHome {
    fn new(
        documents: u64,
        authority: &CertificateAuthority,
        signer: Arc<ProjectionLeaseSigner>,
        backpressure: BackpressurePolicy,
    ) -> Self {
        let policy = ProjectionRoutePolicy {
            lease_ttl: LEASE_TTL,
            backpressure,
            allow_authorized_secret_reveal: false,
        };
        Self::with_policy(documents, authority, signer, policy)
    }

    fn with_policy(
        documents: u64,
        authority: &CertificateAuthority,
        signer: Arc<ProjectionLeaseSigner>,
        policy: ProjectionRoutePolicy,
    ) -> Self {
        let home = world::projection_home(documents);
        let operator = home
            .local_session(world::local_principal(), home.clock())
            .unwrap()
            .into_owned();
        let routes = WorthHttpRouter::builder()
            .route_stream(
                PATH,
                ProjectionRoute::<Documents, ReadRestricted, _, _>::new(
                    ReadDocument { document: 1 },
                    policy,
                    signer.clone(),
                    |_: &DocumentView| "document".to_owned(),
                ),
            )
            .route_stream(SECRET_PATH, world::secret_route(policy, signer))
            .build()
            .unwrap();
        let server = WorthHttpServer::builder(home, routes)
            .with_tls(authority.server().into())
            .with_authentication(principals(&["writer", "visitor", "unregistered"]))
            .build()
            .unwrap();
        Self { server, operator }
    }

    async fn connect(
        &self,
        authority: &CertificateAuthority,
        subject: &str,
        seed: usize,
    ) -> (WorthNetClient, JoinHandle<Result<(), HttpServerError>>) {
        self.connect_tls(authority.client(subject), seed).await
    }

    async fn connect_tls(
        &self,
        tls: MtlsClientConfig,
        seed: usize,
    ) -> (WorthNetClient, JoinHandle<Result<(), HttpServerError>>) {
        let (client, wire) = tokio::io::duplex(2048 + seed % 17);
        let server = self.server.clone();
        let task = tokio::spawn(async move { server.serve_io(wire, PEER).await });
        let io = Fragmented::new(client, Capture::default(), seed);
        let client = WorthNetClient::connect_io(io, "localhost", tls, deadline())
            .await
            .unwrap();
        (client, task)
    }

    fn change(&self, document: u64, revision: u64) {
        self.operator
            .try_with_session(|session| session.run(ChangeDocument { document, revision }))
            .unwrap();
    }

    fn change_on(&self, branch: WorthQueryProductBranch, document: u64, revision: u64) {
        self.operator
            .try_with_session(|session| {
                session
                    .clone()
                    .on_branch(branch)
                    .run(ChangeDocument { document, revision })
            })
            .unwrap();
    }

    fn cut_branch(&self, index: usize) -> WorthQueryProductBranch {
        self.operator
            .try_with_session(|session| {
                let from = session.branch();
                let branches = session.branches();
                let name = BranchName::new(&format!("tenant-b-{index}")).unwrap();
                let head = branches.observe(from)?;
                branches
                    .create_branch(from, &name, head.revision())
                    .map(|entry| entry.branch())
            })
            .unwrap()
    }

    fn revoke(&self, subject: &str) {
        self.operator
            .try_with_session(|operator| {
                let global = operator.global();
                let action = world::accounts::SetPrincipalStatus {
                    directory: "writers".to_owned(),
                    identity: world::identity(subject),
                    enabled: false,
                }
                .action(&global)?;
                global.run(action)
            })
            .unwrap();
    }

    async fn shutdown(self) {
        let report = self
            .server
            .handle()
            .graceful_shutdown(Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(report.in_flight, 0);
    }
}
