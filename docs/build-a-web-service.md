# Build a web service

Use `worth-http` to serve an installed Query application. The application
declares its schema, program, and authorization as in [Build an Application](build-an-application.md).
The HTTP router maps requests to those installed contracts. Add `worth-net`
when a peer needs a mutually authenticated, leased projection.

## Authenticate and serve a REST route

Implement `HttpAuthenticator` at the HTTP boundary. For an OIDC bearer token,
provide a verifier that checks the signature, issuer, audience, and expiration
against your issuer configuration. Use `HttpAuthenticator` with bounded,
locally available key material, or `AsyncHttpAuthenticator` and
`HttpAuthentication::new_async` when verification needs network I/O. The
request scope carries the verification deadline and cancellation. Both see
headers and the TLS peer before HTTP reads the request body. The installed
Home resolves the verified external identity and authorizes each operation.

```rust
use http::Method;
use serde::Serialize;
use worth_http::facade::{
    Bearer, HttpAuthOutcome, HttpAuthParts, HttpAuthRefusal, HttpAuthentication,
    HttpAuthenticator, HttpQueryRoute, PathExtractor, WorthHttpRouter, WorthHttpServer,
};
use worth_query_host::{Home, InstallableProgram, facade::{
    WorthQuerySessionQuery,
    admission::authenticated_principal::{
        WorthQueryAuthenticationAudience, WorthQueryAuthenticationMethod,
    },
}};
use std::{net::SocketAddr, time::Duration};

struct BearerVerifier<F>(F);

impl<S, F> HttpAuthenticator<S> for BearerVerifier<F>
where
    F: Fn(&str) -> Result<HttpAuthOutcome, HttpAuthRefusal> + Send + Sync + 'static,
{
    fn configuration_identity(&self) -> &str {
        "asset-service-oidc"
    }

    fn authenticate(&self, parts: HttpAuthParts<'_>) -> Result<HttpAuthOutcome, HttpAuthRefusal> {
        let bearer = Bearer::extract(&parts)?.ok_or(HttpAuthRefusal::InvalidCredential)?;
        (self.0)(bearer)
    }
}

async fn serve<P, Q>(
    home: Home<P>,
    address: SocketAddr,
    verifier: impl HttpAuthenticator<P::Schema>,
    audience: WorthQueryAuthenticationAudience,
    method: WorthQueryAuthenticationMethod,
    stop: impl Future<Output = ()>,
) where
    P: InstallableProgram + HttpQueryRoute<Q>,
    Q: WorthQuerySessionQuery<P::Schema> + serde::de::DeserializeOwned + 'static,
    Q::Row: Serialize,
{
    let router = WorthHttpRouter::<P::Schema, P>::builder()
        .mount_health_probes("/healthz", "/readyz")
        .route_query::<Q, _>(Method::GET, "/assets/{asset}", PathExtractor)
        .build()
        .expect("valid REST routes");
    let server = WorthHttpServer::builder(home, router)
        .with_authentication(HttpAuthentication::new(verifier, audience, method))
        .build()
        .expect("valid HTTP configuration");

    let listener = server.listen(address).await.expect("bind loopback listener");
    stop.await;
    server.handle().graceful_shutdown(Duration::from_secs(10)).await
        .expect("HTTP requests settled and the Home closed");
    listener.wait().await.expect("listener stopped");
}
```

For the example, the serialized query intent has an `asset` field. Implement
`HttpExtract` if your path and input types need a custom conversion. For a write,
implement `HttpActionRoute` and register it with `route_action`. Send the action's
caller key as `Idempotency-Key` and reuse the same key with the same intent on retry.
Configure TLS 1.3 for a public listener. If shutdown exhausts its grace period,
the handle can wait again after it signals cancellation.

When workers also need the Home, pass an `Arc<Home<P>>` to
`WorthHttpServer::builder_shared`. HTTP drains its requests and stream leases
and releases its share. The application closes the Home after its other
workers finish.

Use `route_inbound_with_responder` when a caller expects a protocol-specific
acknowledgement. The responder receives a Query-issued receipt or an
authenticated permanent denial. Either carries the verified envelope digest
and message identity. Verification failures use the server's disclosure
policy. The default `route_inbound` renders successful receipts as JSON.

```rust
use http::Method;
use worth_http::facade::{
    HttpInboundOutcome, HttpInboundRoute, HttpResponse, ProblemDetails, WorthHttpRouterBuilder,
};
use worth_query_host::{InstallableProgram, facade::primary_graph::WorthQueryInboundVerifierHandle};

fn mount_callback<P, Inbound>(
    router: WorthHttpRouterBuilder<P::Schema, P>,
    verifier: WorthQueryInboundVerifierHandle,
    acknowledge: impl Fn(HttpInboundOutcome<'_>) -> Result<HttpResponse, ProblemDetails>
        + Send + Sync + 'static,
) -> WorthHttpRouterBuilder<P::Schema, P>
where
    P: InstallableProgram + HttpInboundRoute<Inbound>,
    Inbound: 'static,
{
    router.with_inbound_verifier::<Inbound>(verifier)
        .route_inbound_with_responder::<Inbound>(Method::POST, "/callbacks/settlement", acknowledge)
        .allow_unauthenticated() // The envelope carries its own authentication.
}
```

## Upload files and serve byte ranges

Register a multipart action for a JSON command and its files. It accepts exactly
one `command` part. The transport streams file bytes from bounded body frames
directly into `session.blobs()` staging without collecting a complete file in
memory. The extractor receives staged coordinates after upload. Use those
coordinates in the action and attach them with `CandidateWriter::attach_staged_blob`
and `write_blob`. Query publishes the files and record in the same commit. A
denied action leaves its files unpublished and releases its finished stagings.

```rust
use http::Method;
use serde::Deserialize;
use worth_http::facade::{MultipartInput, MultipartPartLimits, ProblemDetails};
use worth_query_host::facade::blobs::StagedBlobId;

#[derive(Deserialize)]
struct UploadCommand { asset: u64 }

fn upload_intent<A>(input: MultipartInput<'_>, attach: impl FnOnce(u64, StagedBlobId) -> A)
    -> Result<A, ProblemDetails>
{
    let command: UploadCommand = serde_json::from_slice(input.command.body)
        .map_err(|_| ProblemDetails::bad_request())?;
    let [file] = input.files else { return Err(ProblemDetails::bad_request()) };
    if file.name != "contents" { return Err(ProblemDetails::bad_request()) }
    Ok(attach(command.asset, file.staging))
}

# use std::str::FromStr;
# use serde::Serialize;
# use worth_http::facade::{HttpActionRoute, IntoHttpProblem, WorthHttpRouter};
# use worth_query_decl::facade::application_operation::{
#     ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
#     BranchedMutationBinding, NoApplicationMutationSource,
# };
# use worth_query_host::{InstallableProgram, facade::WorthQueryAutoIdempotencyKey};
# type Binding<P, A> = <A as ApplicationMutationIntent<<P as InstallableProgram>::Schema>>::Binding;
# fn routes<P, A>(attach: fn(u64, StagedBlobId) -> A)
# where
#     P: InstallableProgram + HttpActionRoute<A>,
#     A: ApplicationMutationIntent<P::Schema> + Clone + Send + Sync + 'static,
#     Binding<P, A>: BranchedMutationBinding<P::Schema, SourceExpectation = NoApplicationMutationSource>,
#     <Binding<P, A> as ApplicationMutationBinding<P::Schema>>::Input: Clone + Send + Sync,
#     <Binding<P, A> as ApplicationMutationBinding<P::Schema>>::Result: Serialize,
#     <Binding<P, A> as ApplicationMutationBinding<P::Schema>>::Denial: IntoHttpProblem,
#     <Binding<P, A> as ApplicationMutationBinding<P::Schema>>::IdempotencyKey:
#         WorthQueryAutoIdempotencyKey + FromStr,
#     <Binding<P, A> as ApplicationMutationBinding<P::Schema>>::ScopeBinding:
#         ApplicationMutationScopeResolution<P::Schema,
#             <Binding<P, A> as ApplicationMutationBinding<P::Schema>>::PrincipalIdentity>,
# {
// `attach` constructs the program's installed action.
let router = WorthHttpRouter::<P::Schema, P>::builder()
    .route_multipart_action(
        Method::POST,
        "/assets",
        MultipartPartLimits { max_files: 1, ..MultipartPartLimits::default() },
        move |input| upload_intent(input, attach),
    )
    .build()
    .unwrap();
# }
```

For resumable uploads, mount `mount_resumable_uploads` on a Directory Home.
POST to the mount to obtain `Location` and `Upload-Token`. Send the token on
subsequent requests to that location. HEAD returns the committed `Upload-Offset`
after disconnect or reopen. PATCH sends bytes starting at that offset and returns
the new offset. POST to `{Location}/finish` returns `staged_blob_id` for the next
action. DELETE abandons the staging. Keep the token private and send requests
under the principal that created the upload.

Serve downloads by selecting the `BlobField` with a typed unique key. Send
`Range: bytes=0-4095` for a single interval. An authorized satisfiable request
returns `206 Partial Content` and `Content-Range`. An unsatisfiable range returns
`416`. Use a strong ETag with `If-Range` to keep resumed reads on the same representation.

```rust
use http::HeaderValue;
use worth_http::facade::{HttpExtract, ResumableUploadLimits, WorthHttpRouter};
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_host::{InstallableProgram, facade::blobs::BlobFieldColumnSelector};

fn files<P, Key, Field>(key: Key, contents: Field, asset: impl HttpExtract<Key::Value>)
where
    P: InstallableProgram,
    Key: RecordSelection,
    Field: BlobFieldColumnSelector<Entity = Key::Entity> + Send + Sync + 'static,
{
    let router = WorthHttpRouter::<P::Schema, P>::builder()
        .mount_resumable_uploads("/uploads", ResumableUploadLimits::default())
        .route_blob_download("/assets/{asset}/contents", key, contents, asset,
            HeaderValue::from_static("application/octet-stream"))
        .build()
        .unwrap();
}
```

## Subscribe over SSE or WebSocket

Expose an installed whole-result live query over SSE. Reconnect with its signed
`Last-Event-ID` to receive a fresh snapshot on the continued sequence. Start
without the cursor after a restart or invalid cursor. To multiplex subscriptions,
connect by HTTP/1.1, offer `worth.reactive.v1` and send a JSON subscribe message
with a numeric `id`, `source`, and `input`. Reconnect and resubscribe after lag
when using a disconnect-on-lag policy.

```rust
use std::time::Duration;
use worth_http::facade::{HttpExtract, HttpQueryRoute, WorthHttpRouter};
use worth_http::facade::streaming::{BackpressurePolicy, LiveStreamPolicy, WebSocketSubprotocol};
# use worth_query_decl::facade::{
#     application_query::{ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution},
#     application_schema::ApplicationStructuredValueBinding,
# };
# use worth_query_host::{InstallableProgram, facade::{
#     WorthQuerySessionQuery, primary_graph::WorthQueryApplicationProjection,
# }};
# type Binding<P, Q> = <Q as ApplicationQueryIntent<<P as InstallableProgram>::Schema>>::Binding;
# type Row<P, Q> = <<Binding<P, Q> as ApplicationQueryBinding<<P as InstallableProgram>::Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
# fn live<P, Q>(asset: impl HttpExtract<Q>)
# where
#     P: InstallableProgram + HttpQueryRoute<Q> + 'static,
#     P::Schema: 'static,
#     Q: WorthQuerySessionQuery<P::Schema> + Clone + serde::de::DeserializeOwned + 'static,
#     <Binding<P, Q> as ApplicationQueryBinding<P::Schema>>::ScopeBinding:
#         ApplicationQueryScopeResolution<P::Schema,
#             <Binding<P, Q> as ApplicationQueryBinding<P::Schema>>::PrincipalIdentity>,
#     Row<P, Q>: WorthQueryApplicationProjection<P::Schema,
#         <Binding<P, Q> as ApplicationQueryBinding<P::Schema>>::Query> + Send + serde::Serialize,
# {
let policy = LiveStreamPolicy {
    backpressure: BackpressurePolicy::CoalesceLatest { max_buffered_frames: 1 },
    heartbeat_interval: Duration::from_secs(15),
    max_connection_lifetime: Some(Duration::from_secs(3600)),
};
let router = WorthHttpRouter::<P::Schema, P>::builder()
    .route_live_sse::<Q, _>("/assets/{asset}/live", asset, policy)
    .websocket_query::<Q>("asset")
    .route_websocket("/live", WebSocketSubprotocol::WorthReactiveV1, policy)
    .build()
    .unwrap();
# }
```

## Keep secret fields governed

Declare a `SecretField<T>` column with `#[worth_query(secret, kms_scope =
"assets.credentials", read_secret_ability = ReadSecret)]`. Supply the scope's
key provider through `HomeConfig::with_kms_provider`, pass secret writes as
`SecretInput<T>`, and use the candidate writer's secret-field methods. Ordinary
REST, SSE, and WebSocket serialization of a `SecretField` produces its salted
commitment, key version, and KMS scope. Explicit reveal uses
`session.secrets().reveal_field` under both the entity read and secret read abilities.

```rust
use worth_query_decl::facade::application_schema::{SecretField, SecretInput, SecretInputDenial};

fn accept_credential(value: String) -> Result<SecretInput<String>, SecretInputDenial> {
    SecretInput::new(value)
}

fn describe_credential(field: &SecretField<String>) -> serde_json::Result<serde_json::Value> {
    serde_json::to_value(field)
}
```

## Open a leased mTLS projection

Configure server and client trust roots for mutually authenticated TLS 1.3 and
HTTP/2. Map explicitly trusted SPIFFE names to installed identities with
`MtlsPrincipalMapper`. Use `HttpTlsPolicy::MutualTls13H2` and register a typed
`ProjectionRoute` with `route_stream`. Its admission query runs under the
certificate principal before decoding the frame. The live query then selects
the visible rows. Plan for a fresh snapshot after lag, and reacquire authority
after revocation. Signed leases limit how long the peer can read the local view.

```rust
use http::uri::PathAndQuery;
use serde::{Serialize, de::DeserializeOwned};
use std::{net::SocketAddr, time::Duration};
use tokio::time::Instant;
use worth_http::facade::{HttpStreamRoute, HttpTlsPolicy, WorthHttpRouter, WorthHttpServer};
use worth_net::facade::{
    MtlsClientConfig, MtlsServerConfig, ProjectionClientPolicy, ProjectionFreshnessPolicy,
    WorthNetClient,
};
# use worth_http::facade::HttpAuthentication;
# use worth_query_host::{Home, InstallableProgram};

fn projection_server<P: InstallableProgram>(
    home: Home<P>, tls: MtlsServerConfig, auth: HttpAuthentication<P::Schema>,
    route: impl HttpStreamRoute<P>,
) -> WorthHttpServer<P::Schema, P> {
    let router = WorthHttpRouter::builder().route_stream("/projections/assets", route)
        .build().unwrap();
    WorthHttpServer::builder(home, router)
        .with_tls(HttpTlsPolicy::MutualTls13H2(tls))
        .with_authentication(auth)
        .build().unwrap()
}

async fn read_asset<Row: Serialize + DeserializeOwned>(
    address: SocketAddr, tls: MtlsClientConfig, query: impl Serialize, signer: [u8; 32],
) -> Result<Option<Row>, String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let peer = WorthNetClient::connect(address, "assets.example", tls, deadline).await
        .map_err(|error| format!("{error:?}"))?;
    let mut stream = peer.open_projection::<Row>(
        PathAndQuery::from_static("/projections/assets"), query,
        ProjectionFreshnessPolicy::FreshSnapshot,
        ProjectionClientPolicy { signer, maximum_ttl: Duration::from_secs(30) }, deadline,
    ).await.map_err(|error| format!("{error:?}"))?;
    let result = async {
        stream.next_frame(deadline).await?;
        stream.read("asset-42")
    }.await;
    stream.close().await;
    peer.close(deadline).await.map_err(|error| format!("{error:?}"))?;
    result.map_err(|error| format!("{error:?}"))
}
```

See the [wire courts](../workspaces/worth-net/crates/worth-net-courts/tests/projection_wire.rs)
for a concrete installed query, certificate mapper, signer, and lease policy.
