pub(super) mod inbound_notice;
pub(super) mod media;
mod observed_document;
mod private_document;
mod program;
mod schema;
mod streaming;

use std::{
    path::Path,
    time::{Duration, SystemTime},
};

use http::Method;
use worth_http::facade::{
    Bearer, HttpAuthOutcome, HttpAuthParts, HttpAuthRefusal, HttpAuthentication, HttpAuthenticator,
    HttpExtract, HttpLimits, HttpRpcProgram, JsonBodyExtractor, PathExtractor, QueryExtractor,
    WorthHttpRouter, WorthHttpRouterBuilder, WorthHttpServerBuilder,
};
use worth_query_host::{
    facade::admission::authenticated_principal::{
        WorthQueryAuthenticationAudience, WorthQueryAuthenticationMethod,
        WorthQueryLocalProcessPrincipal,
    },
    Home,
};

pub(super) use observed_document::DocumentObserved;
pub(super) use private_document::{secret_route, ReadPrivateDocument, SetDocumentSecret};
pub(super) use program::Documents;
pub(super) use program::{
    identity, open_with_documents, open_with_notice_transport, Audience, MethodIdentity,
};
pub(super) use schema::{
    accounts, ChangeDocument, DocumentSchema, DocumentView, ReadDocument, ReadRestricted,
};
pub(super) use streaming::{DocumentStatus, SetGrant, SetPrivateRevision};

pub(super) type Server = worth_http::facade::WorthHttpServer<DocumentSchema, Documents>;

pub(super) fn home(directory: Option<&Path>, hidden_document: bool) -> Home<Documents> {
    program::open(directory, hidden_document)
}

pub(super) fn projection_home(last_document: u64) -> Home<Documents> {
    program::open_with_documents(None, last_document, 2)
}

pub(super) fn observed_home(
    clock: worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock,
) -> Home<Documents> {
    program::open_on_clock(None, 1, 2, clock)
}

pub(super) fn config(
    home: Home<Documents>,
    limits: HttpLimits,
    extractor: impl HttpExtract<ChangeDocument>,
) -> WorthHttpServerBuilder<DocumentSchema, Documents> {
    let router = WorthHttpRouter::builder()
        .route_action::<ChangeDocument, _>(Method::POST, "/documents", extractor)
        .route_query::<ReadDocument, _>(Method::GET, "/documents/{document}", PathExtractor)
        .route_query::<ReadRestricted, _>(Method::GET, "/restricted/{document}", PathExtractor)
        .mount_program_rpc("/rpc")
        .mount_health_probes("/healthz", "/readyz")
        .build()
        .unwrap_or_else(|error| panic!("court route configuration: {error:?}"));
    Server::builder(home, router)
        .with_limits(limits)
        .with_authentication(HttpAuthentication::new(
            TokenVerifier,
            WorthQueryAuthenticationAudience::of(Audience),
            WorthQueryAuthenticationMethod::of(MethodIdentity),
        ))
}

pub(super) fn memory() -> Server {
    config(home(None, false), HttpLimits::default(), JsonBodyExtractor)
        .build()
        .unwrap()
}

pub(super) fn streaming(
    policy: worth_http::facade::streaming::LiveStreamPolicy,
) -> (
    Server,
    worth_query_host::facade::WorthQueryOwnedSession<DocumentSchema, Documents>,
) {
    use worth_http::facade::streaming::{
        BackpressurePolicy, LiveStreamPolicy, WebSocketSubprotocol,
    };

    let home = program::open_documents(None, true, true);
    let writer = home
        .local_session(local_principal(), home.clock())
        .unwrap()
        .into_owned();
    let disconnect = LiveStreamPolicy {
        backpressure: BackpressurePolicy::DisconnectOnLag {
            max_buffered_frames: 2,
        },
        ..policy
    };
    let router = WorthHttpRouter::builder()
        .route_live_sse::<ReadRestricted, _>("/live/{document}", PathExtractor, policy)
        .route_live_sse::<ReadRestricted, _>("/lag/{document}", PathExtractor, disconnect)
        .websocket_query::<ReadRestricted>("documents")
        .websocket_observed::<DocumentStatus>("status")
        .route_websocket("/v1/ws", WebSocketSubprotocol::WorthReactiveV1, policy)
        .route_websocket("/v1/lag", WebSocketSubprotocol::WorthReactiveV1, disconnect)
        .build()
        .unwrap();
    let server = Server::builder(home, router)
        .with_limits(HttpLimits {
            request_timeout: Duration::from_secs(900),
            ..HttpLimits::default()
        })
        .with_authentication(HttpAuthentication::new(
            TokenVerifier,
            WorthQueryAuthenticationAudience::of(Audience),
            WorthQueryAuthenticationMethod::of(MethodIdentity),
        ))
        .build()
        .unwrap();
    (server, writer)
}

pub(super) fn local_principal() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        identity("writer"),
        Audience,
        MethodIdentity,
        Duration::from_secs(600),
    )
    .unwrap()
}

pub(super) fn disable_writer(
    writer: &worth_query_host::facade::WorthQueryOwnedSession<DocumentSchema, Documents>,
) {
    writer
        .with_session(|session| {
            let global = session.global();
            let action = schema::accounts::SetPrincipalStatus {
                directory: "writers".into(),
                identity: identity("writer"),
                enabled: false,
            }
            .action(&global)
            .unwrap();
            global.run(action).unwrap();
        })
        .unwrap();
}

impl HttpRpcProgram for Documents {
    fn mount_rpc(
        routes: WorthHttpRouterBuilder<DocumentSchema, Self>,
        prefix: &str,
    ) -> WorthHttpRouterBuilder<DocumentSchema, Self> {
        routes.route_query::<ReadDocument, _>(
            Method::GET,
            &format!("{prefix}/read-document"),
            QueryExtractor,
        )
    }
}

pub(super) struct TokenVerifier;

impl HttpAuthenticator<DocumentSchema> for TokenVerifier {
    fn configuration_identity(&self) -> &str {
        "worth.court.http.token.v1"
    }

    fn authenticate(&self, parts: HttpAuthParts<'_>) -> Result<HttpAuthOutcome, HttpAuthRefusal> {
        let subject = match Bearer::extract(&parts)? {
            None => return Ok(HttpAuthOutcome::Anonymous),
            Some("writer") => "writer",
            Some("visitor") => "visitor",
            _ => return Err(HttpAuthRefusal::InvalidCredential),
        };
        Ok(HttpAuthOutcome::Principal {
            identity: identity(subject),
            credential_expires_at: SystemTime::now() + Duration::from_secs(600),
        })
    }
}
