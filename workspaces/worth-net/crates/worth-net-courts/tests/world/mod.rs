mod program;
mod schema;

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

pub(super) use program::Documents;
use program::{identity, Audience, MethodIdentity};
use schema::ReadRestricted;
pub(super) use schema::{ChangeDocument, DocumentSchema, ReadDocument};

pub(super) type Server = worth_http::facade::WorthHttpServer<DocumentSchema, Documents>;

pub(super) fn home(directory: Option<&Path>, hidden_document: bool) -> Home<Documents> {
    program::open(directory, hidden_document)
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

pub(super) fn local_principal() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        identity("writer"),
        Audience,
        MethodIdentity,
        Duration::from_secs(600),
    )
    .unwrap()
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

struct TokenVerifier;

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
