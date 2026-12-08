# WORTH HTTP

Serve an installed `worth_query_host::Home<Program>` through
`worth_http::facade::WorthHttpServer`. Declare the routes with
`WorthHttpRouter::builder()`. Implement `HttpActionRoute<Action>` or
`HttpQueryRoute<Query>` on the program for each exposed intent. Query's schema
bounds still apply to every intent. Use `HttpRpcProgram` to declare the
program's RPC routes under the caller's mount prefix.

Mount liveness and readiness explicitly with `mount_health_probes`.
Configure `HttpAuthentication` with a verifier and the Home's authentication
audience and method. The verifier sees the request metadata and the TLS peer
chain. Query resolves the authenticated identity through the installed
principal registry when executing the operation. For an inbound route,
register its Query-issued verifier with `with_inbound_verifier` before
calling `route_inbound`. The route can explicitly accept anonymous HTTP
callers because its installed verifier authenticates each envelope before
accepting custody.

## Wire contract

- Mutations accept the action's caller-key type in `Idempotency-Key`. Send the
  same key with the same intent to retry. A fresh commit returns 201. A
  resolved retry returns 200, the original `ETag`, and
  `X-Worth-Idempotency-Replayed: true`.
- To condition a Directory write on the current head, send its quoted
  `ETag` in `If-Match` with an idempotency key.
- To read a retained Directory commit, send the commit's `X-Worth-Commit`
  value in `X-Worth-As-Of`. Query selects it within the session's branch
  and the bounded history window. A Memory ETag identifies a commit for the
  life of that Home.
- Branch headers are denied by default. Select
  `BranchHeaderPolicy::AllowNamedBranches` to let callers request a named
  branch through the session's branch disclosure authority.
- Problem responses use `application/problem+json`. The default
  `HttpDisclosurePosture::HideExistence` uses one representation for
  denied access and missing resources.

## Live subscriptions

Use `route_live_sse` for an authenticated whole-result live query. Each
event carries the current result as JSON and a signed event ID scoped to the
admitted query, branch, principal, and route. Send that ID as
`Last-Event-ID` to continue the sequence from a fresh snapshot. Reconnect
without the cursor after a server process restart or an invalid cursor response.
Heartbeat comments keep an idle stream open.

Register typed sources with `websocket_query` and `websocket_observed`
before mounting `route_websocket`. Clients offer `worth.reactive.v1` over
HTTP/1.1 and use a numeric subscription ID to multiplex snapshots and
observations. The route documentation specifies the JSON messages. The
installed observation ability governs each keyed read.

`LiveStreamPolicy` selects whether pending governed changes coalesce or end
the connection on lag. Its frame capacity is 1 to 1024. Individual JSON
messages are limited to the smaller of the HTTP body limit and 64 KiB.
Lag and revocation end SSE with `lagged` or `revoked` and close WebSockets
with codes 4008 or 4003. The transport re-admits authority before it encodes
any snapshot, including the first frame. Idle streams also recheck independent
global principal changes and process-local observations every 100 ms.

## Files

Use `route_multipart_action` to accept one JSON part named `command` and
file parts in a single request. The extractor receives typed staging
coordinates, which its action can attach to relational fields. File parts
stream through the authenticated session. A denied action leaves its
attachments unpublished and releases its finished stagings.

Use `mount_resumable_uploads` to issue an upload location and token. A
Directory Home retains its committed PATCH offset across reopen. Use HEAD
to recover the offset after connection loss, then send it as
`Upload-Offset` on the next PATCH. Finishing returns a staging coordinate
for a subsequent action. DELETE abandons the upload.

Use `route_blob_download` to select a relational field by its typed unique
key. The Home admits disclosure before HTTP evaluates validators and ranges.
The response supports a strong ETag, `If-None-Match`, `If-Range`, and one
byte range. The reader retains the selected Store root while HTTP streams
the response.

## Serving and shutdown

Call `listen` on a Tokio runtime. Plaintext requires a loopback address
unless explicitly enabled. `HttpTlsPolicy::Tls13` takes a rustls server
configuration and serves HTTP/1.1 and HTTP/2 through ALPN. The generic
`serve_io` entry uses the same connection and request paths.

Connection and request limits are shared across every entry point of the
server. Declared oversized bodies are refused before polling the body.
Unknown-length uploads are consumed through a capped body reader after
authentication. A cancellation holds its admission slot until synchronous
work releases it.

Call `server.handle().graceful_shutdown(grace).await` to fence admission,
drain HTTP connections, and close the Home through the public Query close
boundary. Late requests reaching the HTTP service receive a retryable 503.
Hyper also closes or refuses new streams as its wire drain takes effect.
The fence ends SSE bodies and sends WebSocket close code 1001. Upgraded
sockets remain charged to their original connection and request limits
until they settle.
If grace expires, outstanding requests are cancelled and a subsequent call
can await settlement. Home close refusals return the retained Query owner.
